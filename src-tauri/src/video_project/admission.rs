//! The caller selects the directory and supplies a fresh destination below
//! the private profile. Neither is read from the project.
use super::*;
use sha2::{Digest, Sha256};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::PathBuf;
use storage::occupied;
use windows::core::{HSTRING, PWSTR};
use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    NtCreateFile, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_NO_RECALL, FILE_OPEN_REPARSE_POINT,
    FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows::Win32::Foundation::{HANDLE, OBJ_CASE_INSENSITIVE, UNICODE_STRING};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::IO_STATUS_BLOCK;

pub(super) fn plain(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains([':', '*', '?', '"', '<', '>', '|', '/', '\\'])
        && !name.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "NUL" | "CON" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
        })
}

// Open the device itself by its local NT name. Never resolve a drive letter
// again, nor follow the name of any previously checked directory.
pub(super) fn directory(path: &Path) -> Result<File, String> {
    let raw = path.to_str().ok_or("invalid path")?;
    let tail = raw.get(3..).ok_or("no directory")?;
    if raw.len() > 32767
        || raw.as_bytes()[1] != b':'
        || !raw.as_bytes()[0].is_ascii_alphabetic()
        || !matches!(raw.as_bytes()[2], b'\\' | b'/')
        || !tail.split(['/', '\\']).all(plain)
        || !crate::links::on_this_pc(path)
    {
        return Err("invalid project path".into());
    }
    let drive = HSTRING::from(&raw[..2]);
    let mut buffer = [0; 1024];
    // SAFETY: drive is NUL terminated, buffer lives through the call.
    let len = unsafe { QueryDosDeviceW(&drive, Some(&mut buffer)) } as usize;
    let device =
        String::from_utf16(buffer[..len].split(|c| *c == 0).next().unwrap_or(&[])).map_err(text)?;
    if !device
        .strip_prefix(r"\Device\HarddiskVolume")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("not a local volume".into());
    }
    let mut root = open(None, &format!("{device}\\"), None)?;
    for part in tail.split(['/', '\\']) {
        root = open(Some(&root), part, None)?;
    }
    Ok(root)
}

/// `share` is what others can do to the file meanwhile. Without it, a directory.
fn open(parent: Option<&File>, name: &str, share: Option<FILE_SHARE_MODE>) -> Result<File, String> {
    let directory = share.is_none();
    let mut wide: Vec<_> = name.encode_utf16().collect();
    let len = u16::try_from(wide.len() * 2).map_err(text)?;
    let name = UNICODE_STRING {
        Length: len,
        MaximumLength: len,
        Buffer: PWSTR(wide.as_mut_ptr()),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent
            .map(|f| HANDLE(f.as_raw_handle()))
            .unwrap_or_default(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut handle = HANDLE::default();
    let mut status = IO_STATUS_BLOCK::default();
    let (access, share, kind) = if let Some(share) = share {
        (
            FILE_GENERIC_READ,
            share,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_NO_RECALL,
        )
    } else {
        // FILE_DIRECTORY_FILE excludes NO_RECALL. Check the returned type instead.
        (
            FILE_READ_ATTRIBUTES | FILE_TRAVERSE | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            FILE_OPEN_NO_RECALL,
        )
    };
    // SAFETY: synchronous open only. The parent, counted UTF-16 name, attributes
    // and both writable result buffers outlive the call.
    unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut status,
            None,
            FILE_ATTRIBUTE_NORMAL,
            share,
            FILE_OPEN,
            kind | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            None,
            0,
        )
    }
    .ok()
    .map_err(text)?;
    // SAFETY: on success the returned handle is ours and transferred exactly once.
    let file = unsafe { File::from_raw_handle(handle.0) };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns handle, info is writable and sized for this function.
    unsafe { GetFileInformationByHandle(handle, &mut info) }.map_err(text)?;
    let reject = FILE_ATTRIBUTE_REPARSE_POINT
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    if info.dwFileAttributes & reject.0 != 0
        || directory != (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0)
        || (!directory && info.nNumberOfLinks != 1)
    {
        return Err("redirected, offline or shared file".into());
    }
    if !directory {
        crate::library::regular_size(&file)?;
    }
    Ok(file)
}

