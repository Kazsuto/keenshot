//! The sound of one application: Windows gives what a process and the processes it started play, and nothing
//! else. A browser plays all its tabs from the same processes, so a tab can never be told apart.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::{LazyLock, MutexGuard, PoisonError};
use windows::core::{implement, IUnknown, Interface};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
    PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

/// A running application. Its process stays open here, so Windows cannot give its number to another one: an
/// application opened again is always another `App`.
#[derive(Clone, Debug)]
pub(crate) struct App {
    pub id: String,
    pub name: String,
    key: Key,
    process: Arc<OwnedHandle>,
}

/// Opens a process, with the date it started and its program.
fn identify(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<(OwnedHandle, u64, PathBuf)> {
    // SAFETY: the handle goes to `OwnedHandle`, its only owner, before anything else can fail. The times and
    // the path are written into live locals, whose size is given.
    unsafe {
        let process = OwnedHandle::from_raw_handle(OpenProcess(access, false, pid).ok()?.0);
        let handle = HANDLE(process.as_raw_handle());
        let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
        GetProcessTimes(handle, &mut created, &mut ended, &mut kernel, &mut user).ok()?;
        let created = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        let mut path = [0u16; 1024];
        let mut size = path.len() as u32;
        let into = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, into, &mut size).ok()?;
        let program = PathBuf::from(String::from_utf16_lossy(path.get(..size as usize)?));
        Some((process, created, program))
    }
}

impl App {
    pub fn open(pid: u32) -> Option<App> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        let (process, created, program) = identify(pid, access)?;
        let app = App {
            id: format!("{pid}-{created}"),
            name: program.file_stem()?.to_string_lossy().into_owned(),
            key: (pid, created),
            process: Arc::new(process),
        };
        (!app.ended()).then_some(app)
    }

    pub fn ended(&self) -> bool {
        // SAFETY: `process` keeps the handle open. A wait of zero returns at once.
        unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), 0) == WAIT_OBJECT_0 }
    }
}

/// What the page tells apart from any other refusal.
pub(crate) const APP_GONE: &str = "application gone";
pub(crate) const APP_MUTE: &str = "application silent";

/// An application with a sound of its own open in Windows, and how loud it plays now.
#[derive(Clone, Debug)]
pub(crate) struct Heard {
    pub app: App,
    pub level: f32,
    /// The others whose sound contains this one, or that this one contains.
    pub related: Vec<String>,
    /// The programs it started that are open now: their sound comes with its own.
    pub contains: Vec<String>,
    /// There may be more: they could not all be read.
    pub stale: bool,
}

/// The number of a process and the date it started, 0 when Windows does not tell: a number alone is given again.
type Key = (u32, u64);

struct Process {
    /// The one that started it, even ended since.
    parent: Option<Key>,
    program: PathBuf,
}

/// The processes that run, and those ended since that link them together.
#[derive(Default)]
struct Processes {
    known: HashMap<Key, Process>,
    /// Those of the last reading, by number.
    running: HashMap<u32, Key>,
    read: Option<Instant>,
}

/// One for the list, the test and the take: what one has read is never lost to the next.
static SEEN: LazyLock<Mutex<Processes>> = LazyLock::new(Default::default);

/// A process of one reading: its number, that of its parent, its date and its program.
type Row = (u32, u32, u64, PathBuf);

fn snapshot() -> windows::core::Result<Vec<Row>> {
    let mut found = Vec::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `entry` is live and carries its size; the snapshot is closed once, after its last use.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            let pid = entry.th32ProcessID;
            let (created, program) = identify(pid, PROCESS_QUERY_LIMITED_INFORMATION)
                .map(|(_, created, program)| (created, program))
                .unwrap_or_else(|| {
                    let name = entry.szExeFile.split(|unit| *unit == 0).next();
                    let name = String::from_utf16_lossy(name.unwrap_or_default());
                    (0, name.into())
                });
            found.push((pid, entry.th32ParentProcessID, created, program));
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    Ok(found)
}

/// Every process now, with what was read before.
fn processes() -> windows::core::Result<MutexGuard<'static, Processes>> {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    let rows = snapshot()?;
    // After a longer time, a number can have served in between.
    let close = seen
        .read
        .is_some_and(|read| read.elapsed() < Duration::from_secs(5));
    seen.update(rows, close);
    seen.read = Some(Instant::now());
    Ok(seen)
}

