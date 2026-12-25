//! Recovery of local numeric drafts only. Never interpret a received folder
//! as a request to salvage, delete or publish anything.
use super::*;
use admission::{directory, member};
use storage::{occupied, Storage};

pub(super) const MANUAL: &str = "manual-take.json";
const DISCARD: &str = "discard";
/// In an interrupted take: the id of the copy last recovered from it.
pub(super) const RECOVERED: &str = "recovered";
/// In a draft reopened from a saved project: the shelf ids of that project, one per line, the last one in force.
/// Never part of a saved project.
pub(super) const ORIGIN: &str = "origin";
/// In a draft that lost some of its drawings, until it is saved.
pub(super) const LOST: &str = "drawings-lost";
/// In a draft whose last edits could not be read, until it is saved.
pub(super) const OLDER: &str = "older-version";
/// What only concerns the draft, and never leaves with the project.
pub(super) const NOTES: [&str; 3] = [ORIGIN, LOST, OLDER];
pub(super) const ALIGNED: &str = "aligned.part";

#[derive(Debug, PartialEq)]
// Returned once and matched at once: the unused bytes never pile up.
#[allow(clippy::large_enum_variant)]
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

pub(super) fn write_note(folder: &Path, name: &str, note: &str) -> Result<(), String> {
    remove_note(folder, name)?;
    let mut file = File::create_new(folder.join(name)).map_err(text)?;
    file.write_all(note.as_bytes()).map_err(text)?;
    file.sync_all().map_err(text)
}

pub(super) fn read_note(folder: &Path, name: &str) -> Result<String, String> {
    let mut note = String::new();
    if occupied(&folder.join(name))? {
        member(folder, name)?
            .take(MAX_BYTES)
            .read_to_string(&mut note)
            .map_err(text)?;
    }
    Ok(note)
}

pub(super) fn remove_note(folder: &Path, name: &str) -> Result<(), String> {
    if occupied(&folder.join(name))? {
        drop(member(folder, name)?);
        fs::remove_file(folder.join(name)).map_err(text)?;
    }
    Ok(())
}

/// Where what a published folder must not have waits while a save publishes it: beside the draft, in the private profile.
pub(super) fn aside(folder: &Path, name: &str) -> std::path::PathBuf {
    folder.with_extension(name)
}

pub(super) fn set_aside(folder: &Path, name: &str) -> Result<(), String> {
    let path = folder.join(name);
    if occupied(&path)? {
        drawings::patiently(|| fs::rename(&path, aside(folder, name)).map_err(text))?;
    }
    Ok(())
}

/// Puts back what a save that failed or was stopped had set aside. Without its draft, it was published: it goes.
pub(super) fn restore(folder: &Path) -> Result<(), String> {
    for name in NOTES.into_iter().chain([drawings::NAME]) {
        let aside = aside(folder, name);
        if !occupied(&aside)? {
            continue;
        }
        drawings::patiently(|| {
            if occupied(folder)? {
                fs::rename(&aside, folder.join(name)).map_err(text)
            } else {
                fs::remove_file(&aside).map_err(text)
            }
        })?;
    }
    Ok(())
}

/// Opens a draft without the drawings that are not there any more, and leaves a note of it for the user. Both documents
/// change: neither may name them again.
pub(super) fn mend(folder: &Path, project: &mut Project) -> Result<(), String> {
    restore(folder)?;
    if !drawings::salvage(folder, project, false)? {
        return Ok(());
    }
    write_note(folder, LOST, "")?;
    for slot in [Slot::Saved, Slot::Recovery] {
        let path = folder.join(slot.name());
        if !occupied(&path)? {
            continue;
        }
        // One a stop cut short is dealt with elsewhere.
        let Ok(mut document) = Project::read(&member(folder, slot.name())?) else {
            continue;
        };
        if drawings::salvage(folder, &mut document, false)? {
            replace(
                &path,
                &document,
                &serde_json::to_vec(&document).map_err(text)?,
            )?;
        }
    }
    Ok(())
}

pub(super) fn discarded(folder: &Path) -> Result<bool, String> {
    occupied(&folder.join(DISCARD))
}

pub(super) fn retained(folder: &Path) -> Result<(), String> {
    if discarded(folder)? {
        return Err("discarded video draft".into());
    }
    Ok(())
}