pub(super) fn source(folder: &Path) -> Result<File, String> {
    member(folder, SOURCE)
}

pub(super) fn member(folder: &Path, name: &str) -> Result<File, String> {
    shared(folder, name, FILE_SHARE_READ)
}

/// The same file, while it grows or is written again under its name.
pub(super) fn growing(folder: &Path, name: &str) -> Result<File, String> {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    shared(folder, name, share)
}

fn shared(folder: &Path, name: &str, share: FILE_SHARE_MODE) -> Result<File, String> {
    if !plain(name) {
        return Err("invalid filename".into());
    }
    open(Some(&directory(folder)?), name, Some(share))
}

pub(crate) fn digest(mut file: &File) -> Result<[u8; 32], String> {
    file.rewind().map_err(text)?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(text)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
    }
}

pub struct WorkingCopy {
    pub project: Project,
    pub source: PathBuf,
    /// The document as its folder has it, which is how the shelf knows a project: `project` can have lost drawings.
    pub read: Project,
    /// Some drawings of this film were lost: it opened without them.
    pub lost: bool,
    // Keep writes and renames denied for all path-based reader calls.
    _lock: File,
}

impl WorkingCopy {
    pub fn resume(folder: &Path, mut project: Project) -> Result<Self, String> {
        let lock = project.check_source(folder)?;
        gestures::checked(folder, &project)?;
        let read = project.clone();
        recovery::mend(folder, &mut project)?;
        Ok(Self {
            read,
            project,
            lost: occupied(&folder.join(recovery::LOST))?,
            source: folder.join(SOURCE),
            _lock: lock,
        })
    }

    // The local draft already contains the admitted source. A moved project
    // may restore its reference, never replace the local edits or media.
    // Its lost drawings change nothing to that: the document stays as it is.
    pub fn verify_location(&self, folder: &Path) -> Result<Project, String> {
        let _dir = directory(folder)?;
        let project = Project::read(&member(folder, Slot::Saved.name())?)?;
        if !self.project.same_source(&project) {
            return Err("review protections before reconnecting".into());
        }
        let media = source(folder)?;
        mp4::check(&media, &project)?;
        if digest(&media)? != self.project.sha256 {
            return Err("video content has changed".into());
        }
        gestures::checked(folder, &project)?;
        Ok(project)
    }