impl Processes {
    /// `close`: the last reading is recent enough to know the parent of a new process, ended in between.
    fn update(&mut self, rows: Vec<Row>, close: bool) {
        let running: HashMap<_, _> = rows
            .iter()
            .map(|(pid, _, created, _)| (*pid, (*pid, *created)))
            .collect();
        let before = std::mem::replace(&mut self.running, running);
        for (pid, parent, created, program) in rows {
            let key = (pid, created);
            // Younger than `pid`, it is another process that took the number of the real one.
            let older = |up: &&Key| created == 0 || up.1 <= created;
            let now = self.running.get(&parent).filter(older);
            let ended = before.get(&parent).filter(older).filter(|_| close);
            // Without a date it cannot be recognised: nothing is kept.
            let known = self.known.get(&key).filter(|_| created != 0);
            let parent = known.and_then(|one| one.parent).or(now.or(ended).copied());
            self.known.insert(key, Process { parent, program });
        }
        let linked: HashSet<_> = self
            .running
            .values()
            .flat_map(|key| ancestors(*key, self).chain([*key]))
            .collect();
        self.known.retain(|key, _| linked.contains(key));
    }
}

fn parent(key: Key, all: &Processes) -> Option<Key> {
    all.known.get(&key)?.parent
}

/// From the closest. Numbers used again could make a loop.
fn ancestors(key: Key, all: &Processes) -> impl Iterator<Item = Key> + '_ {
    std::iter::successors(parent(key, all), |up| parent(*up, all)).take(all.known.len())
}

fn descends(child: Key, ancestor: Key, all: &Processes) -> bool {
    ancestors(child, all).any(|up| up == ancestor)
}

/// The first process of the application that `key` belongs to: a browser plays from a process of its own, and
/// a page shown by WebView2 plays for the application that shows it.
fn root(key: Key, all: &Processes) -> Key {
    let mut at = key;
    for up in ancestors(key, all) {
        let program = &all.known[&at].program;
        let web = program
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("msedgewebview2.exe"));
        if !web && *program != all.known[&up].program {
            break;
        }
        at = up;
    }
    at
}