// What a stop during `replace` or an alignment leaves. Only these names are ours.
pub(super) fn unfinished(name: &str) -> bool {
    name == ALIGNED
        || ["project.", "recovery.", "drawings."].iter().any(|slot| {
            name.strip_prefix(slot)
                .and_then(|rest| rest.strip_suffix(".part"))
                .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
        })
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
        let roles = serde_json::to_string(roles).map_err(text)?;
        note.write_all(format!("{roles}\n").as_bytes())
            .map_err(text)?;
        note.sync_all().map_err(text)
    }

    /// Adds a mark to the note, for a take that is killed.
    pub fn note_mark(&self, id: u128, at: i64) -> Result<(), String> {
        let path = self.draft(id).join(MANUAL);
        let mut note = File::options().append(true).open(path).map_err(text)?;
        note.write_all(format!("{at}\n").as_bytes()).map_err(text)
    }

    /// Adds a drawing that shows from `at`, just under `above` or over all of them, or that leaves then.
    pub fn note_drawing(
        &self,
        id: u128,
        at: i64,
        picture: &str,
        shows: Option<&str>,
    ) -> Result<(), String> {
        let sign = if shows.is_some() { '+' } else { '-' };
        let above = shows.unwrap_or_default();
        let path = self.draft(id).join(MANUAL);
        let mut note = File::options().append(true).open(path).map_err(text)?;
        note.write_all(format!("{sign}{at} {picture} {above}\n").as_bytes())
            .map_err(text)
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
            let mut torn = false;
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
                    Err(e) if e.is_eof() => torn |= slot == Slot::Recovery,
                    Err(e) => return Err(text(e)),
                }
            }
            let project = candidates
                .into_iter()
                .max_by_key(|p| p.revision)
                .ok_or("no readable video project")?;
            if torn {
                // The next edit replaces that file, and what was in it is still missing.
                write_note(&folder, OLDER, "")?;
            }
            return Ok(Recovery::Current(project));
        }

        // The roles on the first line, then a mark on each, or a drawing that shows (`+`) or leaves (`-`). Read whole:
        // changes made during a pause have no limit, and a drawing without its end would stay on the film.
        let mut lines = String::new();
        member(&folder, MANUAL)?
            .read_to_string(&mut lines)
            .map_err(text)?;
        let mut lines = lines.split_inclusive('\n');
        let roles: Vec<(u32, Role)> =
            serde_json::from_str(lines.next().unwrap_or_default()).map_err(text)?;
        // Times of the film: those past what could be read are left out.
        let mut marks = Vec::new();
        let mut drawn: Vec<drawings::Drawing> = Vec::new();
        for line in lines.filter_map(|line| line.strip_suffix('\n')) {
            if let Some((at, rest)) = line.split_once(' ') {
                let (picture, above) = rest.split_once(' ').unwrap_or((rest, ""));
                let Ok(time) = at.get(1..).unwrap_or_default().parse() else {
                    continue;
                };
                let open = |name: &str| {
                    let mut all = drawn.iter();
                    all.position(|d| d.span.end == i64::MAX && d.picture == name)
                };
                if at.starts_with('+') {
                    let place = open(above).unwrap_or(drawn.len());
                    let picture = picture.into();
                    let span = time..i64::MAX;
                    drawn.insert(
                        place,
                        drawings::Drawing {
                            span,
                            picture,
                            ..Default::default()
                        },
                    );
                } else if let Some(place) = open(picture) {
                    drawn[place].span.end = time;
                }
            } else if let Ok(at) = line.parse() {
                marks.push(at);
            }
        }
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
            // Repacked as it is copied: the reader must find every fragment, and a second copy may not fit.
            if let Some(file) = mp4::align_take(&source, bytes, &path)? {
                storage::delete_on_close(&file, false)?;
            } else {
                let mut output = File::create_new(&path).map_err(text)?;
                copy_range(&mut source, &mut output, 0..bytes)?;
                output.sync_all().map_err(text)?;
            }
            mp4::inspect(&admission::source(&work)?)?;
            // Before the descriptor: stopped during this long reading, the copy goes at the next launch.
            let frames = decode(&path)?;
            let names = drawn.iter().map(|d| d.picture.as_str());
            drawings::copy(&folder, &work, names)?;
            self.recorded(copy, &roles, None, None, marks, drawn)?;
            write_note(&folder, RECOVERED, &copy.to_string())?;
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
        let mut names = [
            MANUAL,
            RECOVERED,
            ORIGIN,
            LOST,
            OLDER,
            Slot::Recovery.name(),
            Slot::Saved.name(),
            gestures::NAME,
            gestures::PENDING,
            drawings::NAME,
            SOURCE,
        ]
        .into_iter()
        .chain(NOTES)
        .map(String::from)
        .collect::<Vec<_>>();
        for item in fs::read_dir(&folder).map_err(text)? {
            let name = item.map_err(text)?.file_name();
            names.extend(name.to_str().filter(|n| unfinished(n)).map(String::from));
        }
        for name in names {
            let path = folder.join(&name);
            if occupied(&path)? {
                drop(member(&folder, &name)?);
                fs::remove_file(path).map_err(text)?;
            }
        }
        // An unknown file is not ours to delete: it stays, and so does the mark.
        if fs::read_dir(&folder).map_err(text)?.count() != 1 {
            return Err("unexpected draft contents".into());
        }
        drop(lock);
        fs::remove_file(marker).map_err(text)?;
        drop(dir);
        fs::remove_dir(folder).map_err(text)
    }

    /// At launch, before anything can open or record a draft: finishes the removals a stop or a busy file
    /// left halfway, and drops the copies it left without a descriptor. False when one waits for next time.
    pub fn sweep(&self) -> bool {
        let mut done = self.sweep_exports();
        // Keep the verified directory open while looking for pending removals.
        let Ok(_root) = self.checked_drafts() else {
            return done;
        };
        let Ok(items) = fs::read_dir(self.data.join("video-drafts")) else {
            return false;
        };
        for item in items.flatten() {
            let name = item.file_name();
            let name = name.to_str().unwrap_or_default();
            let (name, waiting) = match name.split_once('.') {
                Some((name, _)) => (name, true),
                None => (name, false),
            };
            let Ok(id) = name.parse::<u128>() else {
                continue;
            };
            if waiting {
                done &= restore(&self.draft(id)).is_ok();
            }
            if self.draft(id) == item.path() {
                done &= self.finish_removal(id).is_ok();
            }
        }
        done
    }

    fn finish_removal(&self, id: u128) -> Result<(), String> {
        let folder = self.draft(id);
        drawings::tidy(&folder)?;
        if !occupied(&folder.join(DISCARD))? {
            // A take is noted before its first image, an import or a copy described after its last byte.
            for name in [MANUAL, Slot::Saved.name(), Slot::Recovery.name()] {
                if occupied(&folder.join(name))? {
                    return self.retry_gesture_removal(id);
                }
            }
        }
        self.abandon(id)
    }
}

#[cfg(test)]
mod tests;
