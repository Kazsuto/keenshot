//! First save of a private draft. Keep received projects and raw imports
//! outside the set of paths we can ever move or retire.
use super::*;
use admission::directory;
use admission::{member, plain};
use sha2::{Digest, Sha256};
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;

/// A free name in the export folder. A folder has no extension.
fn free_name(parent: &Path, stem: &str, extension: &str) -> Result<String, String> {
    let dot = if extension.is_empty() { "" } else { "." };
    for n in 1..=9999 {
        let name = match n {
            1 => format!("{stem}{dot}{extension}"),
            n => format!("{stem}-{n}{dot}{extension}"),
        };
        if !occupied(&parent.join(&name))? {
            return Ok(name);
        }
    }
    Err("destination in use".into())
}

/// One note per export in progress: the folder that holds its stage.
const EXPORTS: &str = "video-exports";
const RENDERED: &str = "output.mp4";

fn export_stage(parent: &Path, stamp: u128) -> PathBuf {
    parent.join(format!(".export-{stamp}.part"))
}

/// Takes away what an export left in its stage: a file, or the folder of a guide.
fn clear(stage: &Path) -> Result<(), String> {
    let path = stage.join(RENDERED);
    if !occupied(&path)? {
        return Ok(());
    }
    if !fs::symlink_metadata(&path).map_err(text)?.is_dir() {
        drop(member(stage, RENDERED)?);
        return fs::remove_file(path).map_err(text);
    }
    // Refuses a link put there meanwhile. What it holds goes one by one: a guide has only files.
    let lock = directory(&path)?;
    for item in fs::read_dir(&path).map_err(text)? {
        fs::remove_file(item.map_err(text)?.path()).map_err(text)?;
    }
    drop(lock);
    fs::remove_dir(path).map_err(text)
}

fn stamp() -> Result<u128, String> {
    Ok(std::time::UNIX_EPOCH.elapsed().map_err(text)?.as_nanos())
}

// Preflight only. A concurrent writer can still fill the disk.
pub(super) fn check_space(parent: &Path, media: u64) -> Result<(), String> {
    let path = HSTRING::from(parent);
    let mut available = 0;
    // SAFETY: path is terminated, available is writable for this call.
    unsafe { GetDiskFreeSpaceExW(&path, Some(&mut available), None, None) }.map_err(text)?;
    if media
        .checked_add(2 * MAX_BYTES)
        .is_none_or(|n| n > available)
    {
        return Err("not enough space for video project".into());
    }
    Ok(())
}

pub(super) fn delete_on_close(file: &File, delete: bool) -> Result<(), String> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: delete };
    // SAFETY: the exclusively created file owns this handle with DELETE
    // access, and info is an initialized buffer of the required size.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            FileDispositionInfo,
            std::ptr::from_ref(&info).cast(),
            size_of_val(&info) as u32,
        )
    }
    .map_err(text)
}

// Even process termination during a long copy should leave no partial MP4.
pub(crate) fn copy_media(
    input: &File,
    target: &Path,
    progress: impl FnMut(u64),
) -> Result<[u8; 32], String> {
    copy_into(input, create(target)?, progress)
}

pub(super) fn create(target: &Path) -> Result<File, String> {
    let output = File::options()
        .write(true)
        .create_new(true)
        .access_mode((FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE).0)
        .share_mode(0)
        .open(target)
        .map_err(text)?;
    delete_on_close(&output, true)?;
    Ok(output)
}

fn copy_into(
    mut input: &File,
    mut output: File,
    mut progress: impl FnMut(u64),
) -> Result<[u8; 32], String> {
    input.rewind().map_err(text)?;
    let len = input.metadata().map_err(text)?.len();
    let mut block = [0; 64 * 1024];
    let mut copied = 0;
    let mut hash = Sha256::new();
    while copied < len {
        let n = input.read(&mut block).map_err(text)?;
        if n == 0 {
            return Err("incomplete media".into());
        }
        output.write_all(&block[..n]).map_err(text)?;
        hash.update(&block[..n]);
        copied += n as u64;
        progress(copied);
    }
    output.sync_all().map_err(text)?;
    delete_on_close(&output, false)?;
    Ok(hash.finalize().into())
}

// Only files exclusively created here can be retired. A name alone is not
// proof of ownership after reopening the project for verification.
fn identity(file: &File) -> Result<(u32, u32, u32), String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the live file owns this handle and info is an exact-size output.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.map_err(text)?;
    // The pending delete on an exclusive new file can report zero links.
    if info.nNumberOfLinks > 1 || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err("shared or redirected file".into());
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

fn retire(path: &Path, expected: (u32, u32, u32)) -> Result<(), String> {
    if !occupied(path)? {
        return Ok(());
    }
    let file = File::options()
        .access_mode((FILE_READ_ATTRIBUTES | DELETE).0)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .map_err(text)?;
    if identity(&file)? != expected {
        return Err("staged file replaced".into());
    }
    delete_on_close(&file, true)
}

pub(super) fn replace_take(file: File, part: &Path, path: &Path) -> Result<(), String> {
    let staged = identity(&file)?;
    delete_on_close(&file, false)?;
    drop(file);
    if let Err(error) = fs::rename(part, path) {
        retire(part, staged)?;
        return Err(text(error));
    }
    Ok(())
}

fn move_new(from: &Path, to: &Path) -> Result<(), String> {
    // SAFETY: both paths are terminated and alive. No replace or copy flag.
    unsafe {
        MoveFileExW(
            &HSTRING::from(from),
            &HSTRING::from(to),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(text)
}

fn resolved(path: &Path) -> Result<PathBuf, String> {
    Ok(PathBuf::from(
        fs::canonicalize(path)
            .map_err(text)?
            .to_string_lossy()
            .to_lowercase(),
    ))
}

// Even a dangling link occupies a name. Never follow it to test existence.
pub(super) fn occupied(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(text(e)),
    }
}

// The caller supplies two trusted roots from the local profile, never a
// path from a descriptor. Only a numeric local id can address a draft.
pub(crate) struct Storage<'a> {
    pub data: &'a Path,
    pub temp: &'a Path,
}

