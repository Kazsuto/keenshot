//! The private shelf never walks the captures tree or probes a recent
//! location just to list it. Recent references are not deletion authority.
use super::*;
use admission::{directory, member};
use recovery::Recovery;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use storage::{occupied, Storage};

const INDEX: &str = "video-recent.json";
const UNREADABLE: &str = "video-recent.unreadable.json";
const MAX_RECENT: usize = 32;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recent {
    id: String,
    folder: PathBuf,
    fingerprint: [u8; 32],
}

fn fingerprint(project: &Project) -> Result<[u8; 32], String> {
    Ok(Sha256::digest(serde_json::to_vec(project).map_err(text)?).into())
}

#[derive(Serialize)]
pub struct Entry {
    pub id: String,
    pub folder: PathBuf,
    pub bytes: Option<u64>,
    pub interrupted: bool,
}

pub struct Draft {
    pub id: u128,
    pub copy: WorkingCopy,
    pub recovered: bool,
    /// Its last edits could not be read: an older version opened.
    pub older: bool,
}

/// The project with these contents, by its id when it is given, or where it was last seen. Moved without telling the
/// shelf, it is the only one like it. A folder alone proves nothing: another project may have taken its name.
fn identify(rows: &[Recent], folder: &Path, hash: [u8; 32], id: Option<&str>) -> Option<String> {
    let same: Vec<_> = rows.iter().filter(|r| r.fingerprint == hash).collect();
    let row = same
        .iter()
        .find(|r| Some(r.id.as_str()) == id)
        .or_else(|| same.iter().find(|r| r.folder == folder))
        .or_else(|| same.first().filter(|_| same.len() == 1))?;
    Some(row.id.clone())
}