fn name(key: Key, all: &Processes) -> String {
    let stem = all.known[&key].program.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// The programs among `open` whose sound Windows gives with that of `key`: all that descends from it.
fn contained(key: Key, open: impl Iterator<Item = u32>, all: &Processes) -> Vec<String> {
    let names: BTreeSet<_> = open
        .filter_map(|pid| all.running.get(&pid).copied())
        .filter(|other| descends(*other, key, all))
        .map(|other| root(other, all))
        .filter(|other| *other != key)
        .map(|other| name(other, all))
        .collect();
    names.into_iter().collect()
}

struct Application {
    key: Key,
    name: String,
    level: f32,
    related: Vec<Key>,
    contains: Vec<String>,
}

/// The applications behind the processes that have a sound open. `windows`: the processes that show one.
/// Left out: KeenShot (`own`), and Windows' own interface, the program that holds the desktop (`shell`). What
/// is opened from the taskbar descends from it, so its sound would be that of nearly everything.
fn applications(
    sessions: &[(u32, f32)],
    windows: &[u32],
    shell: u32,
    own: u32,
    all: &Processes,
) -> Vec<Application> {
    let of = |pid: u32| all.running.get(&pid).copied();
    let (shell, own) = (of(shell), of(own));
    let desktop = shell.map(|shell| &all.known[&shell].program);
    let mut levels = BTreeMap::<Key, f32>::new();
    for (pid, level) in sessions {
        let Some(key) = of(*pid) else { continue };
        if own.is_some_and(|own| key == own || descends(key, own, all)) {
            continue;
        }
        let key = root(key, all);
        if desktop == Some(&all.known[&key].program)
            || shell.is_some_and(|shell| descends(shell, key, all))
        {
            continue;
        }
        let known = levels.entry(key).or_default();
        *known = known.max(*level);
    }
    let mut found: Vec<_> = levels
        .iter()
        .map(|(&key, &level)| {
            let open = sessions.iter().map(|(pid, _)| pid).chain(windows);
            Application {
                key,
                name: name(key, all),
                level,
                related: levels
                    .keys()
                    .copied()
                    .filter(|other| descends(key, *other, all) || descends(*other, key, all))
                    .collect(),
                contains: contained(key, open.copied(), all),
            }
        })
        .collect();
    // Two of the same name are told apart everywhere, the control bar included.
    let names: Vec<_> = found.iter().map(|app| app.name.to_lowercase()).collect();
    for (app, name) in found.iter_mut().zip(&names) {
        if names.iter().filter(|other| *other == name).count() > 1 {
            app.name = format!("{} ({})", app.name, app.key.0);
        }
    }
    found.sort_by_key(|app| app.name.to_lowercase());
    found
}

fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is writable; a null or stale handle leaves it at 0.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// What is open in Windows now: the sounds with their level, the owners of the windows, the desktop included, and
/// that of the desktop alone.
struct Open {
    sessions: Vec<(u32, f32)>,
    windows: Vec<u32>,
    shell: u32,
    /// Nothing is missing.
    complete: bool,
}

fn open() -> Result<Open, String> {
    let _com = init_thread()?;
    let mut found = Vec::new();
    let mut complete = true;
    // SAFETY: `init_thread` initialized COM on this thread; every interface is released before it ends.
    unsafe {
        let outputs = enumerator()
            .and_then(|all| all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE))
            .map_err(text)?;
        for index in 0..outputs.GetCount().map_err(text)? {
            let sessions = outputs
                .Item(index)
                .and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                .and_then(|manager| manager.GetSessionEnumerator())
                .and_then(|sessions| Ok((sessions.GetCount()?, sessions)));
            // An output can go away while it is read.
            let Ok((count, sessions)) = sessions else {
                complete = false;
                continue;
            };
            for index in 0..count {
                let Ok(session) = sessions
                    .GetSession(index)
                    .and_then(|session| session.cast::<IAudioSessionControl2>())
                else {
                    complete = false;
                    continue;
                };
                let level = session
                    .cast::<IAudioMeterInformation>()
                    .and_then(|meter| meter.GetPeakValue())
                    .unwrap_or(0.);
                // Windows' own sounds belong to no single process.
                found.push((session.GetProcessId().unwrap_or(0), level));
            }
        }
    }
    // SAFETY: takes nothing and returns a handle that is only read.
    let shell = owner(unsafe { GetShellWindow() });
    // Minimised ones too: they can start to play.
    let windows = windows_capture::window::Window::enumerate().map_err(text)?;
    let windows = windows
        .iter()
        .map(|window| owner(HWND(window.as_raw_hwnd())));
    Ok(Open {
        sessions: found,
        windows: windows.chain([shell]).collect(),
        shell,
        complete,
    })
}

/// The applications that have a sound open, playing or not, on any output of the PC.
pub(crate) fn heard() -> Result<Vec<Heard>, String> {
    let open = open()?;
    let all = processes().map_err(text)?;
    let id = |(pid, created): Key| format!("{pid}-{created}");
    let own = std::process::id();
    Ok(
        applications(&open.sessions, &open.windows, open.shell, own, &all)
            .into_iter()
            .filter_map(|found| {
                // Another process can have taken the number since.
                let app = App::open(found.key.0).filter(|app| app.key == found.key)?;
                Some(Heard {
                    app: App {
                        name: found.name,
                        ..app
                    },
                    level: found.level,
                    related: found.related.into_iter().map(id).collect(),
                    contains: found.contains,
                    stale: !open.complete,
                })
            })
            .collect(),
    )
}

/// What each of `apps` contains now, whether or not it has a sound of its own, and whether that is all.
pub(crate) fn included(apps: &[App]) -> Result<(Vec<Vec<String>>, bool), String> {
    let open = open()?;
    let all = processes().map_err(text)?;
    let pids = || {
        let sounds = open.sessions.iter().map(|(pid, _)| *pid);
        sounds.chain(open.windows.iter().copied())
    };
    let of = |app: &App| match app.ended() {
        // Its sound stopped with it.
        true => Vec::new(),
        false => contained(app.key, pids(), &all),
    };
    Ok((apps.iter().map(of).collect(), open.complete))
}