impl Storage<'_> {
    pub fn draft(&self, id: u128) -> PathBuf {
        self.data.join("video-drafts").join(id.to_string())
    }

    pub fn checked_drafts(&self) -> Result<File, String> {
        directory(&self.data.join("video-drafts"))
    }

    fn prepare(&self, estimate: u64) -> Result<(u128, PathBuf), String> {
        let _profile = directory(self.data)?;
        if resolved(self.data)?.starts_with(resolved(self.temp)?) {
            return Err("temporary profile".into());
        }
        let root = self.data.join("video-drafts");
        if !occupied(&root)? {
            fs::create_dir(&root).map_err(text)?;
        }
        let _drafts = self.checked_drafts()?;
        check_space(&root, estimate)?;
        let id = stamp()?;
        Ok((id, self.draft(id)))
    }

    pub fn begin(&self, estimate: u64) -> Result<(u128, PathBuf), String> {
        let (id, folder) = self.prepare(estimate)?;
        fs::create_dir(&folder).map_err(text)?;
        Ok((id, folder))
    }

    /// Whether the disk can still take `margin` more, then the second copy of the film that finishing or recovering this
    /// take may need.
    pub fn room(&self, id: u128, margin: u64) -> bool {
        let draft = self.draft(id);
        fs::metadata(draft.join(SOURCE))
            .map_err(text)
            .and_then(|film| check_space(&draft, film.len().saturating_add(margin)))
            .inspect_err(|error| eprintln!("take space: {error}"))
            .is_ok()
    }

    fn open_take(&self, draft: &Path) -> Result<File, String> {
        if occupied(&draft.join(Slot::Recovery.name()))?
            || occupied(&draft.join(Slot::Saved.name()))?
        {
            return Err("already finalized".into());
        }
        let media = File::options()
            .read(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(draft.join(SOURCE))
            .map_err(text)?;
        crate::library::regular_size(&media)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: media owns the handle and info is an exact-size output buffer.
        unsafe { GetFileInformationByHandle(HANDLE(media.as_raw_handle()), &mut info) }
            .map_err(text)?;
        if info.nNumberOfLinks != 1 {
            return Err("shared recording".into());
        }
        Ok(media)
    }

    // Called after the recorder finalizes its own file in a fresh private draft.
    pub fn finish_take(&self, id: u128, project: &Project) -> Result<(), String> {
        let draft = self.draft(id);
        let _lock = directory(&draft)?;
        let media = self.open_take(&draft)?;
        media.sync_all().map_err(text)?;
        drop(media);
        Slot::Recovery.save(&draft, project)
    }

    pub fn recorded(
        &self,
        id: u128,
        roles: &[(u32, Role)],
        gestures: Option<[u8; 32]>,
        pointer: Option<pointer::Pointer>,
        mut marks: Vec<i64>,
        mut drawings: Vec<drawings::Drawing>,
    ) -> Result<(), String> {
        let draft = self.draft(id);
        let _lock = directory(&draft)?;
        let media = self.open_take(&draft)?;
        let ids: Vec<_> = roles.iter().map(|&(id, _)| id).collect();
        let size = mp4::finish_audio(&media, &ids)?;
        let part = draft.join(recovery::ALIGNED);
        let path = draft.join(SOURCE);
        let media = if let Some(file) =
            mp4::align_take(&media, media.metadata().map_err(text)?.len(), &part)?
        {
            drop(media);
            replace_take(file, &part, &path)?;
            self.open_take(&draft)?
        } else {
            media
        };
        let sha256 = admission::digest(&media)?;
        drop(media);
        let mut audio = Vec::new();
        for (stream, id) in media::recorded_streams(&path)? {
            let &(_, role) = roles
                .iter()
                .find(|&&(track, _)| track == id)
                .ok_or("unknown recorded track")?;
            audio.push(Track {
                stream,
                role,
                percent: 100,
                shift_ms: 0,
                clean: None,
            });
        }
        if audio.len() != roles.len() {
            return Err("missing recorded track".into());
        }
        let mut project = Self::initial(&path, sha256, size, audio)?;
        project.gestures = gestures;
        project.pointer = pointer.filter(|_| gestures.is_some());
        marks.retain(|at| (0..project.duration).contains(at));
        marks.sort_unstable();
        marks.dedup();
        marks.truncate(MAX_MARKS);
        project.marks = marks;
        // One that came and left during a pause shows on no picture.
        for drawing in &mut drawings {
            drawing.span.end = drawing.span.end.min(project.duration);
        }
        drawings.retain(|d| d.span.start >= 0 && !d.span.is_empty());
        drawings.truncate(drawings::MAX);
        project.drawings = drawings;
        // One whose record is not there must not cost the take.
        if drawings::salvage(&draft, &mut project, false)? {
            recovery::write_note(&draft, recovery::LOST, "")?;
        }
        self.finish_take(id, &project)
    }

    pub fn receive(&self, folder: &Path) -> Result<(u128, WorkingCopy), String> {
        let (id, work) = self.prepare(0)?;
        if occupied(&work)? {
            return Err("draft in use".into());
        }
        let copy = WorkingCopy::receive(folder, &work).inspect_err(|_| self.drop_refused(id))?;
        Ok((id, copy))
    }

    // Nothing lists a draft without a descriptor. What cannot go now goes at the next launch.
    fn drop_refused(&self, id: u128) {
        if self.draft(id).exists() {
            if let Err(error) = self.abandon(id) {
                eprintln!("refused video copy: {error}");
            }
        }
    }

    pub fn import(&self, parent: &Path, name: &str) -> Result<u128, String> {
        let original = member(parent, name)?;
        let (size, tracks) = mp4::inspect(&original)?;
        let (id, folder) = self.begin(original.metadata().map_err(text)?.len())?;
        Self::admit(&original, &folder, size, tracks).inspect_err(|_| self.drop_refused(id))?;
        Ok(id)
    }

    fn admit(
        original: &File,
        folder: &Path,
        size: (u32, u32),
        tracks: usize,
    ) -> Result<(), String> {
        let path = folder.join(SOURCE);
        let sha256 = copy_media(original, &path, |_| {})?;
        let lock = admission::source(folder)?;
        if admission::digest(&lock)? != sha256 {
            return Err("import changed".into());
        }
        let levels = retouch::project_levels(&path)?;
        if tracks != levels.len() {
            return Err("missing audio tracks".into());
        }
        let audio = levels
            .iter()
            .map(|t| Track {
                stream: t.stream,
                role: Role::Unlabeled,
                percent: 100,
                shift_ms: 0,
                clean: None,
            })
            .collect();
        Slot::Recovery.save(folder, &Self::initial(&path, sha256, size, audio)?)
    }

    pub(super) fn initial(
        path: &Path,
        sha256: [u8; 32],
        size: (u32, u32),
        audio: Vec<Track>,
    ) -> Result<Project, String> {
        Ok(Project {
            version: VERSION,
            revision: 1,
            source: SOURCE.into(),
            sha256,
            size,
            duration: media::Frames::open(path, None)?.project_length(path)?,
            gestures: None,
            pointer: None,
            audio,
            cuts: vec![],
            masks: vec![],
            silence: vec![],
            zooms: vec![],
            speeds: vec![],
            marks: vec![],
            settled: vec![],
            waits: vec![],
            pauses: vec![],
            drawings: vec![],
            drawings_hidden: false,
            reframe: Default::default(),
            backdrop: None,
            profile: None,
            movie: None,
            gif: None,
            sounds: vec![],
            dips: vec![],
            guide: None,
            output_scale: 1.,
        })
    }

    // Validate the entire local path before canonicalizing or probing it.
    // Used for Quick captures and export destinations as well as projects.
    pub fn output_folder(&self, parent: &Path) -> Result<File, String> {
        let lock = directory(parent)?;
        let path = resolved(parent)?;
        if path.starts_with(resolved(self.data)?) || path.starts_with(resolved(self.temp)?) {
            return Err("private or temporary destination".into());
        }
        for dir in parent.ancestors() {
            for slot in [Slot::Saved, Slot::Recovery] {
                if occupied(&dir.join(slot.name()))? {
                    return Err("nested video project".into());
                }
            }
        }
        crate::settings::destination(parent, self.data, self.temp)?;
        Ok(lock)
    }

    fn destination(&self, parent: &Path, name: &str) -> Result<File, String> {
        if !plain(name) {
            return Err("invalid project name".into());
        }
        let lock = self.output_folder(parent)?;
        if occupied(&parent.join(name))? {
            return Err("destination in use".into());
        }
        crate::settings::probe(parent)?;
        Ok(lock)
    }

    /// Gives the name of the new file, or folder without an `extension`: the first free one once it is ready, so what came
    /// meanwhile is never replaced.
    /// `publish` has the last word on it, and what it answers is kept until the file has its name.
    // A failed renderer can leave bytes behind. The public destination
    // appears only after the writer has closed and the file is synced.
    pub fn export<T>(
        &self,
        parent: &Path,
        stem: &str,
        extension: &str,
        estimate: u64,
        render: impl FnOnce(&Path) -> Result<(), String>,
        publish: impl FnOnce() -> Result<T, String>,
    ) -> Result<String, String> {
        let _destination = self.destination(parent, &free_name(parent, stem, extension)?)?;
        check_space(parent, estimate)?;
        let stamp = stamp()?;
        let stage = export_stage(parent, stamp);
        // A stopped export leaves its stage in the user's folder: note where, for the next launch.
        let notes = self.data.join(EXPORTS);
        if !occupied(&notes)? {
            fs::create_dir(&notes).map_err(text)?;
        }
        let _notes = directory(&notes)?;
        let note = notes.join(stamp.to_string());
        File::create_new(&note)
            .and_then(|mut f| {
                f.write_all(parent.as_os_str().as_encoded_bytes())?;
                f.sync_all()
            })
            .map_err(text)?;
        fs::create_dir(&stage).map_err(text)?;
        let path = stage.join(RENDERED);
        let result = (|| {
            let _lock = directory(&stage)?;
            render(&path)?;
            // `render` syncs the files of a folder itself.
            if !extension.is_empty() {
                File::options()
                    .write(true)
                    .open(&path)
                    .and_then(|f| f.sync_all())
                    .map_err(text)?;
            }
            let _allowed = publish()?;
            loop {
                let name = free_name(parent, stem, extension)?;
                let to = parent.join(&name);
                match move_new(&path, &to) {
                    // Another export has just taken it.
                    Err(_) if occupied(&to)? => {}
                    moved => return moved.map(|()| name),
                }
            }
        })();
        if result.is_err() {
            let _ = clear(&stage);
        }
        if fs::remove_dir(stage).is_ok() {
            let _ = fs::remove_file(note);
        }
        result
    }

    pub(super) fn sweep_exports(&self) -> bool {
        let root = self.data.join(EXPORTS);
        let (Ok(_lock), Ok(items)) = (directory(&root), fs::read_dir(&root)) else {
            return true;
        };
        let mut done = true;
        for item in items.flatten() {
            let name = item.file_name();
            let stamp = name.to_str().and_then(|s| s.parse::<u128>().ok());
            if let Some(stamp) = stamp.filter(|n| *name == *n.to_string()) {
                done &= Self::sweep_export(&root, stamp).is_ok();
            }
        }
        done
    }

    fn sweep_export(root: &Path, stamp: u128) -> Result<(), String> {
        let name = stamp.to_string();
        let mut parent = String::new();
        member(root, &name)?
            .take(MAX_BYTES)
            .read_to_string(&mut parent)
            .map_err(text)?;
        let parent = Path::new(&parent);
        // An unplugged drive is no failure. Its note waits for it.
        if !occupied(parent)? {
            return Ok(());
        }
        let stage = export_stage(parent, stamp);
        if occupied(&stage)? {
            let lock = directory(&stage)?;
            clear(&stage)?;
            drop(lock);
            fs::remove_dir(stage).map_err(text)?;
        }
        fs::remove_file(root.join(name)).map_err(text)
    }

    pub fn save_as(
        &self,
        id: u128,
        parent: &Path,
        name: &str,
        progress: impl FnMut(u64),
    ) -> Result<(), String> {
        let _destination = self.destination(parent, name)?;
        let target = parent.join(name);
        let work = self.draft(id);
        let workspace = directory(&work)?;
        recovery::retained(&work)?;
        if occupied(&work.join(gestures::PENDING))? {
            return Err("gesture removal pending".into());
        }
        if let Some(state) = Snapshot::interrupted(&work)? {
            let _published = state.publish(parent, &target, progress)?;
            drop(state);
            drop(workspace);
            self.saved(id);
            return Ok(());
        }
        for (slot, other) in [(Slot::Saved, Slot::Recovery), (Slot::Recovery, Slot::Saved)] {
            if !occupied(&work.join(slot.name()))? {
                let project = Project::read(&member(&work, other.name())?)?;
                slot.save(&work, &project)?;
            }
        }
        let state = Snapshot::read(&work)?;
        // Never publish caches or silently discard unknown files.
        let mut expected = 3;
        for name in recovery::NOTES
            .into_iter()
            .chain([gestures::NAME, drawings::NAME])
        {
            expected += usize::from(occupied(&work.join(name))?);
        }
        if fs::read_dir(&work).map_err(text)?.count() != expected {
            return Err("unexpected draft contents".into());
        }
        if resolved(&work)?.components().next() == resolved(parent)?.components().next() {
            let trim = drawings::Trim::prepare(&work, &[&state.saved, &state.recovery])?;
            drop(state);
            drop(workspace);
            // The folder itself becomes the project: what only concerns the draft leaves it first.
            let moved = trim
                .apply(&work)
                .and_then(|()| move_new(&work, &target))
                .inspect_err(|_| trim.cancel(&work));
            if moved.is_ok() {
                // What is left in the profile now goes at the next launch.
                if let Err(error) = recovery::restore(&work) {
                    eprintln!("saved video draft: {error}");
                }
            }
            return moved;
        }

        // Hold the checked destination open through retirement.
        let _published = state.publish(parent, &target, progress)?;
        drop(state);
        drop(workspace);
        self.saved(id);
        Ok(())
    }

    /// The project is published. A draft that cannot go now is marked, and goes at the next launch.
    fn saved(&self, id: u128) {
        if let Err(error) = self.abandon(id) {
            eprintln!("saved video draft: {error}");
        }
    }
}