    pub fn receive(folder: &Path, work: &Path) -> Result<Self, String> {
        let root = directory(folder)?;
        let descriptor = open(Some(&root), Slot::Saved.name(), Some(FILE_SHARE_READ))?;
        let mut project = Project::read(&descriptor)?;
        project.timeline()?;
        let original = open(Some(&root), SOURCE, Some(FILE_SHARE_READ))?;
        mp4::check(&original, &project)?;
        if digest(&original)? != project.sha256 {
            return Err("video content has changed".into());
        }
        let track = gestures::checked(folder, &project)?;
        let read = project.clone();
        let lost = drawings::salvage(folder, &mut project, true)?;
        let drawn = drawings::checked(folder, &project)?;
        storage::check_space(
            work.parent().ok_or("no workspace")?,
            gestures::total_bytes(&original, &[&track, &drawn])?,
        )?;
        fs::create_dir(work).map_err(text)?;
        let source = work.join(SOURCE);
        storage::copy_media(&original, &source, |_| {})?;
        let lock = project.check_source(work)?;
        gestures::copy(&track, work, &project)?;
        drawings::copy(folder, work, project.records())?;
        if lost {
            recovery::write_note(work, recovery::LOST, "")?;
        }
        replace(
            &work.join(Slot::Saved.name()),
            &project,
            &serde_json::to_vec(&project).map_err(text)?,
        )?;
        Ok(Self {
            project,
            source,
            read,
            lost,
            _lock: lock,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};

    #[test]
    fn move_reconnect_and_replace_while_reading() {
        let dir = scratch("move");
        let received = dir.join("received");
        let work = dir.join("work");
        fs::create_dir(&received).unwrap();
        let saved = fixture(&received);
        Slot::Saved.save(&received, &saved).unwrap();
        let moved = dir.join("moved");
        fs::rename(received, &moved).unwrap();
        let source_path = moved.join(SOURCE);
        let mut locked = source(&moved).unwrap();
        let mut bytes = [0; 8];
        locked.read_exact(&mut bytes).unwrap();
        assert!(fs::rename(&source_path, dir.join("swapped")).is_err());
        assert!(File::options().write(true).open(&source_path).is_err());
        assert_eq!(digest(&locked).unwrap(), saved.sha256);
        drop(locked);
        let unrelated = moved.join("abandoned.part");
        fs::write(&unrelated, b"keep").unwrap();
        let mut copy = WorkingCopy::receive(&moved, &work).unwrap();
        assert_eq!(copy.project, saved);
        assert!(WorkingCopy::receive(&moved, &work).is_err());
        assert!(!work.join("abandoned.part").exists());
        assert!(fs::rename(&copy.source, dir.join("swapped")).is_err());
        let mut edited = copy.project.clone();
        edited.revision += 1;
        edited.silence.push(100..200);
        Slot::Saved.save(&work, &edited).unwrap();
        assert_eq!(Slot::Saved.open(&moved).unwrap(), saved);
        copy.project = edited.clone();
        assert_eq!(copy.verify_location(&moved).unwrap(), saved);
        assert_eq!(copy.project, edited);
        let mut changed = fs::read(&source_path).unwrap();
        // Keep dimensions, duration, streams and length. Alter one payload byte.
        let offset = changed.windows(4).position(|k| k == b"mdat").unwrap() + 16;
        changed[offset] ^= 1;
        fs::write(&source_path, changed).unwrap();
        let second = dir.join("second");
        assert!(WorkingCopy::receive(&moved, &second).is_err());
        assert!(copy.verify_location(&moved).is_err());
        let mut replaced = saved.clone();
        replaced.sha256 = digest(&File::open(&source_path).unwrap()).unwrap();
        fs::write(
            moved.join("project.json"),
            serde_json::to_vec(&replaced).unwrap(),
        )
        .unwrap();
        assert!(copy.verify_location(&moved).is_err());
        assert_eq!(copy.project, edited);
        drop(copy);
        assert!(!second.exists());
        assert_eq!(Slot::Saved.open(&work).unwrap(), edited);
        assert_eq!(fs::read(unrelated).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unsafe_names_and_files_are_refused_before_copying() {
        for name in [
            r"\\host\share",
            r"\\?\UNC\host\share",
            "https://example.invalid",
            r"\\.\pipe\demo",
        ] {
            assert!(directory(Path::new(name)).is_err());
        }
        let dir = scratch("links");
        let received = dir.join("received");
        fs::create_dir(&received).unwrap();
        let mut saved = fixture(&received);
        let descriptor = received.join("project.json");
        let work = dir.join("work");
        let refuse = || {
            assert!(WorkingCopy::receive(&received, &work).is_err());
            assert!(!work.exists());
        };
        for name in [
            "..",
            ".",
            "file:stream",
            "NUL.mp4",
            "aux ",
            "com¹",
            "LPT2",
            "CONOUT$",
            "x.",
        ] {
            assert!(!plain(name));
            assert!(directory(&dir.join(name)).is_err());
            saved.source = name.into();
            fs::write(&descriptor, serde_json::to_vec(&saved).unwrap()).unwrap();
            refuse();
        }
        saved.source = SOURCE.into();
        let json = serde_json::to_vec(&saved).unwrap();
        fs::write(&descriptor, &json[..json.len() - 1]).unwrap();
        refuse();
        let mut oversized = json.clone();
        oversized.resize(MAX_BYTES as usize + 1, b' ');
        assert_eq!(
            serde_json::from_slice::<Project>(&oversized).unwrap(),
            saved
        );
        fs::write(&descriptor, oversized).unwrap();
        refuse();
        fs::write(&descriptor, &json).unwrap();
        for path in [descriptor.clone(), received.join(SOURCE)] {
            let other = dir.join("other");
            fs::hard_link(&path, &other).unwrap();
            refuse();
            fs::remove_file(other).unwrap();
        }
        fs::write(
            received.join(SOURCE),
            b"#EXTM3U\nhttps://example.invalid/movie",
        )
        .unwrap();
        refuse();
        fs::remove_dir_all(dir).unwrap();
    }
}