impl Storage<'_> {
    fn recents(&self) -> Result<Vec<Recent>, String> {
        let _dir = directory(self.data)?;
        if !occupied(&self.data.join(INDEX))? {
            return Ok(vec![]);
        }
        let bytes = Project::bytes(&member(self.data, INDEX)?)?;
        match serde_json::from_slice::<Vec<Recent>>(&bytes) {
            Ok(rows) if rows.len() <= MAX_RECENT => Ok(rows),
            // Only shortcuts: a new list starts, and this one stays beside it.
            _ => {
                eprintln!("recent projects: unreadable list set aside");
                fs::rename(self.data.join(INDEX), self.data.join(UNREADABLE)).map_err(text)?;
                Ok(vec![])
            }
        }
    }

    /// Whether `id`, the instant its draft began or 0, is older than the last writing of a list set aside.
    fn unreadable(&self, id: u128) -> Result<bool, String> {
        if !occupied(&self.data.join(UNREADABLE))? {
            return Ok(false);
        }
        let file = member(self.data, UNREADABLE)?;
        let written = file.metadata().and_then(|m| m.modified()).map_err(text)?;
        let written = written.duration_since(std::time::UNIX_EPOCH);
        Ok(id <= written.map_err(text)?.as_nanos())
    }

    fn update(&self, rows: &[Recent]) -> Result<(), String> {
        let _dir = directory(self.data)?;
        let bytes = serde_json::to_vec(rows).map_err(text)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("recent list too large".into());
        }
        let part = self.data.join(format!(
            ".video-{:?}.part",
            windows::core::GUID::new().map_err(text)?
        ));
        let mut file = File::create_new(&part).map_err(text)?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        result
            .and_then(|_| fs::rename(&part, self.data.join(INDEX)))
            .inspect_err(|_| {
                let _ = fs::remove_file(&part);
            })
            .map_err(text)
    }

    /// The id under which the shelf knows the project in `folder`.
    pub fn known(
        &self,
        folder: &Path,
        project: &Project,
        id: Option<&str>,
    ) -> Result<Option<String>, String> {
        let hash = fingerprint(project)?;
        Ok(identify(&self.recents()?, folder, hash, id))
    }

    /// The ids of the saved project a draft was reopened from; none for another draft, or one from before this note.
    pub fn origins(&self, id: u128) -> Result<Vec<String>, String> {
        let note = recovery::read_note(&self.draft(id), recovery::ORIGIN)?;
        Ok(note.lines().map(String::from).collect())
    }

    pub fn add_origin(&self, id: u128, origin: &str) -> Result<(), String> {
        let mut ids = self.origins(id)?;
        ids.retain(|id| id != origin);
        ids.push(origin.to_owned());
        recovery::write_note(&self.draft(id), recovery::ORIGIN, &ids.join("\n"))
    }

    /// Whether `id` is still a draft, readable or not.
    pub fn drafted(&self, id: u128) -> Result<bool, String> {
        let folder = self.draft(id);
        Ok(occupied(&folder)? && !recovery::discarded(&folder)?)
    }

    /// Whether `id` is a saved project of the recent list.
    pub fn listed(&self, id: u128) -> Result<bool, String> {
        Ok(self.recents()?.iter().any(|r| r.id == id.to_string()))
    }

    /// Puts the project first in the recent list.
    pub fn remember(
        &self,
        folder: &Path,
        project: &Project,
        moved: Option<&str>,
        published: Option<u128>,
    ) -> Result<(), String> {
        let mut rows = self.recents()?;
        let hash = fingerprint(project)?;
        // Keep a history link valid when a draft becomes a saved project.
        let id = published.map(|id| id.to_string());
        let id = match id.or_else(|| identify(&rows, folder, hash, moved)) {
            Some(id) => id,
            None => format!("{:?}", windows::core::GUID::new().map_err(text)?),
        };
        rows.retain(|r| r.folder != folder && r.id != id);
        rows.insert(
            0,
            Recent {
                id,
                folder: folder.to_owned(),
                fingerprint: hash,
            },
        );
        rows.truncate(MAX_RECENT);
        self.update(&rows)
    }

    pub fn forget(&self, id: &str) -> Result<(), String> {
        let mut rows = self.recents()?;
        let at = rows
            .iter()
            .position(|r| r.id == id)
            .ok_or("unknown project")?;
        rows.remove(at);
        self.update(&rows)
    }

    // Keep the checked descriptor locked until admission has finished.
    pub fn recent(&self, id: &str, moved: Option<&Path>) -> Result<(PathBuf, File), String> {
        let row = self
            .recents()?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or("unknown project")?;
        let folder = moved.unwrap_or(&row.folder);
        let lock = member(folder, Slot::Saved.name())?;
        if fingerprint(&Project::read(&lock)?)? != row.fingerprint {
            return Err("project changed".into());
        }
        Ok((folder.to_owned(), lock))
    }

    pub fn entries(&self) -> Result<Vec<Entry>, String> {
        let mut rows = Vec::new();
        let _profile = directory(self.data)?;
        let root = self.data.join("video-drafts");
        if occupied(&root)? {
            let _lock = self.checked_drafts()?;
            for item in fs::read_dir(root).map_err(text)? {
                let name = item.map_err(text)?.file_name();
                let Some(id) = name.to_str().and_then(|s| s.parse::<u128>().ok()) else {
                    continue;
                };
                if name != std::ffi::OsStr::new(&id.to_string()) {
                    continue;
                }
                if let Ok(row) = self.entry(id) {
                    rows.push(row);
                }
            }
            rows.sort_by_cached_key(|row| {
                std::cmp::Reverse(row.id.parse::<u128>().unwrap_or_default())
            });
        }
        rows.extend(self.recents()?.into_iter().map(|r| Entry {
            id: r.id,
            folder: r.folder,
            bytes: None,
            interrupted: false,
        }));
        Ok(rows)
    }

    /// What a history entry reopens: the project of this id, and nothing else. A missing one is no reason to open
    /// something older, and a draft that is there but does not read is an error.
    pub fn latest(&self, id: &str) -> Result<Option<Entry>, String> {
        if let Some(row) = self.entries()?.into_iter().find(|row| row.id == id) {
            return Ok(Some(row));
        }
        match id.parse() {
            Ok(draft) if self.drafted(draft)? => self.entry(draft).map(Some),
            // It may be a project of the list set aside: the recording alone would come back without its masks.
            _ if self.unreadable(id.parse().unwrap_or(0))? => Err("unknown project".into()),
            _ => Ok(None),
        }
    }

    fn entry(&self, id: u128) -> Result<Entry, String> {
        let folder = self.draft(id);
        let _lock = directory(&folder)?;
        recovery::retained(&folder)?;
        let mut bytes = 0u64;
        let mut interrupted = true;
        for name in [
            SOURCE,
            Slot::Saved.name(),
            Slot::Recovery.name(),
            recovery::MANUAL,
            gestures::NAME,
            drawings::NAME,
        ] {
            if occupied(&folder.join(name))? {
                bytes =
                    bytes.saturating_add(member(&folder, name)?.metadata().map_err(text)?.len());
                interrupted &= name != Slot::Saved.name() && name != Slot::Recovery.name();
            }
        }
        if interrupted && !occupied(&folder.join(recovery::MANUAL))? {
            return Err("incomplete import".into());
        }
        Ok(Entry {
            id: id.to_string(),
            folder,
            bytes: Some(bytes),
            interrupted,
        })
    }

    // Saving from the editor commits the displayed recovery revision first.
    // The lower-level move operation preserves both slots as they stand.
    pub fn save_current(
        &self,
        id: u128,
        expected: &Project,
        parent: &Path,
        name: &str,
    ) -> Result<(), String> {
        let current = self.resume(id)?;
        if current.id != id || current.copy.project != *expected {
            return Err("stale draft".into());
        }
        let folder = self.draft(id);
        if occupied(&folder.join(Slot::Saved.name()))? {
            let file = member(&folder, Slot::Saved.name())?;
            let bytes = Project::bytes(&file)?;
            drop(file);
            match serde_json::from_slice::<Project>(&bytes) {
                Ok(previous) if previous != *expected => Slot::Saved.save(&folder, expected)?,
                Ok(_) => (),
                Err(e) if e.is_eof() => (),
                Err(e) => return Err(text(e)),
            }
        }
        drop(current);
        self.save_as(id, parent, name, |_| {})
    }

    /// The records of the last version the user saved in this draft: its drawings and its sounds.
    pub fn saved_records(&self, id: u128) -> Result<Vec<String>, String> {
        let folder = self.draft(id);
        if !occupied(&folder.join(Slot::Saved.name()))? {
            return Ok(Vec::new());
        }
        let saved = Project::read(&member(&folder, Slot::Saved.name())?)?;
        Ok(saved.records().map(Into::into).collect())
    }

    /// The draft to open for `id`: an interrupted take gives the copy already recovered from it, while
    /// that copy is still a draft.
    pub fn recovered(&self, id: u128) -> u128 {
        let copy = || {
            let copy = recovery::read_note(&self.draft(id), recovery::RECOVERED).ok()?;
            let copy = copy.parse().ok()?;
            self.entry(copy)
                .is_ok_and(|e| !e.interrupted)
                .then_some(copy)
        };
        copy().unwrap_or(id)
    }

    /// Whether `id` is a copy recovered from an interrupted take that is still there.
    pub fn has_take(&self, id: u128) -> bool {
        self.entries().is_ok_and(|rows| {
            rows.iter().any(|row| {
                row.interrupted
                    && row
                        .id
                        .parse()
                        .is_ok_and(|take: u128| take != id && self.recovered(take) == id)
            })
        })
    }

    /// Deletes an interrupted take. The copies recovered from it are drafts of their own.
    pub fn delete_take(&self, id: u128) -> Result<(), String> {
        if !self.entry(id)?.interrupted {
            return Err("not an interrupted take".into());
        }
        self.abandon(id)
    }

    pub fn resume(&self, id: u128) -> Result<Draft, String> {
        let id = self.recovered(id);
        let (id, project) = match self.recovery_state(id)? {
            Recovery::Current(project) => (id, project),
            Recovery::TailLost { copy, .. } => (copy, Slot::Recovery.open(&self.draft(copy))?),
        };
        Ok(Draft {
            id,
            copy: WorkingCopy::resume(&self.draft(id), project)?,
            recovered: self.has_take(id),
            older: occupied(&self.draft(id).join(recovery::OLDER))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn shelf_survives_restart_and_forgetting_never_deletes_the_moved_project() {
        let root = scratch("shelf");
        let store = Storage {
            data: &root.join("data"),
            temp: &root.join("temp"),
        };
        fs::create_dir(store.data).unwrap();
        fs::create_dir(store.temp).unwrap();
        let (id, folder) = store.begin(0).unwrap();
        let project = fixture(&folder);
        Slot::Recovery.save(&folder, &project).unwrap();
        let row = store.entries().unwrap().remove(0);
        assert!(row.bytes.unwrap() > fs::metadata(folder.join(SOURCE)).unwrap().len());
        assert_eq!(store.resume(id).unwrap().copy.project, project);
        Slot::Saved.save(&folder, &project).unwrap();
        let mut next = project.clone();
        next.revision += 1;
        next.silence.push(100..200);
        // One drawing shows, another was taken away: it stays in the draft, for an undo, and nowhere else.
        let [kept, gone] = ["rect", "image"]
            .map(|kind| drawings::tests::lay(&folder, kind, [0, 0, 9, 9], [255, 0, 0, 255]));
        next.drawings.push(drawings::Drawing {
            span: 0..100,
            picture: kept.clone(),
            ..Default::default()
        });
        // The same for the sounds.
        let [heard, silent] = [3, 4].map(|n| sounds::tests::lay(&folder, 7, &[n; 960]));
        next.sounds.push(heard.clone());
        Slot::Recovery.save(&folder, &next).unwrap();
        assert!(store.save_current(id, &project, &root, "stale").is_err());
        assert!(!root.join("stale").exists());
        let project = next;
        // A save that fails, early or at its very last step, takes nothing from the undo.
        let stranger = folder.join("other.txt");
        fs::write(&stranger, b"mine").unwrap();
        assert!(store.save_as(id, &root, "saved", |_| {}).is_err());
        assert!(drawings::read(&folder, &gone).is_ok());
        fs::remove_file(stranger).unwrap();
        let hold = |path: PathBuf| File::options().read(true).share_mode(1).open(path);
        recovery::write_note(&folder, recovery::LOST, "").unwrap();
        for busy in [SOURCE, drawings::NAME] {
            let busy = hold(folder.join(busy)).unwrap();
            assert!(store.save_current(id, &project, &root, "saved").is_err());
            drop(busy);
            assert!(drawings::read(&folder, &gone).is_ok());
            assert!(
                store.resume(id).unwrap().copy.lost,
                "the loss is still told"
            );
            let drafts = fs::read_dir(folder.parent().unwrap()).unwrap();
            assert_eq!(drafts.count(), 1);
        }
        let left = fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().file_name());
        assert_eq!(left.count(), 5);
        // Stopped at any point of a save: the draft has all its drawings again, once opened or at the next launch.
        for launch in [false, true] {
            store.add_origin(id, "7").unwrap();
            let trim = drawings::Trim::prepare(&folder, &[&project]).unwrap();
            trim.apply(&folder).unwrap();
            assert_eq!(store.origins(id).unwrap(), [""; 0]);
            assert!(drawings::read(&folder, &gone).is_err());
            fs::write(folder.join("drawings.1.part"), b"cut").unwrap();
            if launch {
                let orphan = recovery::aside(&store.draft(5), drawings::NAME);
                fs::write(&orphan, b"published").unwrap();
                assert!(store.sweep() && !orphan.exists());
            } else {
                store.resume(id).unwrap();
            }
            assert!(store.resume(id).unwrap().copy.lost, "stopped, still told");
            assert_eq!(store.origins(id).unwrap(), ["7"]);
            assert!(drawings::read(&folder, &gone).is_ok());
            assert_eq!(fs::read_dir(folder.parent().unwrap()).unwrap().count(), 1);
        }
        // The five from before, and the origin this loop has noted.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 6);
        // Another program takes the drawings as soon as they are published: they are already what they must be.
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                let path = root.join("saved").join(drawings::NAME);
                while !done.load(std::sync::atomic::Ordering::SeqCst) {
                    if let Ok(file) = hold(path.clone()) {
                        while !done.load(std::sync::atomic::Ordering::SeqCst) {
                            std::thread::yield_now();
                        }
                        drop(file);
                    }
                }
            });
            let saved = store.save_current(id, &project, &root, "saved");
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            other.join().unwrap();
            saved.unwrap();
        });
        assert_eq!(fs::read_dir(root.join("saved")).unwrap().count(), 4);
        assert_eq!(fs::read_dir(folder.parent().unwrap()).unwrap().count(), 0);
        assert!(drawings::read(&root.join("saved"), &kept).is_ok());
        assert!(drawings::read(&root.join("saved"), &gone).is_err());
        store
            .remember(&root.join("saved"), &project, None, None)
            .unwrap();
        let store = Storage {
            data: store.data,
            temp: store.temp,
        };
        let row = store.entries().unwrap().remove(0);
        assert_eq!(row.bytes, None);
        let moved = root.join("moved");
        fs::rename(&row.folder, &moved).unwrap();
        assert!(store.recent(&row.id, None).is_err());
        assert!(store.recent(&row.id, Some(&moved)).is_ok());
        store
            .remember(&moved, &project, Some(&row.id), None)
            .unwrap();
        store.remember(&moved, &project, None, None).unwrap();
        assert_eq!(store.recent(&row.id, None).unwrap().0, moved);
        store.forget(&row.id).unwrap();
        assert!(store.entries().unwrap().is_empty());
        let (copy, received) = store.receive(&moved).unwrap();
        assert_eq!(received.project, project);
        assert!(drawings::read(&store.draft(copy), &kept).is_ok());
        assert!(drawings::holds(&moved, &heard).unwrap());
        assert!(!drawings::holds(&moved, &silent).unwrap());
        drop(received);
        assert_eq!(Slot::Saved.open(&moved).unwrap(), project);

        // A damaged list hides no draft, and gives way to a new one. What it held is never taken for a missing project.
        assert!(store.latest("77").unwrap().is_none());
        fs::write(store.data.join(INDEX), b"{").unwrap();
        let ids = |rows: Vec<Entry>| rows.into_iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(store.entries().unwrap()), [copy.to_string()]);
        assert_eq!(fs::read(store.data.join(UNREADABLE)).unwrap(), b"{");
        // A project saved elsewhere has a name with no date in it.
        for id in ["77", "0F8FAD5B-D9CB-469F-A165-70867728950E"] {
            assert!(store.latest(id).is_err(), "{id}");
        }
        let after = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        assert!(store.latest(&after.to_string()).unwrap().is_none());
        store.remember(&moved, &project, None, None).unwrap();
        assert_eq!(store.entries().unwrap().len(), 2);

        // As a last resort, a drawing or a sound that is gone or damaged never costs the film: it opens without it, and says so.
        for (name, damage) in [("draft", store.draft(copy)), ("moved", moved.clone())] {
            let mut bytes = fs::read(damage.join(drawings::NAME)).unwrap();
            // In the drawing, the first record, and in the sound, the last one.
            let last = bytes.len() - 1;
            for at in [50, last] {
                bytes[at] ^= 1;
            }
            fs::write(damage.join(drawings::NAME), bytes).unwrap();
            let opened = match name {
                "draft" => store.resume(copy).unwrap().copy,
                _ => store.receive(&damage).unwrap().1,
            };
            assert_eq!(opened.project.records().count(), 0, "{name}");
            assert!(opened.lost, "{name}");
        }
        // Said again until the film is saved, and the drawing is in neither document any more.
        let opened = store.resume(copy).unwrap().copy;
        assert!(opened.lost);
        let project = opened.project.clone();
        drop(opened);
        store.save_current(copy, &project, &root, "mended").unwrap();
        for slot in [Slot::Saved, Slot::Recovery] {
            assert_eq!(slot.open(&root.join("mended")).unwrap(), project);
        }
        assert!(!store.receive(&root.join("mended")).unwrap().1.lost);
        fs::remove_dir_all(root).unwrap();
    }
}