struct Snapshot {
    saved: Project,
    recovery: Project,
    media: File,
    track: Option<File>,
    drawings: Option<File>,
    _documents: Vec<File>,
}

impl Snapshot {
    // In a local draft only, an unfinished JSON document may accompany
    // the last valid slot. Never treat a complete but unsupported edit,
    // a locked document or a failed source check as a torn write.
    fn interrupted(folder: &Path) -> Result<Option<Self>, String> {
        let mut interrupted = occupied(&folder.join(recovery::MANUAL))?;
        for entry in fs::read_dir(folder).map_err(text)? {
            interrupted |= entry
                .map_err(text)?
                .path()
                .extension()
                .is_some_and(|ext| ext == "part");
        }
        let mut documents = Vec::new();
        let mut read = |slot: Slot| -> Result<Option<Project>, String> {
            if !occupied(&folder.join(slot.name()))? {
                return Ok(None);
            }
            let file = member(folder, slot.name())?;
            let bytes = Project::bytes(&file)?;
            documents.push(file);
            match serde_json::from_slice::<Project>(&bytes) {
                Ok(project) => {
                    project.timeline()?;
                    Ok(Some(project))
                }
                Err(e) if e.is_eof() => {
                    interrupted = true;
                    Ok(None)
                }
                Err(e) => Err(text(e)),
            }
        };
        let saved = read(Slot::Saved)?;
        let recovery = read(Slot::Recovery)?;
        if !interrupted {
            return Ok(None);
        }
        let (saved, recovery) = match (saved, recovery) {
            (Some(a), Some(b)) => (a, b),
            (Some(project), None) | (None, Some(project)) => (project.clone(), project),
            (None, None) => return Err("no readable video project".into()),
        };
        Self::checked(folder, documents, saved, recovery).map(Some)
    }