/// Whether the application of this `App::id` ended. One that only has no sound open did not.
pub(crate) fn closed(id: &str) -> bool {
    let pid = id.split('-').next().and_then(|pid| pid.parse().ok());
    pid.and_then(App::open).is_none_or(|app| app.id != id)
}

/// The chosen applications, or a refusal: none, one that ended or has no sound open any more, or two that would record the same sound twice.
pub(crate) fn choose(
    heard: Vec<Heard>,
    ids: &[String],
    closed: impl Fn(&str) -> bool,
) -> Result<Vec<Heard>, String> {
    let chosen: Vec<_> = heard
        .into_iter()
        .filter(|heard| ids.contains(&heard.app.id))
        .collect();
    if ids.is_empty() || chosen.len() != ids.len() {
        let missing: Vec<_> = ids
            .iter()
            .filter(|id| !chosen.iter().any(|heard| heard.app.id == **id))
            .collect();
        let gone = missing.is_empty() || missing.iter().any(|id| closed(id));
        return Err(if gone { APP_GONE } else { APP_MUTE }.into());
    }
    if chosen
        .iter()
        .any(|one| one.related.iter().any(|other| ids.contains(other)))
    {
        return Err("related applications".into());
    }
    Ok(chosen)
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// What `app` and the processes it started play, and nothing else, whatever the output.
///
/// # Safety
/// COM is initialized on the calling thread (`init_thread`).
pub(super) unsafe fn client(app: &App) -> Result<IAudioClient, String> {
    if app.ended() {
        return Err("absent".into());
    }
    let mut target = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        ..Default::default()
    };
    target.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
        TargetProcessId: app.key.0,
        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    };
    // Never dropped: `PropVariantClear` would free the blob, which is `target`.
    let mut params = std::mem::ManuallyDrop::new(PROPVARIANT::default());
    let (done, completed) = mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated(done).into();
    // SAFETY: `params` is a zeroed PROPVARIANT given a blob over `target`; both outlive the wait below, and Windows
    // keeps its own reference to the handler. The outputs are live locals.
    unsafe {
        let value = &mut *params.Anonymous.Anonymous;
        value.vt = VT_BLOB;
        value.Anonymous.blob.cbSize = size_of_val(&target) as u32;
        value.Anonymous.blob.pBlobData = &mut target as *mut _ as *mut u8;
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*params),
            &handler,
        )
        .map_err(text)?;
        completed
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "the application's sound did not open")?;
        let (mut result, mut client) = (windows::core::HRESULT(0), None::<IUnknown>);
        operation
            .GetActivateResult(&mut result, &mut client)
            .map_err(text)?;
        result.ok().map_err(text)?;
        client.ok_or("no audio client")?.cast().map_err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows::Win32::System::Threading::{
        TerminateProcess, CREATE_NO_WINDOW, PROCESS_TERMINATE,
    };

    impl App {
        /// This very process under another name: it never ends during a test.
        pub(crate) fn fixture(name: &str) -> App {
            App {
                id: name.into(),
                name: name.into(),
                ..App::open(std::process::id()).unwrap()
            }
        }
    }

    #[test]
    fn related_or_missing_applications_are_refused() {
        let heard = || {
            let one = |name: &str, related: &[&str]| Heard {
                app: App::fixture(name),
                level: 0.,
                related: related.iter().map(|id| id.to_string()).collect(),
                contains: Vec::new(),
                stale: false,
            };
            vec![
                one("shell", &["tab"]),
                one("tab", &["shell"]),
                one("game", &[]),
            ]
        };
        let choose = |ids: &[&str]| {
            let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
            choose(heard(), &ids, |id| id == "closed").map(|apps| apps.len())
        };
        assert_eq!(choose(&["tab", "game"]), Ok(2));
        assert_eq!(
            choose(&["shell", "tab"]),
            Err("related applications".into())
        );
        for gone in [&["game", "closed"][..], &["game", "game"], &[]] {
            assert_eq!(choose(gone), Err("application gone".into()));
        }
        // It runs, without a sound open any more.
        assert_eq!(choose(&["game", "quiet"]), Err("application silent".into()));
    }

    /// (number, parent, start date, program)
    fn rows(rows: &[(u32, u32, u64, &str)]) -> Vec<Row> {
        rows.iter()
            .map(|&(pid, parent, created, program)| (pid, parent, created, program.into()))
            .collect()
    }

    fn table(read: &[(u32, u32, u64, &str)]) -> Processes {
        let mut all = Processes::default();
        all.update(rows(read), true);
        all
    }

    #[test]
    fn what_an_application_brings_with_it_is_named_and_the_desktop_is_never_one() {
        let all = table(&[
            (1, 10, 1, "C:/Windows/explorer.exe"),
            // Opened from the taskbar, then its own page and a game.
            (2, 1, 2, "launcher.exe"),
            (3, 2, 3, "msedgewebview2.exe"),
            (4, 3, 4, "msedgewebview2.exe"),
            (5, 2, 5, "game.exe"),
            (6, 2, 6, "updater.exe"),
            // A folder window in a process of its own, a program of the same name elsewhere, another copy of it.
            (7, 0, 7, "C:/Windows/explorer.exe"),
            (8, 0, 8, "D:/tools/explorer.exe"),
            (9, 1, 9, "E:/tools/explorer.exe"),
            // The desktop was started by it.
            (10, 0, 0, "logon.exe"),
            // This number was given again after 12 started.
            (11, 0, 20, "late.exe"),
            (12, 11, 12, "player.exe"),
            // KeenShot and what it shows.
            (13, 1, 13, "own.exe"),
            (14, 13, 14, "msedgewebview2.exe"),
        ]);
        let sounds: Vec<_> = (1..=14)
            .filter(|pid| *pid != 5 && *pid != 6)
            .map(|pid| (pid, pid as f32))
            .collect();
        let found = applications(&sounds, &[5], 1, 13, &all);
        let seen: Vec<_> = found
            .iter()
            .map(|app| {
                (
                    app.key.0,
                    app.name.as_str(),
                    app.level,
                    app.contains.concat(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (8, "explorer (8)", 8., String::new()),
                (9, "explorer (9)", 9., String::new()),
                (11, "late", 11., String::new()),
                (2, "launcher", 4., "game".into()),
                (12, "player", 12., String::new()),
            ]
        );
        // With a sound of its own, the game can be chosen too, never with its launcher.
        let found = applications(&[(4, 0.), (5, 0.)], &[], 1, 13, &all);
        let related: Vec<_> = found
            .iter()
            .map(|app| (app.key.0, &app.related[..]))
            .collect();
        assert_eq!(related, [(5, &[(2, 2)][..]), (2, &[(5, 5)][..])]);
        // The desktop restarted from an application: what is opened from it since plays in its sound.
        let mut seen = table(&[
            (1, 0, 1, "tool"),
            (2, 1, 2, "C:/Windows/explorer.exe"),
            (3, 2, 3, "step"),
            (4, 3, 4, "game"),
            (5, 0, 5, "other"),
        ]);
        let open = || [1, 2, 4, 5].into_iter();
        assert!(applications(&[(1, 0.)], &[4], 2, 13, &seen).is_empty());
        assert_eq!(contained((1, 1), open(), &seen), ["explorer", "game"]);
        // The one that opened the game ended since.
        let now = [(1, 0, 1, "tool"), (4, 3, 4, "game")];
        assert!(contained((1, 1), open(), &table(&now)).is_empty());
        seen.update(rows(&now), true);
        assert_eq!(contained((1, 1), open(), &seen), ["game"]);
        // Its number and that of the desktop were given to others, that opened programs of their own: the game
        // stays, whatever the time since the last reading, and they are not named.
        let now = [
            (1, 0, 1, "tool"),
            (2, 0, 8, "foreign"),
            (3, 0, 9, "stranger"),
            (4, 3, 4, "game"),
            (6, 3, 10, "stray"),
            (7, 4, 11, "mod"),
        ];
        for close in [true, false] {
            seen.update(rows(&now), close);
            assert_eq!(contained((1, 1), 1..8, &seen), ["game", "mod"]);
        }
        // What opened it ended before the next reading: only a recent one tells who it was.
        let now = [(1, 0, 1, "tool"), (8, 7, 12, "late")];
        for (close, names) in [(true, &["late"][..]), (false, &[])] {
            let mut seen = table(&[(1, 0, 1, "tool"), (7, 1, 11, "mod")]);
            seen.update(rows(&now), close);
            assert_eq!(contained((1, 1), 1..9, &seen), names);
        }
        // Nothing stays of those that link no running process.
        seen.update(rows(&[(1, 0, 1, "tool")]), true);
        assert_eq!(seen.known.len(), 1);
        // Numbers used again can close a loop.
        let all = table(&[(5, 6, 0, "a"), (6, 5, 0, "b"), (7, 5, 0, "c")]);
        assert!(!descends((7, 0), (1, 0), &all) && descends((7, 0), (6, 0), &all));
    }

    /// A program of this test, without a window or a sound. Nothing else on the PC is listened to.
    #[test]
    fn the_sound_of_an_application_ends_with_it() {
        // GitHub's machines have no sound device: this runs on a PC only (`pnpm check`).
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            return;
        }
        // Names stay out of the log.
        let known = heard().unwrap();
        println!("{} application(s) with a sound open", known.len());
        // SAFETY: takes nothing and returns a handle that is only read.
        let desktop = owner(unsafe { GetShellWindow() });
        assert_ne!(desktop, 0);
        assert!(known
            .iter()
            .all(|heard| ![desktop, std::process::id()].contains(&heard.app.key.0)));

        let mut child = Command::new("cmd")
            .args(["/d", "/q", "/k"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        let app = App::open(child.id()).unwrap();
        assert!(!app.ended() && !closed(&app.id));
        // Without a sound of its own, what it contains is read all the same.
        let (names, _) = included(std::slice::from_ref(&app)).unwrap();
        assert_eq!(names.len(), 1);
        // What the list read of a program ended since is still known to the test and to the take.
        let mut input = child.stdin.take().unwrap();
        let mut below = |up: Key| {
            writeln!(input, "cmd /d /q /k").unwrap();
            let started = Instant::now();
            loop {
                heard().unwrap();
                let all = processes().unwrap();
                let found = all.running.values().find(|key| {
                    parent(**key, &all) == Some(up) && name(**key, &all).eq_ignore_ascii_case("cmd")
                });
                if let Some(key) = found {
                    return *key;
                }
                assert!(started.elapsed() < Duration::from_secs(5));
            }
        };
        let middle = below(app.key);
        let last = below(middle);
        // SAFETY: the handle is closed by its owner, after its only use.
        unsafe {
            let process = OpenProcess(PROCESS_TERMINATE, false, middle.0).unwrap();
            let process = OwnedHandle::from_raw_handle(process.0);
            TerminateProcess(HANDLE(process.as_raw_handle()), 0).unwrap();
        }
        while App::open(middle.0).is_some_and(|app| app.key == middle) {
            thread::sleep(Duration::from_millis(5));
        }
        included(std::slice::from_ref(&app)).unwrap();
        assert!(descends(last, app.key, &processes().unwrap()));
        let opened = Source::timed(Input::App(app.clone()), None);
        let kept = opened.as_ref().is_ok_and(|source| {
            thread::sleep(Duration::from_millis(300));
            !source.lost()
        });
        child.kill().unwrap();
        child.wait().unwrap();
        let source = opened.map_err(|error| panic!("{error}")).unwrap();
        assert!(kept);
        assert_eq!(source.endpoint, app.id);
        let mut packets = source.packets();
        let loudest = packets
            .iter()
            .flat_map(|packet| packet.stereo.iter().map(|sample| sample.unsigned_abs()))
            .max()
            .unwrap_or(0);
        println!("{} packets, loudest sample {loudest}", packets.len());
        // One packet follows the other in time and in count, or the sound would be placed again at each of them.
        assert!(packets.len() > 10);
        for pair in packets.make_contiguous().windows(2) {
            let frames = pair[0].stereo.len() / CHANNELS;
            assert!(pair[1].at > pair[0].at);
            assert_eq!(pair[1].position, pair[0].position + frames as u64);
        }
        assert!(loudest <= 1, "{loudest}");
        let started = Instant::now();
        while !source.lost() {
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "the end was missed"
            );
            thread::sleep(Duration::from_millis(5));
        }
        assert!(app.ended() && closed(&app.id));
        assert!(Source::timed(Input::App(app), None).is_err());
    }
}
