//! Local prototype only. A trusted fixture list fixes every input, cut and
//! protection. The webview can request an index, never a path or a raw frame.
use super::*;
use crate::timeline::Timeline;
use std::collections::VecDeque;
use std::sync::Arc;
use tauri::http::{Request, Response};

#[derive(Deserialize)]
struct Clip {
    source: PathBuf,
    origin: i64,
    duration: i64,
    cuts: Vec<[i64; 2]>,
    masks: Vec<[i64; 2]>,
    size: [u32; 2],
    portion: [i64; 2],
    gain: u16,
}

impl Clip {
    fn render(
        &self,
        path: &Path,
        preview: bool,
        redact: bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<(), String> {
        let cuts: Vec<_> = self.cuts.iter().map(|&[a, b]| a..b).collect();
        let timeline = Timeline::from_cuts(self.duration, &cuts).ok_or("invalid cuts")?;
        let mut levels = project_levels(&self.source)?;
        if levels.len() != 2 {
            return Err("expected two audio tracks".into());
        }
        for track in &mut levels {
            track.percent = self.gain;
        }
        let [w, h] = self.size;
        let rect = [0., 0., f64::from(w), f64::from(h)];
        let [a, b] = self.portion;
        let mut trial = media::ProjectTrial {
            masks: self.masks.iter().map(|&[a, b]| (a..b, rect)).collect(),
            portion: Some(a..b),
            preview,
            ..Default::default()
        };
        if redact {
            trial.masks.push((0..self.duration, rect));
            trial.silence.push(0..self.duration);
        }
        media::render_portion(
            &self.source,
            path,
            &timeline,
            &levels,
            self.origin,
            &trial,
            cancelled,
        )
    }
}

fn fixtures() -> (PathBuf, Vec<Clip>) {
    let dir = PathBuf::from(std::env::var_os("KEENSHOT_PREVIEW_TRIAL").unwrap());
    let json = fs::read(dir.join("clips.json")).unwrap();
    (dir, serde_json::from_slice(&json).unwrap())
}

#[test]
#[ignore = "requires local two-track preview fixtures"]
fn export_portions() {
    let (dir, clips) = fixtures();
    let exports = dir.join("exports");
    fs::create_dir(&exports).unwrap();
    for (i, clip) in clips.iter().enumerate() {
        clip.render(&exports.join(format!("{i}.mp4")), false, false, || false)
            .unwrap();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Ticket {
    revision: u64,
    sequence: u64,
    index: usize,
}

impl Ticket {
    fn parse(path: &str) -> Option<Self> {
        let mut parts = path.strip_prefix("/render/")?.split('/');
        let ticket = Self {
            revision: parts.next()?.parse().ok()?,
            sequence: parts.next()?.parse().ok()?,
            index: parts.next()?.parse().ok()?,
        };
        (parts.next().is_none() && ticket.revision > 0).then_some(ticket)
    }

    fn follows(self, older: Self) -> bool {
        self.revision >= older.revision && self.sequence > older.sequence
    }
}

struct Entry {
    index: usize,
    path: PathBuf,
    bytes: u64,
}

#[derive(Default)]
struct Cache {
    revision: u64,
    files: VecDeque<Entry>,
}

impl Cache {
    fn trim(&mut self, budget: u64) -> Result<(), String> {
        while self.files.iter().map(|f| f.bytes).sum::<u64>() > budget {
            let oldest = self.files.front().ok_or("cache empty")?;
            fs::remove_file(&oldest.path).map_err(text)?;
            self.files.pop_front();
        }
        Ok(())
    }

    fn get(
        &mut self,
        dir: &Path,
        ticket: Ticket,
        clip: &Clip,
        stale: impl Fn() -> bool,
    ) -> Result<(PathBuf, bool), String> {
        if self.revision != ticket.revision {
            self.trim(0)?;
            self.revision = ticket.revision;
        }
        if let Some(hit) = self.files.iter().find(|f| f.index == ticket.index) {
            return Ok((hit.path.clone(), true));
        }
        // One work file at a time, in a newly created private directory.
        const LIMIT: u64 = 12 << 20;
        const RESERVE: u64 = 1 << 20;
        self.trim(LIMIT - RESERVE)?;
        let path = dir.join(format!("{}-{}.mp4", ticket.revision, ticket.index));
        let result = clip
            .render(&path, true, ticket.revision.is_multiple_of(2), &stale)
            .and_then(|_| fs::metadata(&path).map(|m| m.len()).map_err(text));
        let bytes = match result {
            Ok(bytes) if (1..=RESERVE).contains(&bytes) && !stale() => bytes,
            other => {
                if path.exists() {
                    fs::remove_file(&path).map_err(text)?;
                }
                return Err(other
                    .err()
                    .unwrap_or_else(|| "stale or oversized portion".into()));
            }
        };
        self.files.push_back(Entry {
            index: ticket.index,
            path: path.clone(),
            bytes,
        });
        Ok((path, false))
    }
}

type Job = (Ticket, tauri::UriSchemeResponder);

#[derive(Default)]
struct Queue {
    latest: Option<Ticket>,
    pending: Option<Job>,
    ready: Option<PathBuf>,
}

fn error() -> Response<Vec<u8>> {
    Response::builder()
        .status(409)
        .header("Access-Control-Allow-Origin", "http://tauri.localhost")
        .body(Vec::new())
        .unwrap()
}

fn worker(queue: Arc<Mutex<Queue>>, dir: PathBuf, clips: Vec<Clip>) {
    let mut cache = Cache::default();
    loop {
        let job = queue.lock().unwrap().pending.take();
        let Some((ticket, reply)) = job else {
            std::thread::park();
            continue;
        };
        let stale = || queue.lock().unwrap().latest != Some(ticket);
        let result = cache.get(&dir, ticket, &clips[ticket.index], stale);
        let response = match result {
            Ok((path, hit)) => {
                let mut state = queue.lock().unwrap();
                if state.latest != Some(ticket) {
                    error()
                } else {
                    state.ready = Some(path);
                    Response::builder()
                        .header("Cache-Control", "no-store")
                        .header("Access-Control-Allow-Origin", "http://tauri.localhost")
                        .body(hit.to_string().into_bytes())
                        .unwrap()
                }
            }
            Err(reason) => {
                eprintln!("{ticket:?}: {reason}");
                error()
            }
        };
        reply.respond(response);
    }
}

fn read(state: &Queue, mut request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let (Some(ticket), Some(path)) = (state.latest, &state.ready) else {
        return error();
    };
    if request.uri().path() != format!("/read/{}/{}", ticket.revision, ticket.sequence) {
        return error();
    }
    let encoded = percent_encoding::utf8_percent_encode(
        path.to_str().unwrap(),
        percent_encoding::NON_ALPHANUMERIC,
    );
    *request.uri_mut() = format!("/{encoded}").parse().unwrap();
    crate::library::preview(&request, |p| p == path)
}

#[test]
fn preview_requires_both_the_current_revision_and_a_new_seek() {
    let first = Ticket::parse("/render/3/8/1").unwrap();
    for invalid in ["/render/3/7/2", "/render/3/8/1", "/render/2/9/2"] {
        assert!(!Ticket::parse(invalid).unwrap().follows(first));
    }
    assert!(Ticket::parse("/render/4/9/1").unwrap().follows(first));
    assert!(Ticket::parse("/render/4/9/../2").is_none());
    let state = Queue {
        latest: Some(first),
        ready: Some("missing".into()),
        ..Default::default()
    };
    for old in ["/read/2/8", "/read/3/7"] {
        let request = Request::builder().uri(old).body(Vec::new()).unwrap();
        assert_eq!(read(&state, request).status(), 409);
    }
}

// This test never shows the window. Only the local monitor guard can
// reveal it, after checking the hidden HWND, with SWP_NOACTIVATE.
#[test]
#[ignore = "requires an isolated local monitor guard and embedded debug UI"]
fn retouch_trial() {
    assert!(cfg!(debug_assertions) && !tauri::is_dev());
    let (dir, clips) = fixtures();
    let len = clips.len();
    let cache = dir.join("cache");
    fs::create_dir(&cache).unwrap();
    let profile = dir.join("profile");
    fs::create_dir(&profile).unwrap();
    let queue = Arc::new(Mutex::new(Queue::default()));
    let jobs = queue.clone();
    let renderer = std::thread::spawn(move || worker(jobs, cache, clips));
    let mut context = tauri::generate_context!();
    assert!(context.config().app.windows.is_empty());
    context
        .config_mut()
        .identifier
        .push_str(&format!(".dev.preview-{}", std::process::id()));
    tauri::Builder::default()
        .any_thread()
        .invoke_handler(|invoke| {
            if invoke.message.command() != "settings_get" {
                return false;
            }
            invoke
                .resolver
                .resolve(crate::settings::Settings::default());
            true
        })
        .register_asynchronous_uri_scheme_protocol("asset", move |ctx, request, reply| {
            if ctx.webview_label() != "preview" {
                return reply.respond(error());
            }
            let mut state = queue.lock().unwrap();
            let Some(ticket) = Ticket::parse(request.uri().path()) else {
                return reply.respond(read(&state, request));
            };
            if ticket.index >= len || state.latest.is_some_and(|last| !ticket.follows(last)) {
                return reply.respond(error());
            }
            state.latest = Some(ticket);
            state.ready = None;
            let previous = state.pending.replace((ticket, reply));
            drop(state);
            if let Some((_, obsolete)) = previous {
                obsolete.respond(error());
            }
            renderer.thread().unpark();
        })
        .setup(move |app| {
            let url = tauri::WebviewUrl::App("index.html?surface=retouch&trial=1".into());
            let window = tauri::WebviewWindowBuilder::new(app, "preview", url)
                .visible(false)
                .focused(false)
                .focusable(false)
                .decorations(false)
                .skip_taskbar(true)
                .resizable(false)
                .disable_drag_drop_handler()
                .data_directory(profile)
                .inner_size(800., 500.)
                .build()?;
            eprintln!("hidden preview {}", window.hwnd()?.0 as isize);
            Ok(())
        })
        .run(context)
        .unwrap();
}