    fn publish(
        &self,
        parent: &Path,
        target: &Path,
        progress: impl FnMut(u64),
    ) -> Result<(File, Self), String> {
        check_space(
            parent,
            gestures::total_bytes(&self.media, &[&self.track, &self.drawings])?,
        )?;
        let stage = parent.join(format!(".video-{}.part", stamp()?));
        fs::create_dir(&stage).map_err(text)?;
        let lock = directory(&stage)?;
        let stage_id = identity(&lock)?;
        let mut owned = Vec::new();
        let result = (|| {
            let mut new_file = |name: &str| {
                let path = stage.join(name);
                let file = create(&path)?;
                owned.push((path, identity(&file)?));
                Ok::<_, String>(file)
            };
            if copy_into(&self.media, new_file(SOURCE)?, progress)? != self.saved.sha256 {
                return Err("draft changed during copy".into());
            }
            if let Some(track) = &self.track {
                let hash = copy_into(track, new_file(gestures::NAME)?, |_| {})?;
                if Some(hash) != self.saved.gestures {
                    return Err("gesture copy changed".into());
                }
            }
            if let Some(drawn) = &self.drawings {
                let mut file = new_file(drawings::NAME)?;
                let names = self.saved.records().chain(self.recovery.records());
                drawings::copy_to(drawn, &mut file, names)?;
                delete_on_close(&file, false)?;
            }
            for (slot, project) in [(Slot::Recovery, &self.recovery), (Slot::Saved, &self.saved)] {
                let mut file = new_file(slot.name())?;
                file.write_all(&serde_json::to_vec(project).map_err(text)?)
                    .map_err(text)?;
                file.sync_all().map_err(text)?;
                delete_on_close(&file, false)?;
            }
            self.verify(&stage)?;
            if fs::read_dir(&stage).map_err(text)?.count() != owned.len() {
                return Err("unexpected staged contents".into());
            }
            drop(lock);
            move_new(&stage, target)
        })();
        if let Err(error) = result {
            let lock = directory(&stage).map_err(|_| format!("{error}, incomplete cleanup"))?;
            if identity(&lock) != Ok(stage_id) {
                return Err(format!("{error}, incomplete cleanup"));
            }
            let mut failed = false;
            for (path, expected) in owned {
                failed |= retire(&path, expected).is_err();
            }
            drop(lock);
            if fs::remove_dir(&stage).is_err() || failed {
                return Err(format!("{error}, incomplete cleanup"));
            }
            return Err(error);
        }
        // After the rename we cannot safely remove a target we cannot verify.
        directory(target)
            .and_then(|lock| self.verify(target).map(|copy| (lock, copy)))
            .map_err(|error| {
                let contents = if self.track.is_some() {
                    "original and gestures"
                } else {
                    "original"
                };
                format!(
                    "copy created at {} ({contents}), draft retained, verification failed: {error}",
                    target.display()
                )
            })
    }

