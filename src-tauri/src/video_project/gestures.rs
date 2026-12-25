//! Optional private pointer journal. The descriptor stores only its digest.
//! No coordinates in either slot, undo history, media or preview caches.
use super::*;
use admission::{directory, member};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader};
use storage::{occupied, Storage};

pub(crate) const NAME: &str = "gestures.jsonl";
pub(super) const PENDING: &str = "erase-gestures";
pub(super) const MAX_ROW: u64 = 128;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Shape {
    Arrow,
    Hand,
    Text,
    Cross,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Motion {
    Move,
    Down(Button),
    Up(Button),
    Click(Button),
}

// None ends a visible run. Never include a position with an exit.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Event(pub i64, pub Option<(u32, u32, Shape, Motion)>);

impl Event {
    pub fn append(self, file: &mut File) -> Result<(), String> {
        let mut row = serde_json::to_vec(&self).map_err(text)?;
        row.push(b'\n');
        file.write_all(&row).map_err(text)
    }
}

// Decode one bounded row at a time even for a received project. Reject extra
// fields, trailing bytes, unknown shapes and incomplete writes.
pub(super) fn checked(folder: &Path, project: &Project) -> Result<Option<File>, String> {
    let Some(expected) = project.gestures else {
        return Ok(None);
    };
    if occupied(&folder.join(PENDING))? {
        return Err("gesture removal pending".into());
    }
    let file = member(folder, NAME)?;
    let mut input = BufReader::new(&file);
    let mut row = Vec::new();
    let mut hash = Sha256::new();
    let mut last = -1;
    let mut inside = false;
    loop {
        row.clear();
        if input
            .by_ref()
            .take(MAX_ROW)
            .read_until(b'\n', &mut row)
            .map_err(text)?
            == 0
        {
            break;
        }
        let bytes = row.strip_suffix(b"\n").ok_or("unfinished gesture")?;
        let event: Event = serde_json::from_slice(bytes).map_err(text)?;
        let valid = match event.1 {
            Some((x, y, _, _)) => {
                x < project.size.0 && y < project.size.1 && event.0 < project.duration
            }
            None => inside && event.0 <= project.duration,
        };
        if !valid || event.0 < last.max(0) || serde_json::to_vec(&event).map_err(text)? != bytes {
            return Err("invalid gesture".into());
        }
        hash.update(&row);
        last = event.0;
        inside = event.1.is_some();
    }
    if last < 0 || <[u8; 32]>::from(hash.finalize()) != expected {
        return Err("gesture track changed".into());
    }
    Ok(Some(file))
}

pub(super) fn total_bytes(media: &File, others: &[&Option<File>]) -> Result<u64, String> {
    let mut extra = 0;
    for file in others.iter().copied().flatten() {
        extra += file.metadata().map_err(text)?.len();
    }
    media
        .metadata()
        .map_err(text)?
        .len()
        .checked_add(extra)
        .ok_or_else(|| "project too large".into())
}

pub(super) fn copy(track: &Option<File>, folder: &Path, project: &Project) -> Result<(), String> {
    if let Some(track) = track {
        let hash = storage::copy_media(track, &folder.join(NAME), |_| {})?;
        if Some(hash) != project.gestures {
            return Err("gesture copy changed".into());
        }
    }
    Ok(())
}

impl Storage<'_> {
    // Only private, locally allocated ids can authorize cleanup. A received
    // folder is never a source of deletion requests.
    pub fn erase_gestures(&self, id: u128) -> Result<(), String> {
        let folder = self.draft(id);
        let _dir = directory(&folder)?;
        let marker = folder.join(PENDING);
        if !occupied(&marker)? {
            File::create_new(&marker)
                .and_then(|f| f.sync_all())
                .map_err(text)?;
        }
        self.retry_gesture_removal(id)
    }

    pub fn retry_gesture_removal(&self, id: u128) -> Result<(), String> {
        let folder = self.draft(id);
        let _dir = directory(&folder)?;
        let marker = folder.join(PENDING);
        if !occupied(&marker)? {
            return Ok(());
        }
        let pending = member(&folder, PENDING)?;
        for slot in [Slot::Saved, Slot::Recovery] {
            let path = folder.join(slot.name());
            if occupied(&path)? {
                let mut project = Project::read(&member(&folder, slot.name())?)?;
                if project.gestures.take().is_some() {
                    // Without its path there is nothing to draw it from.
                    project.pointer = None;
                    project.settled.clear();
                    project.waits.clear();
                    project.pauses.clear();
                    project.guide = None;
                    // Each one stays where it started.
                    project.zooms.iter_mut().for_each(|zoom| zoom.follow = None);
                    project.revision =
                        project.revision.checked_add(1).ok_or("revision overflow")?;
                    replace(
                        &path,
                        &project,
                        &serde_json::to_vec(&project).map_err(text)?,
                    )?;
                }
            }
        }
        let track = folder.join(NAME);
        if occupied(&track)? {
            drop(member(&folder, NAME)?);
            fs::remove_file(track).map_err(text)?;
        }
        drop(pending);
        fs::remove_file(marker).map_err(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};
    use std::{os::windows::fs::OpenOptionsExt, path::PathBuf};

    #[test]
    fn gesture_input_is_bounded_and_typed() {
        let folder = scratch("track");
        let mut project = fixture(&folder);
        let path = folder.join(NAME);
        for row in [
            "[0,[0,0,\"Text\",\"Key\"]]\n",
            "[0,[1,1,\"Hand\",\"Move\",\"title\"]]\n",
            "[1,[320,0,\"Hand\",\"Move\"]]\n",
            "[1,[0,180,\"Hand\",\"Move\"]]\n",
            "[-1,[0,0,\"Arrow\",\"Move\"]]\n",
            "[72020000000,[0,0,\"Hand\",\"Move\"]]\n",
            "[1,[0,0,\"Arrow\",\"Move\"]]\n[0,null]\n",
            "[1,null]\n",
            "[0,[0,0,\"Hand\",\"Move\"]]",
            &" ".repeat(MAX_ROW as usize + 1),
        ] {
            fs::write(&path, row).unwrap();
            project.gestures = Some(Sha256::digest(row.as_bytes()).into());
            assert!(checked(&folder, &project).is_err());
        }
        fs::write(&path, b"[0,[0,0,\"Text\",\"Move\"]]\n").unwrap();
        assert!(checked(&folder, &project).is_err());
        fs::remove_file(&path).unwrap();
        assert!(checked(&folder, &project).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    fn verify_cleanup(store: &Storage, id: u128) {
        let folder = store.draft(id);
        assert!(folder.join(PENDING).is_file());
        assert!(folder.join(NAME).is_file());
        assert!(
            matches!(store.recover(id).unwrap(), super::super::recovery::Recovery::Current(project) if project.gestures.is_none())
        );
        store.retry_gesture_removal(id).unwrap();
        store.retry_gesture_removal(id).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        assert!(!folder.join(PENDING).exists());
        assert!(!folder.join(NAME).exists());
        for slot in [Slot::Saved, Slot::Recovery] {
            let project = slot.open(&folder).unwrap();
            assert!(project.gestures.is_none() && project.settled.is_empty());
            assert!(project.waits.is_empty());
            assert_eq!(project.zooms.len(), 1);
            assert_eq!(project.zooms[0].follow, None);
            assert_eq!(project.revision, 2);
        }
        println!(
            "Cleanup completed on restart, saved and recovery slots contain no gesture reference"
        );
    }

    #[test]
    fn gesture_erase_retries_after_locked_descriptor_and_track() {
        let proof = std::env::var_os("KEENSHOT_TEST_ERASE");
        let root = match &proof {
            Some(path) => {
                fs::create_dir(path).unwrap();
                PathBuf::from(path)
            }
            None => scratch("retry"),
        };
        let store = Storage {
            data: &root.join("profile"),
            temp: &root.join("temp"),
        };
        fs::create_dir(store.data).unwrap();
        fs::create_dir(store.temp).unwrap();
        let (id, folder) = store.begin(0).unwrap();
        let mut project = fixture(&folder);
        let row = b"[0,[1,1,\"Hand\",\"Move\"]]\n";
        fs::write(folder.join(NAME), row).unwrap();
        project.gestures = Some(Sha256::digest(row).into());
        project.settled = vec![0];
        project.guide = Some(guide::Guide {
            title: "Clicks".into(),
            steps: vec![],
        });
        project.waits = std::iter::once(0..1).collect();
        project.zooms.push(Zoom {
            span: 0..media::SECOND,
            center: [160., 90.],
            factor: 2.,
            enter: 0,
            exit: 0,
            smooth: false,
            follow: Some(crate::timeline::Follow {
                sensitivity: 50,
                softness: 50,
            }),
            whole: false,
        });
        Slot::Saved.save(&folder, &project).unwrap();
        Slot::Recovery.save(&folder, &project).unwrap();
        let document = member(&folder, Slot::Saved.name()).unwrap();
        assert!(store.erase_gestures(id).is_err());
        assert!(folder.join(PENDING).is_file());
        drop(document);
        assert!(Slot::Saved.open(&folder).is_err());
        assert!(Slot::Recovery.open(&folder).is_err());
        let track = File::options()
            .read(true)
            .share_mode(0)
            .open(folder.join(NAME))
            .unwrap();
        assert!(store.retry_gesture_removal(id).is_err());
        assert!(store.recover(id).is_err());
        drop(track);
        for slot in [Slot::Saved, Slot::Recovery] {
            let erased = slot.open(&folder).unwrap();
            assert!(erased.gestures.is_none() && erased.guide.is_none());
        }
        assert!(store.save_as(id, &root, "blocked", |_| {}).is_err());
        assert!(!root.join("blocked").exists());
        println!("Erase recorded before cleanup, locked track pending in {id}");
        if proof.is_none() {
            verify_cleanup(&store, id);
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    #[ignore = "second process for the isolated erasure trial"]
    fn gesture_restart() {
        let root = PathBuf::from(std::env::var_os("KEENSHOT_TEST_ERASE").unwrap());
        let store = Storage {
            data: &root.join("profile"),
            temp: &root.join("temp"),
        };
        let id = std::env::var("KEENSHOT_TEST_ERASE_ID")
            .unwrap()
            .parse()
            .unwrap();
        verify_cleanup(&store, id);
    }
}
