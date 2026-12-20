//! Recovery of local numeric drafts only. Never interpret a received folder
//! as a request to salvage, delete or publish anything.
use super::*;
use admission::{directory, member};
use storage::{occupied, Storage};

pub(super) const MANUAL: &str = "manual-take.json";
const DISCARD: &str = "discard";
const LIMIT: u64 = 512;

#[derive(Debug, PartialEq)]
pub(crate) enum Recovery {
    Current(Project),
    // A separate draft. The interrupted original may contain a longer tail
    // and an incomplete gesture journal, neither of which is safe to replay.
    TailLost { copy: u128, bytes: u64, frames: u64 },
}

// One-shot fault injection for the private prototype's write boundaries.
// Each test thread has its own counter, independent of concurrent writers.
#[cfg(test)]
thread_local! {
    static WRITES: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn full_after(writes: u32) {
    WRITES.set(Some(writes));
}

#[cfg(test)]
pub(crate) fn check_write() -> Result<(), String> {
    if let Some(left) = WRITES.get() {
        WRITES.set(left.checked_sub(1));
        if left == 0 {
            return Err(text(std::io::Error::from(std::io::ErrorKind::StorageFull)));
        }
    }
    Ok(())
}

pub(super) fn retained(folder: &Path) -> Result<(), String> {
    if occupied(&folder.join(DISCARD))? {
        return Err("discarded video draft".into());
    }
    Ok(())
}

fn copy_range(
    source: &mut (impl Read + Seek),
    target: &mut (impl Write + Seek),
    range: Range<u64>,
) -> Result<(), String> {
    use std::io::SeekFrom::Start;
    let length = range.end.checked_sub(range.start).ok_or("invalid range")?;
    source.seek(Start(range.start)).map_err(text)?;
    target.seek(Start(range.start)).map_err(text)?;
    if std::io::copy(&mut source.take(length), target).map_err(text)? != length
        || target.stream_position().map_err(text)? != range.end
    {
        return Err("incomplete video copy".into());
    }
    Ok(())
}

fn decode(path: &Path) -> Result<u64, String> {
    let mut video = media::Frames::open(path, None)?;
    let mut count = 0;
    let mut last = -1;
    while let Some((at, _)) = video.next_bgra(0)? {
        if at <= last {
            return Err("invalid recovered video time".into());
        }
        last = at;
        count += 1;
    }
    if count == 0 {
        return Err("no readable video".into());
    }
    let duration = video.length(path)?;
    if let Some(mut sound) = media::Mix::open(path, 0, duration)? {
        let total = i128::from(duration) * i128::from(media::RATE) / i128::from(media::SECOND);
        let total = usize::try_from(total).map_err(text)?;
        for start in (0..total).step_by(4800) {
            sound.take((start + 4800).min(total))?;
        }
    }
    Ok(count)
}

impl Storage<'_> {
    // Called after the agent gate and actual device opens, before frame one.
    pub fn note_manual_take(&self, id: u128, roles: &[(u32, Role)]) -> Result<(), String> {
        let mut note = File::create_new(self.draft(id).join(MANUAL)).map_err(text)?;
        note.write_all(&serde_json::to_vec(roles).map_err(text)?)
            .map_err(text)?;
        note.sync_all().map_err(text)
    }

    pub fn close_manual_take(&self, id: u128) -> Result<(), String> {
        fs::remove_file(self.draft(id).join(MANUAL)).map_err(text)
    }

    #[cfg(test)]
    pub fn recover(&self, id: u128) -> Result<Recovery, String> {
        let result = self.recovery_state(id)?;
        if let Recovery::Current(project) = &result {
            WorkingCopy::resume(&self.draft(id), project.clone())?;
        }
        Ok(result)
    }

    // The caller must lock and validate the source through WorkingCopy::resume.
    pub(super) fn recovery_state(&self, id: u128) -> Result<Recovery, String> {
        let folder = self.draft(id);
        let _dir = directory(&folder)?;
        retained(&folder)?;
        self.retry_gesture_removal(id)?;
        // A failed descriptor is never a license to bypass edits or masks
        // by falling back to the unedited recording.
        if occupied(&folder.join(Slot::Saved.name()))?
            || occupied(&folder.join(Slot::Recovery.name()))?
        {
            let mut candidates = Vec::new();
            for slot in [Slot::Saved, Slot::Recovery] {
                if !occupied(&folder.join(slot.name()))? {
                    continue;
                }
                let file = member(&folder, slot.name())?;
                let bytes = Project::bytes(&file)?;
                match serde_json::from_slice::<Project>(&bytes) {
                    Ok(project) => {
                        project.timeline()?;
                        candidates.push(project);
                    }
                    Err(e) if e.is_eof() => continue,
                    Err(e) => return Err(text(e)),
                }
            }
            let project = candidates
                .into_iter()
                .max_by_key(|p| p.revision)
                .ok_or("no readable video project")?;
            return Ok(Recovery::Current(project));
        }

        let note = member(&folder, MANUAL)?;
        if note.metadata().map_err(text)?.len() > LIMIT {
            return Err("invalid take provenance".into());
        }
        let roles: Vec<(u32, Role)> = serde_json::from_reader(&note).map_err(text)?;
        if roles.len() > 2
            || roles
                .iter()
                .any(|(_, role)| !matches!(role, Role::Microphone | Role::System))
        {
            return Err("invalid take roles".into());
        }
        let mut source = admission::source(&folder)?;
        let bytes = mp4::recorded_prefix(&source)?;
        let (copy, work) = self.begin(bytes)?;
        let path = work.join(SOURCE);
        let result = (|| {
            let mut output = File::create_new(&path).map_err(text)?;
            copy_range(&mut source, &mut output, 0..bytes)?;
            output.sync_all().map_err(text)?;
            drop(output);
            let lock = admission::source(&work)?;
            mp4::inspect(&lock)?;
            let frames = decode(&path)?;
            drop(lock);
            self.recorded(copy, &roles, None)?;
            Ok(Recovery::TailLost {
                copy,
                bytes,
                frames,
            })
        })();
        if result.is_err() {
            let _ = self.abandon(copy);
        }
        result
    }

    // Mark first. Even a locked file or interrupted cleanup cannot revive
    // the take. Never recurse and never follow a name from a descriptor.
    pub fn abandon(&self, id: u128) -> Result<(), String> {
        let folder = self.draft(id);
        let dir = directory(&folder)?;
        let marker = folder.join(DISCARD);
        if !occupied(&marker)? {
            File::create_new(&marker)
                .and_then(|f| f.sync_all())
                .map_err(text)?;
        }
        let lock = member(&folder, DISCARD)?;
        for name in [
            MANUAL,
            Slot::Recovery.name(),
            Slot::Saved.name(),
            gestures::NAME,
            gestures::PENDING,
            SOURCE,
        ] {
            let path = folder.join(name);
            if occupied(&path)? {
                drop(member(&folder, name)?);
                fs::remove_file(path).map_err(text)?;
            }
        }
        drop(lock);
        fs::remove_file(marker).map_err(text)?;
        drop(dir);
        fs::remove_dir(folder).map_err(text)
    }
}

#[cfg(test)]
mod tests;