    fn verify(&self, folder: &Path) -> Result<Self, String> {
        #[cfg(test)]
        if tests::FAIL_VERIFY.with(|path| path.borrow().as_path() == folder) {
            return Err("injected final read failure".into());
        }
        let checked = Self::read(folder)?;
        if checked.saved != self.saved || checked.recovery != self.recovery {
            return Err("saved project mismatch".into());
        }
        Ok(checked)
    }

    fn read(folder: &Path) -> Result<Self, String> {
        let documents = vec![
            member(folder, Slot::Saved.name())?,
            member(folder, Slot::Recovery.name())?,
        ];
        let saved = Project::read(&documents[0])?;
        let recovery = Project::read(&documents[1])?;
        Self::checked(folder, documents, saved, recovery)
    }

    fn checked(
        folder: &Path,
        documents: Vec<File>,
        saved: Project,
        recovery: Project,
    ) -> Result<Self, String> {
        if !saved.same_source(&recovery) {
            return Err("recovery belongs to another source".into());
        }
        let media = saved.check_source(folder)?;
        let track = gestures::checked(folder, &saved)?;
        let drawn = drawings::checked(folder, &saved)?;
        let latest = drawings::checked(folder, &recovery)?;
        Ok(Self {
            track,
            drawings: drawn.or(latest),
            saved,
            recovery,
            media,
            _documents: documents,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};

    thread_local! {
        pub(super) static FAIL_VERIFY: std::cell::RefCell<PathBuf> = const { std::cell::RefCell::new(PathBuf::new()) };
    }

    #[test]
    fn a_failed_alignment_does_not_leave_a_partial_copy() {
        let dir = scratch("alignment");
        let path = dir.join("aligned.part");
        let mut file = create(&path).unwrap();
        file.write_all(b"partial").unwrap();
        file.rewind().unwrap();
        let mut bytes = vec![];
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"partial");
        drop(file);
        assert!(!path.exists());
        let target = dir.join(SOURCE);
        fs::write(&target, b"original").unwrap();
        let locked = File::options()
            .read(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        assert!(replace_take(create(&path).unwrap(), &path, &target).is_err());
        drop(locked);
        assert!(!path.exists());
        assert_eq!(fs::read(target).unwrap(), b"original");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn project_review_second_pass_reports_copy_when_final_read_fails() {
        let root = scratch("published-copy");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, folder) = store.begin(0).unwrap();
        let mut project = fixture(&folder);
        let journal = folder.join(gestures::NAME);
        fs::write(&journal, b"[1,[1,1,\"Arrow\",\"Move\"]]\n").unwrap();
        project.gestures = Some(admission::digest(&File::open(&journal).unwrap()).unwrap());
        Slot::Saved.save(&folder, &project).unwrap();
        let torn = folder.join(Slot::Recovery.name());
        fs::write(&torn, b"{").unwrap();

        let target = root.join("rescued");
        FAIL_VERIFY.set(target.clone());
        let error = store.save_as(id, &root, "rescued", |_| {}).unwrap_err();
        FAIL_VERIFY.set(PathBuf::new());
        assert_eq!(Slot::Saved.open(&folder).unwrap(), project);
        assert_eq!(fs::read(torn).unwrap(), b"{");
        for slot in [Slot::Saved, Slot::Recovery] {
            assert_eq!(slot.open(&target).unwrap(), project);
        }
        println!("save error: {error}");
        fs::remove_dir_all(root).unwrap();
        assert!(error.contains("injected final read failure"));
        assert!(error.contains(&format!("copy created at {}", target.display())));
        assert!(error.contains("gestures"));
        assert!(error.contains("draft retained, verification failed"));
    }

    #[test]
    #[ignore = "requires a second local volume"]
    fn project_review_late_copy_error_retires_only_our_files() {
        let root = scratch("copy-failure");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, folder) = store.begin(0).unwrap();
        let mut project = fixture(&folder);
        let journal = folder.join(gestures::NAME);
        fs::write(&journal, b"[1,[1,1,\"Arrow\",\"Move\"]]\n").unwrap();
        project.gestures = Some(admission::digest(&File::open(&journal).unwrap()).unwrap());
        for slot in [Slot::Saved, Slot::Recovery] {
            slot.save(&folder, &project).unwrap();
        }
        let destination = PathBuf::from(std::env::var_os("KEENSHOT_STORAGE_OUTPUT").unwrap())
            .join(format!("late-{}", std::process::id()));
        fs::create_dir(&destination).unwrap();
        let mut stage = None;
        let error = store
            .save_as(id, &destination, "saved", |_| {
                if stage.is_none() {
                    let path = fs::read_dir(&destination)
                        .unwrap()
                        .next()
                        .unwrap()
                        .unwrap()
                        .path();
                    // This exclusive create will fail immediately after the journal copy.
                    fs::write(path.join(Slot::Recovery.name()), b"neighbor").unwrap();
                    stage = Some(path);
                }
            })
            .unwrap_err();
        let stage = stage.unwrap();
        assert_eq!(
            fs::read(stage.join(Slot::Recovery.name())).unwrap(),
            b"neighbor"
        );
        assert_eq!(Slot::Saved.open(&folder).unwrap(), project);
        assert!(!destination.join("saved").exists());
        let remains = [SOURCE, gestures::NAME].map(|name| stage.join(name).exists());
        println!("save error {error}, copies left {remains:?}");
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(destination).unwrap();
        assert_eq!(remains, [false; 2]);
        assert!(error.contains("incomplete cleanup"));
    }

    #[test]
    fn project_review_torn_recovery_saves_a_clean_copy_with_protections() {
        let root = scratch("clean-copy");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, folder) = store.begin(0).unwrap();
        let mut project = fixture(&folder);
        let [kept, gone] = ["rect", "image"]
            .map(|kind| drawings::tests::lay(&folder, kind, [0, 0, 9, 9], [255, 0, 0, 255]));
        project.drawings.push(drawings::Drawing {
            span: 0..100,
            picture: kept.clone(),
            ..Default::default()
        });
        // The same for the sounds.
        let [heard, silent] = [3, 4].map(|n| sounds::tests::lay(&folder, 7, &[n; 960]));
        project.sounds.push(heard.clone());
        Slot::Saved.save(&folder, &project).unwrap();
        let torn = folder.join(Slot::Recovery.name());
        fs::write(&torn, b"{").unwrap();
        store.note_manual_take(id, &[]).unwrap();
        fs::write(folder.join("other.part"), b"keep").unwrap();
        assert_eq!(
            store.recover(id).unwrap(),
            recovery::Recovery::Current(project.clone())
        );
        // An edit that reads but is not supported is never taken for an unfinished one.
        let mut unsupported = project.clone();
        unsupported.version = 99;
        for (name, bytes) in [
            ("unknown", b"{\"version\":99}".to_vec()),
            ("unsupported", serde_json::to_vec(&unsupported).unwrap()),
        ] {
            fs::write(&torn, bytes).unwrap();
            assert!(store.save_as(id, &root, name, |_| {}).is_err());
            assert!(!root.join(name).exists());
            assert_eq!(Slot::Saved.open(&folder).unwrap(), project);
        }
        fs::write(&torn, b"{").unwrap();
        let result = store.save_as(id, &root, "clean", |_| {});
        if result.is_ok() {
            let clean = root.join("clean");
            assert_eq!(fs::read_dir(&clean).unwrap().count(), 4);
            assert!(drawings::read(&clean, &kept).is_ok());
            assert!(drawings::read(&clean, &gone).is_err());
            assert!(drawings::holds(&clean, &heard).unwrap());
            assert!(!drawings::holds(&clean, &silent).unwrap());
            for slot in [Slot::Saved, Slot::Recovery] {
                assert_eq!(slot.open(&clean).unwrap(), project);
            }
            // The draft gives way to the project, as in any other save. A file that is not ours stays.
            assert!(!store.drafted(id).unwrap());
            assert!(!folder.join(SOURCE).exists());
            assert_eq!(fs::read(folder.join("other.part")).unwrap(), b"keep");
        }
        fs::remove_dir_all(root).unwrap();
        result.unwrap();
    }

    #[test]
    fn a_refused_or_stopped_copy_leaves_nothing_and_a_stopped_export_goes_at_the_next_launch() {
        let root = scratch("refused");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let received = root.join("received");
        fs::create_dir(&received).unwrap();
        let project = fixture(&received);
        Slot::Saved.save(&received, &project).unwrap();
        let drafts = data.join("video-drafts");
        let count = || fs::read_dir(&drafts).unwrap().count();
        // Both descriptors are written after the whole film.
        recovery::full_after(0);
        assert!(store.receive(&received).is_err());
        assert_eq!(count(), 0);
        recovery::full_after(0);
        assert!(store.import(&received, SOURCE).is_err());
        assert_eq!(count(), 0);

        // Stopped before the descriptor. A take has its note, and is kept.
        let film = received.join(SOURCE);
        let (_, stopped) = store.begin(0).unwrap();
        fs::copy(&film, stopped.join(SOURCE)).unwrap();
        let (take, kept) = store.begin(0).unwrap();
        fs::copy(&film, kept.join(SOURCE)).unwrap();
        store.note_manual_take(take, &[]).unwrap();

        let exports = root.join("exports");
        fs::create_dir(&exports).unwrap();
        let stage = |n: u128| export_stage(&exports, n);
        // One noted here, one that belongs to another profile or program.
        let mut held = None;
        store
            .export(
                &exports,
                "film",
                "mp4",
                0,
                |path| {
                    fs::write(path, b"film").map_err(text)?;
                    held = Some(File::open(path).unwrap());
                    let note = fs::read_dir(data.join(EXPORTS)).unwrap().next().unwrap();
                    let note = note.unwrap().path();
                    fs::copy(&note, note.with_file_name("5")).map_err(text)?;
                    Err("stopped".into())
                },
                || Ok(()),
            )
            .unwrap_err();
        drop(held);
        for n in [5, 6] {
            fs::create_dir(stage(n)).unwrap();
            fs::write(stage(n).join(RENDERED), b"half a film").unwrap();
        }
        // Half a guide is a folder.
        let half = stage(7).join(RENDERED);
        fs::create_dir_all(&half).unwrap();
        fs::write(half.join("1.jpg"), b"a picture").unwrap();
        let notes = data.join(EXPORTS);
        fs::copy(notes.join("5"), notes.join("7")).unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(stage(5).join(RENDERED))
            .unwrap();
        assert!(!store.sweep());
        assert!(!stopped.exists() && kept.join(SOURCE).is_file());
        assert!(stage(5).join(RENDERED).is_file());
        drop(lock);
        assert!(store.sweep());
        assert!(!stage(5).exists() && !stage(7).exists());
        assert!(stage(6).join(RENDERED).is_file());
        assert_eq!(fs::read_dir(data.join(EXPORTS)).unwrap().count(), 0);
        assert_eq!(Slot::Saved.open(&received).unwrap(), project);
        fs::remove_dir_all(root).unwrap();
    }

    fn identity(path: &Path) -> (u32, u32, u32) {
        let file = File::open(path).unwrap();
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file is live and info is an exact-size output buffer.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.unwrap();
        (
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        )
    }

    fn profile(root: &Path) -> (PathBuf, PathBuf) {
        let data = root.join("app.keenshot.dev");
        let temp = root.join("temp");
        for name in ["history", "history-projects"] {
            fs::create_dir_all(data.join(name)).unwrap();
        }
        fs::create_dir(&temp).unwrap();
        fs::write(data.join("history/42.mp4"), b"history copy").unwrap();
        (data, temp)
    }

    fn record(store: &Storage, root: &Path) -> Project {
        let (id, folder) = store.begin(1024 * 1024).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        let mut take = fixture(&folder);
        let source = folder.join(SOURCE);
        let before = identity(&source);
        store.finish_take(id, &take).unwrap();
        assert_eq!(Slot::Recovery.open(&folder).unwrap(), take);
        Slot::Saved.save(&folder, &take).unwrap();
        take.revision += 1;
        take.silence.push(200..300);
        Slot::Recovery.save(&folder, &take).unwrap();
        let copy = |_| panic!("unexpected copy on the same volume");
        let busy = root.join("busy");
        fs::create_dir(&busy).unwrap();
        fs::write(busy.join("other"), b"keep").unwrap();
        assert!(store.save_as(id, root, "busy", copy).is_err());
        assert_eq!(fs::read(busy.join("other")).unwrap(), b"keep");
        assert_eq!(identity(&source), before);
        store.save_as(id, root, "take", copy).unwrap();
        assert!(!folder.exists());
        let target = root.join("take");
        let after = identity(&target.join(SOURCE));
        println!("Same volume: {before:?} -> {after:?}");
        assert_eq!(before, after);
        assert_eq!(Slot::Saved.open(&target).unwrap().revision, 1);
        assert_eq!(Slot::Recovery.open(&target).unwrap(), take);
        take
    }

    #[test]
    fn interrupted_export_does_not_replace_a_target_created_during_render() {
        let root = scratch("export-race");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let target = root.join("video.mp4");
        let render = |output: &Path| {
            fs::write(output, b"rendered").unwrap();
            fs::write(&target, b"other").unwrap();
            Ok(())
        };
        let name = store.export(&root, "video", "mp4", 0, render, || Ok(()));
        // Refused once it is whole, or without room for it: nothing of it stays.
        let refused = store.export(&root, "video", "mp4", 0, render, || {
            Err::<(), _>("refused".into())
        });
        let huge = u64::MAX / 2;
        let full = store.export(
            &root,
            "video",
            "mp4",
            huge,
            |_| panic!("no room"),
            || Ok(()),
        );
        assert_eq!(name.unwrap(), "video-2.mp4");
        assert_eq!(refused.unwrap_err(), "refused");
        assert!(full.unwrap_err().contains("not enough space"));
        assert_eq!(fs::read(&target).unwrap(), b"other");
        assert_eq!(fs::read(root.join("video-2.mp4")).unwrap(), b"rendered");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 4);
        assert_eq!(fs::read_dir(data.join(EXPORTS)).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_recorded_track_cannot_relabel_an_existing_or_shared_file() {
        let root = scratch("shared-recording");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, folder) = store.begin(0).unwrap();
        let project = fixture(&folder);
        let roles = [(2, Role::Microphone), (3, Role::System)];
        store.finish_take(id, &project).unwrap();
        assert!(store
            .recorded(id, &roles, None, None, vec![], vec![])
            .is_err());
        let (other, second) = store.begin(0).unwrap();
        fs::hard_link(folder.join(SOURCE), second.join(SOURCE)).unwrap();
        assert!(store
            .recorded(other, &roles, None, None, vec![], vec![])
            .is_err());
        assert!(!second.join("recovery.json").exists());
        fs::remove_file(second.join(SOURCE)).unwrap();
        assert_eq!(Slot::Recovery.open(&folder).unwrap(), project);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn direct_take_import_and_received_copy_outlive_history() {
        let root = scratch("durable");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let take = record(&store, &root);
        let moved = root.join("moved");
        fs::rename(root.join("take"), &moved).unwrap();
        let source = moved.join(SOURCE);
        // The very same file is valid only as a direct child of the selected folder.
        assert_eq!(
            store
                .import(&root, &format!(r"moved\{SOURCE}"))
                .unwrap_err(),
            "invalid filename"
        );
        let id = store.import(&moved, SOURCE).unwrap();
        let draft = store.draft(id);
        assert_ne!(identity(&source), identity(&draft.join(SOURCE)));
        let imported = Slot::Recovery.open(&draft).unwrap();
        assert_eq!(take.sha256, imported.sha256);
        assert!(imported
            .audio
            .iter()
            .all(|track| track.role == Role::Unlabeled));
        let (received_id, copy) = store.receive(&moved).unwrap();
        assert_eq!(copy.source, store.draft(received_id).join(SOURCE));
        assert_eq!(copy.project, Slot::Saved.open(&moved).unwrap());
        drop(copy);
        crate::history::tests::clear_trial_history(&data.join("history"));
        assert_eq!(Slot::Recovery.open(&draft).unwrap(), imported);
        assert_eq!(Slot::Recovery.open(&moved).unwrap(), take);
        assert_eq!(
            Slot::Saved.open(&store.draft(received_id)).unwrap().sha256,
            take.sha256
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn startup_only_enumerates_existing_draft_directories() {
        let root = scratch("draft-root");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let folder = data.join("video-drafts");
        assert!(store.checked_drafts().is_err());
        assert!(!folder.exists());
        fs::write(&folder, b"not a directory").unwrap();
        assert!(store.checked_drafts().is_err());
        assert_eq!(fs::read(folder).unwrap(), b"not a directory");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn space_and_destination_errors_do_not_create_a_project() {
        let root = scratch("destination");
        let (data, temp) = profile(&root);
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        assert!(store.begin(u64::MAX).is_err());
        assert!(store.begin(u64::MAX / 2).is_err());
        assert_eq!(fs::read_dir(data.join("video-drafts")).unwrap().count(), 0);
        let (take, folder) = store.begin(0).unwrap();
        fs::write(folder.join(SOURCE), b"film").unwrap();
        assert!(store.room(take, 0));
        assert!(
            !store.room(take, u64::MAX / 2),
            "suspended before the disk is full"
        );
        let missing = root.join("missing");
        for folder in [
            &missing,
            &data,
            &temp,
            &data.join("history"),
            &data.join("video-drafts"),
        ] {
            assert!(store.destination(folder, "new").is_err());
        }
        assert!(!missing.exists());
        for name in ["..", "dir/escape", r"..\other", "test:ads", "NUL"] {
            assert!(store.destination(&root, name).is_err());
            assert_eq!(store.import(&root, name).unwrap_err(), "invalid filename");
        }
        let nested = root.join("project");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("project.json"), b"other").unwrap();
        assert!(store.destination(&nested, "nested").is_err());
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        assert!(move_new(&other, &nested).is_err());
        assert_eq!(fs::read(nested.join("project.json")).unwrap(), b"other");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "isolated multi-process trial on two local volumes"]
    fn storage_trial() {
        let env_path = |key| PathBuf::from(std::env::var_os(key).unwrap());
        let root = env_path("KEENSHOT_STORAGE_PROFILE");
        let destination = env_path("KEENSHOT_STORAGE_OUTPUT");
        let original = env_path("KEENSHOT_STORAGE_INPUT");
        let data = root.join("app.keenshot.dev");
        let temp = root.join("temp");
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let hash = admission::digest(&File::open(&original).unwrap()).unwrap();
        let moved = destination.join("moved");
        println!("PID {}", std::process::id());
        match std::env::var("KEENSHOT_STORAGE_STEP").unwrap().as_str() {
            "interrupt" => {
                profile(&root);
                record(&store, &root);
                let id = store
                    .import(
                        original.parent().unwrap(),
                        original.file_name().unwrap().to_str().unwrap(),
                    )
                    .unwrap();
                let folder = store.draft(id);
                let imported = Slot::Recovery.open(&folder).unwrap();
                assert_eq!(hash, imported.sha256);
                assert_eq!(imported.size, (1920, 1080));
                assert_eq!(imported.audio.len(), 2);
                println!(
                    "Imported {id}: {:?} ticks {} tracks {}",
                    imported.size,
                    imported.duration,
                    imported.audio.len()
                );
                store
                    .save_as(id, &destination, "saved", |n| {
                        assert!(n < fs::metadata(&original).unwrap().len());
                        println!("Interrupted at {n} bytes");
                        std::process::exit(42);
                    })
                    .unwrap();
                panic!("copy not interrupted");
            }
            "resume" => {
                let id = std::env::var("KEENSHOT_STORAGE_ID")
                    .unwrap()
                    .parse()
                    .unwrap();
                let folder = store.draft(id);
                let draft = Snapshot::read(&folder).unwrap();
                assert_eq!(hash, draft.saved.sha256);
                drop(draft);
                let mut bytes = 0;
                store
                    .save_as(id, &destination, "saved", |n| bytes = n)
                    .unwrap();
                assert_eq!(bytes, fs::metadata(&original).unwrap().len());
                assert!(!folder.exists());
                fs::rename(destination.join("saved"), &moved).unwrap();
                println!("Copied and verified {bytes} bytes, retired draft and moved project");
            }
            "restart" => {
                assert_eq!(Snapshot::read(&moved).unwrap().saved.sha256, hash);
                crate::history::tests::clear_trial_history(&data.join("history"));
                let (id, copy) = store.receive(&moved).unwrap();
                assert_eq!(hash, copy.project.sha256);
                assert_eq!(copy.source, store.draft(id).join(SOURCE));
                assert_eq!(Snapshot::read(&moved).unwrap().recovery.sha256, hash);
                assert_eq!(
                    Snapshot::read(&root.join("take"))
                        .unwrap()
                        .recovery
                        .revision,
                    2
                );
                println!("Cleared history, reopened moved project and original take");
            }
            _ => panic!("unknown test step"),
        }
    }
}
