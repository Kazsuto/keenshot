//! Video prototype. Only use these paths in an app-owned working directory.
//! A received project must go through a separate admission step first.

use std::fs::{self, File};
use std::io::{Read, Seek, Write};
use std::ops::Range;
use std::path::Path;

use serde::de::{Error, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::clean::Clean;
use crate::media;
use crate::timeline::{Speed, Timeline, Zoom};
use crate::{retouch, text};

mod admission;
pub(crate) mod backdrop;
pub(crate) mod delivery;
pub(crate) mod editing;
pub(crate) use admission::digest;
pub(crate) mod drawings;
pub(crate) mod effects;
pub(crate) mod follow;
pub(crate) mod gestures;
pub(crate) mod guide;
mod mp4;
pub(crate) mod pointer;
pub(crate) mod recovery;
pub(crate) mod reframe;
pub(crate) mod shelf;
pub(crate) mod sounds;
pub(crate) mod storage;
pub(crate) mod suggestions;
#[cfg(test)]
mod trial;
pub(crate) mod waits;
pub use admission::WorkingCopy;

pub(crate) const SOURCE: &str = "source.mp4";
const VERSION: u32 = 1;
const MAX_BYTES: u64 = 1024 * 1024;
const MAX_AUDIO: usize = 63; // Reader limit of 64 streams including video.
const MAX_EDITS: usize = 4096;
/// Of one take.
pub const MAX_MARKS: usize = 1000;

// Stop at the limit during decoding, before building an oversized vector.
fn bounded<'de, D, T, const N: usize>(input: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct List<T, const N: usize>(std::marker::PhantomData<T>);

    impl<'de, T: Deserialize<'de>, const N: usize> Visitor<'de> for List<T, N> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "at most {N} items")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut items = Vec::new();
            while items.len() < N {
                let Some(item) = seq.next_element()? else {
                    return Ok(items);
                };
                items.push(item);
            }
            if seq.next_element::<IgnoredAny>()?.is_some() {
                return Err(A::Error::invalid_length(N + 1, &self));
            }
            Ok(items)
        }
    }

    input.deserialize_seq(List::<T, N>(std::marker::PhantomData))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Microphone,
    System,
    Mixed,
    Unlabeled,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Track {
    pub stream: u32,
    pub role: Role,
    pub percent: u16,
    pub shift_ms: i32,
    /// For a voice made cleaner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clean: Option<Clean>,
}

/// Source times are signed 100 ns ticks. Keep the original cuts so that each
/// can be restored independently. No preview paths or temporary solo state.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Project {
    pub version: u32,
    pub revision: u64,
    pub source: String,
    pub sha256: [u8; 32],
    pub size: (u32, u32),
    pub duration: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gestures: Option<[u8; 32]>,
    /// The pictures have no pointer: it is drawn from `gestures`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer: Option<pointer::Pointer>,
    #[serde(deserialize_with = "bounded::<_, _, MAX_AUDIO>")]
    pub audio: Vec<Track>,
    #[serde(deserialize_with = "bounded::<_, _, MAX_EDITS>")]
    pub cuts: Vec<Range<i64>>,
    #[serde(deserialize_with = "bounded::<_, _, MAX_EDITS>")]
    pub masks: Vec<(Range<i64>, [f64; 4])>,
    #[serde(deserialize_with = "bounded::<_, _, MAX_EDITS>")]
    pub silence: Vec<Range<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, MAX_EDITS>"
    )]
    pub zooms: Vec<Zoom>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, MAX_EDITS>"
    )]
    pub speeds: Vec<Speed>,
    /// Where the pictures marked during the take start.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, MAX_MARKS>"
    )]
    pub marks: Vec<i64>,
    /// The marks and double clicks whose suggested zoom was accepted or refused, or that a zoom already showed.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, { suggestions::MAX_SETTLED }>"
    )]
    pub settled: Vec<i64>,
    /// The waits found and not refused, that could play faster. They go with the journal too.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, { waits::MAX }>"
    )]
    pub waits: Vec<Range<i64>>,
    /// The silences found and not refused, that could leave the film. As the waits.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, { waits::MAX }>"
    )]
    pub pauses: Vec<Range<i64>>,
    /// From the back to the front.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, { drawings::MAX }>"
    )]
    pub drawings: Vec<drawings::Drawing>,
    /// The film leaves them all aside.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drawings_hidden: bool,
    #[serde(default, skip_serializing_if = "reframe::Reframe::none")]
    pub reframe: reframe::Reframe,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<backdrop::Backdrop>,
    /// The profile of the page its look came from. The film never depends on it: the project has its own settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// How its exports are made, once the user or a profile chose. They leave the film as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movie: Option<delivery::Movie>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gif: Option<delivery::Gif>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, { sounds::MAX }>"
    )]
    pub sounds: Vec<sounds::Clip>,
    /// Where the music goes down.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded::<_, _, MAX_EDITS>"
    )]
    pub dips: Vec<sounds::Dip>,
    /// The step by step guide made from the film, which stays as it is. It goes with the journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<guide::Guide>,
    /// Always 1: the size of an export is in `movie`.
    pub output_scale: f64,
}

pub(crate) fn valid_size((w, h): (u32, u32)) -> bool {
    (2..=8192).contains(&w) && (2..=8192).contains(&h) && u64::from(w) * u64::from(h) <= 8192 * 4096
}

/// Several passages in a row hold as much as a single one.
fn within(one: &Range<i64>, mut all: Vec<Range<i64>>) -> bool {
    media::merge_spans(&mut all);
    all.iter()
        .any(|two| two.start <= one.start && one.end <= two.end)
}

impl Project {
    pub fn render_settings(
        &self,
        solo: Option<u32>,
    ) -> (media::ProjectTrial, Vec<media::TrackLevel>) {
        // Listening to one track leaves the others out, the clicks and the added sounds with them.
        let mut pointer = self.pointer.clone();
        if let Some(pointer) = pointer.as_mut().filter(|_| solo.is_some()) {
            pointer.look.click = false;
        }
        let options = media::ProjectTrial {
            masks: self.masks.clone(),
            silence: self.silence.clone(),
            zooms: self.zooms.clone(),
            drawings: self.shown_drawings().to_vec(),
            reframe: self.reframe.clone(),
            backdrop: self.backdrop.clone(),
            pointer: pointer.map(|pointer| (pointer, self.size)),
            shifts: self.audio.iter().map(|t| (t.stream, t.shift_ms)).collect(),
            cleans: self
                .audio
                .iter()
                .filter_map(|t| Some((t.stream, t.clean.clone()?)))
                .collect(),
            sounds: if solo.is_some() {
                Vec::new()
            } else {
                self.sounds.clone()
            },
            dips: self.dips.clone(),
            ..Default::default()
        };
        let levels = self
            .audio
            .iter()
            .map(|t| media::TrackLevel {
                stream: t.stream,
                percent: if solo.is_none_or(|id| id == t.stream) {
                    t.percent
                } else {
                    0
                },
            })
            .collect();
        (options, levels)
    }

    /// The same film with its voices as they were recorded, to compare.
    pub(crate) fn raw(&self) -> Self {
        let mut raw = self.clone();
        raw.audio.iter_mut().for_each(|track| track.clean = None);
        raw.sounds.iter_mut().for_each(|clip| clip.clean = None);
        raw
    }

    /// What it needs in `drawings.bin`.
    pub(crate) fn records(&self) -> impl Iterator<Item = &str> {
        let pictures = self.drawings.iter().map(|d| d.picture.as_str());
        pictures
            .chain(self.sounds.iter().map(|clip| clip.sound.as_str()))
            .chain(self.background())
    }

    /// The record of what is behind the film.
    fn background(&self) -> Option<&str> {
        self.backdrop.as_ref()?.picture.as_deref()
    }

    fn shown_drawings(&self) -> &[drawings::Drawing] {
        if self.drawings_hidden {
            &[]
        } else {
            &self.drawings
        }
    }

    /// The size of the film, once cropped, turned and surrounded.
    pub fn film(&self) -> (u32, u32) {
        let film = self.reframe.film(self.size);
        self.backdrop.as_ref().map_or(film, |b| b.whole(film))
    }

    /// The part [x, y, width, height] of the source it keeps.
    pub fn kept(&self) -> [f64; 4] {
        backdrop::kept(&self.reframe, &self.backdrop, self.size)
    }

    /// Whether this film hides a part of the pictures of the take that `other` shows.
    pub(crate) fn hides_more(&self, other: &Self) -> bool {
        let shows = |[x, y, w, h]: [f64; 4], [l, t, wide, high]: [f64; 4]| {
            x <= l && y <= t && x + w >= l + wide && y + h >= t + high
        };
        let masked = |(span, rect): &(Range<i64>, [f64; 4])| {
            let masks = other.masks.iter().filter(|(_, over)| shows(*over, *rect));
            let hidden = masks.map(|(span, _)| span).chain(&other.cuts);
            within(span, hidden.cloned().collect())
        };
        !(self.cuts.iter().all(|cut| within(cut, other.cuts.clone()))
            && self.masks.iter().all(masked)
            && shows(self.kept(), other.kept()))
    }

    /// Whether this film silences a part of the take that `other` lets hear.
    pub(crate) fn silences_more(&self, other: &Self) -> bool {
        // They take the added sounds too, the rest only the tracks.
        let silent = |film: &Self| [&film.silence[..], &film.cuts].concat();
        let muted = |film: &Self, track: &Track| {
            let whole = (track.percent == 0).then_some(0..film.duration);
            let speeds = film.speeds.iter().filter(|speed| speed.muted);
            let passages = speeds.map(|speed| speed.span.clone()).chain(whole);
            passages.chain(silent(film)).collect::<Vec<_>>()
        };
        let heard = |(ours, theirs): (&Track, &Track)| {
            let (now, then) = (muted(self, ours), muted(other, theirs));
            // Moved, it has another part of the take under the same passage.
            if ours.shift_ms != theirs.shift_ms && theirs.percent > 0 {
                return now.is_empty();
            }
            now.iter().all(|span| within(span, then.clone()))
        };
        !(self.silence.iter().all(|span| within(span, silent(other)))
            && self.audio.iter().zip(&other.audio).all(heard))
    }

    /// Whether both make the same film, whatever was found, marked, refused or explained in them.
    pub(crate) fn same_film(&self, other: &Self) -> bool {
        let [ours, theirs] = [self, other].map(|film| Self {
            revision: 0,
            profile: None,
            marks: Vec::new(),
            settled: Vec::new(),
            waits: Vec::new(),
            pauses: Vec::new(),
            guide: None,
            movie: None,
            gif: None,
            ..film.clone()
        });
        ours == theirs
    }

    /// The preview's largest size. Protection, framing and drawings need every
    /// source pixel, so only a film without them is shrunk while it is decoded. The pointer is drawn at any size.
    pub fn preview_size(&self) -> (u32, u32) {
        let (w, h) = self.size;
        let plain = self.masks.is_empty() && self.zooms.is_empty() && self.reframe.none();
        if !(plain && self.shown_drawings().is_empty() && self.backdrop.is_none()) {
            return media::halved(self.film());
        }
        let width = ((w / 2) & !1).clamp(2, 640);
        let height = u64::from(h) * u64::from(width) / u64::from(w);
        (width, (height as u32 & !1).max(2))
    }

    fn same_source(&self, other: &Self) -> bool {
        self.sha256 == other.sha256
            && self.gestures == other.gestures
            && self.size == other.size
            && self.duration == other.duration
            && self
                .audio
                .iter()
                .map(|t| t.stream)
                .eq(other.audio.iter().map(|t| t.stream))
    }

    pub fn timeline(&self) -> Result<Timeline, String> {
        if self.version != VERSION || self.source != SOURCE || self.revision == 0 {
            return Err("unsupported video project".into());
        }
        if !valid_size(self.size) || self.output_scale != 1. {
            return Err("invalid video dimensions or scale".into());
        }
        if self.audio.len() > MAX_AUDIO
            || [
                self.cuts.len(),
                self.masks.len(),
                self.silence.len(),
                self.zooms.len(),
                self.speeds.len(),
                self.dips.len(),
            ]
            .iter()
            .sum::<usize>()
                > MAX_EDITS
        {
            return Err("too many tracks or edits".into());
        }
        for (i, track) in self.audio.iter().enumerate() {
            if track.percent > 200
                || track.clean.as_ref().is_some_and(|clean| !clean.valid())
                || track.stream >= 64
                || self.audio[..i].iter().any(|other| {
                    other.stream == track.stream
                        || (track.role != Role::Unlabeled && other.role == track.role)
                })
            {
                return Err("invalid audio track".into());
            }
        }
        let invalid =
            |span: &Range<i64>| span.start < 0 || span.is_empty() || span.end > self.duration;
        if self.silence.iter().any(invalid)
            || self
                .masks
                .iter()
                .any(|(span, rect)| invalid(span) || !media::valid_mask(*rect, self.size))
        {
            return Err("invalid protection".into());
        }
        if !self.reframe.valid(self.size) {
            return Err("invalid framing".into());
        }
        if self.backdrop.as_ref().is_some_and(|b| !b.valid()) {
            return Err("invalid backdrop".into());
        }
        // Letters, digits and dashes: an id, never the name the user gave it.
        let plain = |id: &str| id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if self
            .profile
            .as_deref()
            .is_some_and(|id| !(1..=64).contains(&id.len()) || !plain(id))
        {
            return Err("invalid profile".into());
        }
        if !self.movie.is_none_or(|movie| movie.valid()) || !self.gif.is_none_or(|gif| gif.valid())
        {
            return Err("invalid export settings".into());
        }
        if self.zooms.iter().any(|zoom| {
            !zoom.valid(self.size, self.duration)
                || zoom.follow.is_some() && self.gestures.is_none()
        }) {
            return Err("invalid zoom".into());
        }
        if self
            .pointer
            .as_ref()
            .is_some_and(|pointer| self.gestures.is_none() || !pointer.valid())
        {
            return Err("invalid pointer".into());
        }
        let unordered = |times: &[i64]| {
            times.iter().any(|at| !(0..self.duration).contains(at))
                || times.windows(2).any(|pair| pair[1] <= pair[0])
        };
        if unordered(&self.marks) || self.marks.len() > MAX_MARKS {
            return Err("invalid mark".into());
        }
        // They say when something happened: they go with the journal.
        if unordered(&self.settled)
            || self.settled.len() > suggestions::MAX_SETTLED
            || !self.settled.is_empty() && self.gestures.is_none()
        {
            return Err("invalid settled moment".into());
        }
        if [&self.waits, &self.pauses]
            .iter()
            .any(|found| !waits::valid(found, self.duration))
        {
            return Err("invalid wait".into());
        }
        if self.drawings.len() > drawings::MAX
            || self.drawings.iter().any(|d| !d.valid(self.duration))
        {
            return Err("invalid drawing".into());
        }
        if self.sounds.len() > sounds::MAX
            || self.sounds.iter().any(|clip| !clip.valid(self.duration))
            || self.dips.iter().any(|dip| !dip.valid(self.duration))
        {
            return Err("invalid sound".into());
        }
        if (self.guide.as_ref()).is_some_and(|guide| !guide.valid(self.size, self.duration)) {
            return Err("invalid guide".into());
        }
        // Sorted, so a neighbour is the only one that can overlap.
        if self
            .zooms
            .windows(2)
            .any(|pair| pair[1].span.start < pair[0].span.end)
        {
            return Err("overlapping zooms".into());
        }
        if self.speeds.iter().any(|speed| !speed.valid(self.duration)) {
            return Err("invalid speed".into());
        }
        if self
            .speeds
            .windows(2)
            .any(|pair| pair[1].span.start < pair[0].span.end)
        {
            return Err("overlapping speeds".into());
        }
        Timeline::new(self.duration, &self.cuts, &self.speeds).ok_or_else(|| "invalid cuts".into())
    }

    fn bytes(mut file: &File) -> Result<Vec<u8>, String> {
        if file.metadata().map_err(text)?.len() > MAX_BYTES {
            return Err("video project too large".into());
        }
        let mut bytes = Vec::new();
        file.rewind().map_err(text)?;
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(text)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err("video project too large".into());
        }
        Ok(bytes)
    }

    fn read(file: &File) -> Result<Self, String> {
        let project: Self = serde_json::from_slice(&Self::bytes(file)?).map_err(text)?;
        project.timeline()?;
        Ok(project)
    }

    // Only the fixed name is opened, never a path supplied by the descriptor.
    fn check_source(&self, folder: &Path) -> Result<File, String> {
        let path = folder.join(SOURCE);
        let file = admission::source(folder)?;
        mp4::check(&file, self)?;
        if admission::digest(&file)? != self.sha256 {
            return Err("video content has changed".into());
        }
        let frames = media::Frames::open(&path, None)?;
        if (frames.width, frames.height) != self.size
            || (frames.length(&path)? != self.duration
                && frames.project_length(&path)? != self.duration)
        {
            return Err("video source has changed".into());
        }
        let levels = retouch::project_levels(&path)?;
        if levels.len() != self.audio.len()
            || levels
                .iter()
                .any(|level| !self.audio.iter().any(|t| t.stream == level.stream))
        {
            return Err("audio tracks have changed".into());
        }
        Ok(file)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Slot {
    Saved,
    Recovery,
}

impl Slot {
    fn name(self) -> &'static str {
        match self {
            Self::Saved => "project.json",
            Self::Recovery => "recovery.json",
        }
    }

    pub fn open(self, folder: &Path) -> Result<Project, String> {
        recovery::retained(folder)?;
        let project = Project::read(&admission::member(folder, self.name())?)?;
        project.check_source(folder)?;
        gestures::checked(folder, &project)?;
        drawings::checked(folder, &project)?;
        Ok(project)
    }

    pub fn save(self, folder: &Path, project: &Project) -> Result<(), String> {
        recovery::retained(folder)?;
        project.timeline()?;
        let _lock = project.check_source(folder)?;
        let _track = gestures::checked(folder, project)?;
        let _drawings = drawings::checked(folder, project)?;
        let path = folder.join(self.name());
        if storage::occupied(&path)? {
            let file = admission::member(folder, self.name())?;
            let previous = Project::read(&file)?;
            if previous.revision >= project.revision {
                return Err("stale video project".into());
            }
        }
        let bytes = serde_json::to_vec(project).map_err(text)?;
        replace(&path, project, &bytes)
    }
}

/// Like write_whole, but never truncate an existing part. Verify through the
/// same open handle before flushing it and replacing just the selected slot.
fn replace(path: &Path, expected: &Project, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let mut file = File::create_new(&part).map_err(text)?;
    let result = (|| {
        #[cfg(test)]
        if let Err(error) = recovery::check_write() {
            file.write_all(&bytes[..bytes.len() / 2]).map_err(text)?;
            return Err(error);
        }
        file.write_all(bytes).map_err(text)?;
        if Project::read(&file)? != *expected {
            return Err("video project verification failed".into());
        }
        file.sync_all().map_err(text)?;
        drop(file);
        fs::rename(&part, path).map_err(text)
    })();
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use media::SECOND;

    pub(crate) fn edit() -> Project {
        Project {
            version: 1,
            revision: 1,
            source: SOURCE.into(),
            sha256: [0; 32],
            size: (320, 180),
            duration: 30 * SECOND,
            gestures: None,
            pointer: None,
            audio: Vec::new(),
            cuts: vec![5 * SECOND..7 * SECOND, 16 * SECOND..19 * SECOND],
            masks: vec![(5..6, [0.25, 0., 10.5, 180.])],
            silence: std::iter::once(10..20).collect(),
            zooms: Vec::new(),
            speeds: Vec::new(),
            marks: Vec::new(),
            settled: Vec::new(),
            waits: Vec::new(),
            pauses: Vec::new(),
            drawings: Vec::new(),
            drawings_hidden: false,
            reframe: Default::default(),
            backdrop: None,
            profile: None,
            movie: None,
            gif: None,
            sounds: Vec::new(),
            dips: Vec::new(),
            guide: None,
            output_scale: 1.,
        }
    }

    pub(crate) fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("video-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn stored_cuts_restore_independently_and_keep_late_ticks() {
        let dir = scratch("ticks");
        let path = dir.join("video.json");
        let mut project = edit();
        // Drawn by hand: every digit comes back, or the edit would be refused.
        project.masks = (1..200)
            .map(|n| {
                (
                    5..6,
                    [f64::from(n) / 7.3, 0.1, 300. - f64::from(n) / 3.7, 180.],
                )
            })
            .collect();
        for duration in [30 * SECOND, 1800 * SECOND, 7202 * SECOND + 1] {
            project.duration = duration;
            let bytes = serde_json::to_vec(&project).unwrap();
            replace(&path, &project, &bytes).unwrap();
            let mut reopened = Project::read(&File::open(&path).unwrap()).unwrap();
            let timeline = reopened.timeline().unwrap();
            assert_eq!(timeline.duration(), duration - 5 * SECOND);
            assert_eq!(timeline.output_at(21 * SECOND), Some(16 * SECOND));
            assert_eq!(
                timeline.source_at(duration - 5 * SECOND - 1),
                Some(duration - 1)
            );
            reopened.cuts.remove(0);
            let restored = reopened.timeline().unwrap();
            assert_eq!(restored.duration(), duration - 3 * SECOND);
            assert_eq!(restored.output_at(21 * SECOND), Some(18 * SECOND));
            assert_eq!(restored.output_at(17 * SECOND), None);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    pub(crate) fn fixture(dir: &Path) -> Project {
        let source = dir.join(SOURCE);
        let mut saved = edit();

        // Share immutable encoded bytes only. Each test owns its file and handles.
        static CLIP: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        let original = CLIP.get_or_init(|| {
            let size = saved.size;
            let mut writer =
                media::Writer::create(&source, size, size, 30, &[1, 1], media::SCREEN_BPP).unwrap();
            let pixels = vec![40; 320 * 180 * 4];
            for i in 0..60 {
                let time = i * SECOND / 30;
                writer.video(&pixels, time).unwrap();
                for track in 0..2 {
                    writer.audio(track, &[0; 1600], time).unwrap();
                }
            }
            writer.finish().unwrap();
            fs::read(&source).unwrap()
        });
        if !source.exists() {
            fs::write(&source, original).unwrap();
        }
        saved.sha256 = admission::digest(&File::open(&source).unwrap()).unwrap();
        saved.duration = media::Frames::open(&source, None)
            .unwrap()
            .length(&source)
            .unwrap();
        saved.cuts = vec![10..20, SECOND..SECOND + 1];
        let levels = retouch::project_levels(&source).unwrap();
        assert_eq!(levels.len(), 2);
        // Supply roles explicitly, in reverse reader order.
        saved.audio = vec![
            Track {
                stream: levels[1].stream,
                role: Role::System,
                percent: 0,
                shift_ms: -40,
                clean: None,
            },
            Track {
                stream: levels[0].stream,
                role: Role::Microphone,
                percent: 150,
                shift_ms: 40,
                clean: None,
            },
        ];
        assert_eq!(&fs::read(&source).unwrap(), original);
        saved
    }

    #[test]
    fn recovery_and_save_are_independent_and_match_the_actual_streams() {
        let dir = scratch("slots");
        let source = dir.join(SOURCE);
        assert!(Slot::Saved.save(&dir, &edit()).is_err());
        assert!(!dir.join(Slot::Saved.name()).exists());
        let saved = fixture(&dir);
        let original = fs::read(&source).unwrap();
        Slot::Saved.save(&dir, &saved).unwrap();
        let mut recovery = saved.clone();
        recovery.revision = 2;
        recovery.cuts.remove(0);
        Slot::Recovery.save(&dir, &recovery).unwrap();
        assert_eq!(Slot::Saved.open(&dir).unwrap(), saved);
        assert_eq!(Slot::Recovery.open(&dir).unwrap(), recovery);

        let mut next = recovery.clone();
        next.revision = 3;
        next.audio[0].percent = 100;
        let path = dir.join(Slot::Recovery.name());
        let bytes = serde_json::to_vec(&next).unwrap();
        recovery::full_after(0);
        assert!(replace(&path, &next, &bytes).is_err());
        assert_eq!(Slot::Recovery.open(&dir).unwrap(), recovery);
        assert!(replace(&path, &next, &bytes[..bytes.len() - 1]).is_err());
        assert_eq!(Slot::Recovery.open(&dir).unwrap(), recovery);
        let part = path.with_extension(format!("{}.part", std::process::id()));
        fs::write(&part, b"unrelated").unwrap();
        assert!(Slot::Recovery.save(&dir, &next).is_err());
        assert_eq!(fs::read(&part).unwrap(), b"unrelated");
        assert_eq!(Slot::Recovery.open(&dir).unwrap(), recovery);
        Slot::Saved.save(&dir, &next).unwrap();
        assert!(Slot::Saved.save(&dir, &saved).is_err());
        assert_eq!(Slot::Saved.open(&dir).unwrap(), next);

        for bad in [62, next.audio[1].stream] {
            let mut invalid = next.clone();
            invalid.audio[0].stream = bad;
            fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
            assert!(Slot::Recovery.open(&dir).is_err());
        }
        next.audio.pop();
        assert!(next.check_source(&dir).is_err());
        fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert!(Slot::Recovery.open(&dir).is_err());
        assert_eq!(Slot::Saved.open(&dir).unwrap().revision, 3);
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn protection_over_a_cut_covers_what_a_restoration_brings_back() {
        use editing::{Change, Editor};
        let mut project = edit();
        (project.masks, project.silence) = (vec![], vec![]);
        project.audio.push(Track {
            stream: 1,
            role: Role::System,
            percent: 100,
            shift_ms: 0,
            clean: None,
        });
        let mut editor = Editor::new(&project);
        let rect = [10., 10., 20., 20.];
        let zoom = |index, span| Change::Zoom {
            index,
            span,
            center: [320., 180.],
            factor: 2.,
            enter: 0,
            exit: 0,
            smooth: true,
            follow: None,
            whole: false,
        };
        // Four to six seconds of the film hide the cut from five to seven.
        let across = || 4 * SECOND..6 * SECOND;
        for change in [
            Change::Mask {
                index: None,
                span: across(),
                rect,
            },
            Change::Silence {
                index: None,
                span: across(),
            },
            zoom(None, across()),
        ] {
            project = editor.apply(&project, change).unwrap();
        }
        let source = 4 * SECOND..8 * SECOND;
        assert_eq!(project.masks, [(source.clone(), rect)]);
        assert_eq!(project.silence, std::slice::from_ref(&source));
        assert_eq!(project.zooms[0].span, source);
        let protected = project.clone();
        // A silence covers moments of the source: moving a track under it
        // would let out what it hides.
        let shift = || Change::Shift { stream: 1, ms: 40 };
        assert_eq!(
            editor.clone().apply(&project, shift()).unwrap_err(),
            "review protected sound before shifting"
        );
        let mut freed = editor.clone();
        let quiet = freed.apply(&project, Change::RemoveSilence(0)).unwrap();
        // A cut too: what it took away would come back beside it.
        assert!(freed.clone().apply(&quiet, shift()).is_err());
        let whole = Change::Restore {
            index: 0,
            left: true,
            ticks: 2 * SECOND,
        };
        let quiet = freed.apply(&quiet, whole).unwrap();
        let other = Change::Restore {
            index: 0,
            left: true,
            ticks: 3 * SECOND,
        };
        let quiet = freed.apply(&quiet, other).unwrap();
        let moved = freed.apply(&quiet, shift()).unwrap();
        assert_eq!(moved.audio[0].shift_ms, 40);
        assert!(editor
            .clone()
            .apply(&project, zoom(None, 5 * SECOND..8 * SECOND))
            .is_err());

        // Cut the start of the mask, then move only its visible end.
        project = editor
            .apply(&protected, Change::Remove(3 * SECOND..5 * SECOND))
            .unwrap();
        let change = Change::Mask {
            index: Some(0),
            span: 3 * SECOND..5 * SECOND,
            rect,
        };
        project = editor.apply(&project, change).unwrap();
        assert_eq!(project.masks[0].0, 4 * SECOND..9 * SECOND);
        for _ in 0..2 {
            project = editor.apply(&project, Change::Undo).unwrap();
        }
        assert_eq!(
            (&project.masks, &project.silence, &project.zooms),
            (&protected.masks, &protected.silence, &protected.zooms)
        );
    }

    /// As `project.json` was written before the marks.
    const UNMARKED: &str = r#"{"version":1,"revision":4,"source":"source.mp4","sha256":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"size":[320,180],"duration":300000000,"audio":[],"cuts":[{"start":50000000,"end":70000000}],"masks":[],"silence":[],"outputScale":1.0}"#;

    #[test]
    fn marks_find_their_picture_after_a_cut_an_undo_and_a_reopening() {
        use editing::{Change, Editor};
        let old: Project = serde_json::from_str(UNMARKED).unwrap();
        old.timeline().unwrap();
        assert!(old.marks.is_empty() && old.pointer.is_none());
        assert_eq!(serde_json::to_string(&old).unwrap(), UNMARKED);

        let mut project = old;
        // Before the cut, in it, on the first picture after it, and later.
        project.marks = [4, 6, 7, 20].map(|n| n * SECOND).to_vec();
        let reopened = |project: &Project| -> Project {
            serde_json::from_slice(&serde_json::to_vec(project).unwrap()).unwrap()
        };
        let shown = |project: &Project| {
            let view = Editor::new(project).view(project).unwrap();
            serde_json::to_value(view).unwrap()["marks"].clone()
        };
        let at = |times: [Option<i64>; 4]| serde_json::json!(times.map(|t| t.map(|n| n * SECOND)));
        project = reopened(&project);
        assert_eq!(shown(&project), at([Some(4), None, Some(5), Some(18)]));
        let mut editor = Editor::new(&project);
        let cut = editor
            .apply(&project, Change::Remove(3 * SECOND..5 * SECOND))
            .unwrap();
        assert_eq!(shown(&reopened(&cut)), at([None, None, Some(3), Some(16)]));
        let whole = Change::Restore {
            index: 0,
            left: true,
            ticks: 2 * SECOND,
        };
        let back = editor.clone().apply(&cut, whole).unwrap();
        assert_eq!(shown(&back)[0], serde_json::json!(4 * SECOND));
        let fewer = editor.apply(&cut, Change::RemoveMark(2)).unwrap();
        assert_eq!(fewer.marks, [4, 6, 20].map(|n| n * SECOND));
        let mut undone = fewer;
        for _ in 0..2 {
            undone = editor.apply(&undone, Change::Undo).unwrap();
        }
        assert_eq!(shown(&undone), shown(&project));
        for bad in [vec![-1], vec![30 * SECOND], vec![5, 5], vec![6, 5]] {
            project.marks = bad;
            assert!(project.timeline().is_err(), "{:?}", project.marks);
        }
        project.marks.clear();
        // A pointer is drawn from a journal, at a size that makes sense.
        project.pointer = Some(pointer::Pointer::new(1.));
        assert!(project.timeline().is_err());
        project.gestures = Some([0; 32]);
        project.timeline().unwrap();
        for scale in [0., -1., 11., f64::NAN] {
            project.pointer = Some(pointer::Pointer {
                scale,
                ..pointer::Pointer::new(1.)
            });
            assert!(project.timeline().is_err(), "{scale}");
        }
    }

    #[test]
    fn the_look_of_a_pointer_changes_undoes_and_never_adds_one() {
        use editing::{Change, Editor};
        let mut project: Project = serde_json::from_str(UNMARKED).unwrap();
        let look = |change: serde_json::Value| -> Result<Change, _> {
            serde_json::from_value(serde_json::json!({ "pointer": change }))
        };
        let large = || look(serde_json::json!({"size": 150, "steady": true})).unwrap();
        assert!(Editor::new(&project).apply(&project, large()).is_err());
        (project.gestures, project.pointer) = (Some([0; 32]), Some(pointer::Pointer::new(1.25)));
        let mut editor = Editor::new(&project);
        let edited = editor.apply(&project, large()).unwrap();
        let json = serde_json::to_string(&edited).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&json).unwrap(), edited);
        assert_eq!(edited.pointer.as_ref().unwrap().scale, 1.25);
        assert_ne!(edited.pointer, project.pointer);
        let view = serde_json::to_value(editor.view(&edited).unwrap()).unwrap();
        assert_eq!(view["pointer"]["size"], 150);
        for bad in [
            serde_json::json!({"size": 24}),
            serde_json::json!({"size": 401}),
            serde_json::json!({"smoothing": 101}),
        ] {
            let bad = look(bad).unwrap();
            assert!(editor.clone().apply(&edited, bad).is_err());
        }
        // The size of the screen is a fact of the take.
        assert!(look(serde_json::json!({"scale": 2})).is_err());
        let back = editor.apply(&edited, Change::Undo).unwrap();
        assert_eq!(back.pointer, project.pointer);
    }

    #[test]
    fn a_drawing_keeps_its_passage_through_cuts_and_undo() {
        use editing::{Change, Editor};
        let project: Project = serde_json::from_str(UNMARKED).unwrap();
        let mut editor = Editor::new(&project);
        let put = |index, picture: &str| Change::Drawing {
            index,
            // On the output: 5 to 7 s of the source are cut.
            span: 4 * SECOND..6 * SECOND,
            picture: picture.repeat(64),
            enter: SECOND,
            exit: 0,
        };
        assert!(editor.clone().apply(&project, put(Some(0), "a")).is_err());
        assert!(editor.clone().apply(&project, put(None, "g")).is_err());
        let one = editor.apply(&project, put(None, "a")).unwrap();
        assert_eq!(one.drawings[0].span, 4 * SECOND..8 * SECOND);
        let two = editor.apply(&one, put(Some(0), "b")).unwrap();
        assert_eq!(two.drawings[0].picture, "b".repeat(64));
        let gone = editor.apply(&two, Change::RemoveDrawing(0)).unwrap();
        assert!(gone.drawings.is_empty());
        let mut back = gone;
        for _ in 0..2 {
            back = editor.apply(&back, Change::Undo).unwrap();
        }
        assert_eq!(back.drawings, one.drawings);
        let view = serde_json::to_value(editor.view(&back).unwrap()).unwrap();
        let shown = serde_json::json!({"start": 4 * SECOND, "end": 6 * SECOND});
        assert_eq!(view["drawings"][0][0], shown);

        // The row leaves the film and comes back, with all it holds.
        let hidden = editor.apply(&back, Change::HideDrawings(true)).unwrap();
        assert_eq!(hidden.drawings, back.drawings);
        assert!(hidden.render_settings(None).0.drawings.is_empty());
        let read: Project = serde_json::from_slice(&serde_json::to_vec(&hidden).unwrap()).unwrap();
        assert!(read == hidden && read.preview_size() == project.preview_size());
        let shown = editor.apply(&hidden, Change::Undo).unwrap();
        assert_eq!(shown.render_settings(None).0.drawings, back.drawings);
    }

    #[test]
    fn a_profile_changes_the_look_of_a_film_and_nothing_else() {
        use editing::{Change, Editor};
        let wear = |id: &str, pointer: serde_json::Value| -> Change {
            let backdrop = serde_json::json!({
                "format": "9:16", "cover": true, "align": 4, "padding": 64, "inset": 0, "insetColor": [255, 255, 255],
                "radius": 16, "shadow": "spread", "opacity": 25, "picture": "a".repeat(64), "blur": 5,
            });
            let look = serde_json::json!({ "id": id, "backdrop": backdrop, "pointer": pointer });
            serde_json::from_value(serde_json::json!({ "profile": look })).unwrap()
        };
        let halo = || serde_json::json!({ "halo": true });
        let mut project = edit();
        project.speeds = vec![Speed {
            span: 8 * SECOND..9 * SECOND,
            percent: 200,
            muted: true,
            enter: 0,
            exit: 0,
        }];
        project.drawings = vec![drawings::Drawing {
            span: 0..SECOND,
            picture: "b".repeat(64),
            ..Default::default()
        }];
        project.reframe.turns = 1;
        // Nothing to draw it from: the page leaves that part out.
        assert!(Editor::new(&project)
            .apply(&project, wear("demo", halo()))
            .is_err());
        let plain = Editor::new(&project)
            .apply(&project, wear("demo", serde_json::Value::Null))
            .unwrap();
        assert!(plain.pointer.is_none() && plain.backdrop.is_some());

        (project.gestures, project.pointer) = (Some([0; 32]), Some(pointer::Pointer::new(1.25)));
        let mut editor = Editor::new(&project);
        let worn = editor.apply(&project, wear("demo", halo())).unwrap();
        assert_eq!(worn.profile.as_deref(), Some("demo"));
        assert_eq!(worn.pointer.as_ref().unwrap().scale, 1.25);
        assert_ne!(worn.pointer, project.pointer);
        let read: Project = serde_json::from_slice(&serde_json::to_vec(&worn).unwrap()).unwrap();
        assert_eq!(read, worn);
        let view = serde_json::to_value(editor.view(&worn).unwrap()).unwrap();
        assert_eq!(view["profile"], "demo");
        // The rest of the film is as it was, and one undo gives its look back too.
        let mut rest = worn.clone();
        rest.backdrop.clone_from(&project.backdrop);
        rest.profile.clone_from(&project.profile);
        rest.pointer.clone_from(&project.pointer);
        rest.revision = project.revision;
        assert_eq!(rest, project);
        let mut back = editor.apply(&worn, Change::Undo).unwrap();
        back.revision = project.revision;
        assert_eq!(back, project);

        for bad in ["", "Client Dupont", "../demo", "é", &"a".repeat(65)] {
            let mut hostile = project.clone();
            hostile.profile = Some(bad.into());
            let refused = hostile.timeline().err();
            assert_eq!(refused.as_deref(), Some("invalid profile"), "{bad}");
        }
    }

    #[test]
    fn a_film_hides_more_once_a_part_is_masked_silent_out_of_frame_or_cut() {
        let root = scratch("hides-more");
        let mut film = fixture(&root);
        fs::remove_dir_all(root).unwrap();
        film.cuts = vec![100..200, 200..250, 300..400];
        film.silence.push(500..600);
        film.speeds = vec![crate::timeline::Speed {
            span: 600..700,
            percent: 200,
            muted: false,
            enter: 0,
            exit: 0,
        }];
        (film.audio[0].percent, film.audio[1].percent) = (0, 100);
        film.masks = vec![(100..900, [10., 10., 50., 50.])];
        film.reframe.crop = Some([0, 0, 200, 150]);
        let after = |change: &dyn Fn(&mut Project)| {
            let mut next = film.clone();
            change(&mut next);
            (next.hides_more(&film), next.silences_more(&film))
        };
        let fill = Some(backdrop::Backdrop {
            format: backdrop::Format::Tall,
            cover: true,
            ..Default::default()
        });
        let less: [&dyn Fn(&mut Project); 12] = [
            &|_| (),
            &|p| p.cuts[0] = 120..200,
            &|p| p.cuts.clear(),
            &|p| p.cuts = vec![100..250, 300..400],
            &|p| p.masks.push((210..240, [0., 0., 200., 150.])),
            &|p| p.silence.push(310..320),
            &|p| p.audio[0].percent = 100,
            &|p| p.silence.clear(),
            &|p| p.masks.clear(),
            &|p| p.masks[0] = (200..800, [20., 20., 10., 10.]),
            &|p| p.reframe.crop = None,
            &|p| p.reframe.mirror = true,
        ];
        let more: [&dyn Fn(&mut Project); 7] = [
            &|p| p.backdrop = fill.clone(),
            &|p| p.cuts[0] = 90..200,
            &|p| p.cuts.push(700..701),
            &|p| p.masks[0].0.end += 1,
            &|p| p.masks[0].1[2] += 1.,
            &|p| p.masks[0].1[0] -= 1.,
            &|p| p.reframe.crop = Some([0, 0, 199, 150]),
        ];
        let quieter: [&dyn Fn(&mut Project); 4] = [
            &|p| p.silence[0].end += 1,
            &|p| p.speeds[0].muted = true,
            &|p| p.audio[1].percent = 0,
            &|p| p.audio[1].shift_ms += 100,
        ];
        assert_eq!(less.map(after), [(false, false); 12]);
        assert_eq!(quieter.map(after), [(false, true); 4]);
        assert_eq!(more.map(after).map(|(hidden, _)| hidden), [true; 7]);
    }

    #[test]
    fn the_settings_of_an_export_are_no_step_of_the_edit() {
        use editing::{Change, Editor};
        let change = |json: serde_json::Value| -> Change { serde_json::from_value(json).unwrap() };
        let movie = |lines: u16| serde_json::json!({ "size": { "lines": lines }, "rate": { "kbps": 2500 }, "fps": 15 });
        let gif = |width: u16| serde_json::json!({ "fps": 12, "width": width, "optimize": false, "quality": 60 });
        let project = edit();
        assert!(!serde_json::to_string(&project).unwrap().contains("movie"));
        let mut editor = Editor::new(&project);
        let split = editor.apply(&project, Change::Split(SECOND)).unwrap();
        let cut = editor.apply(&split, Change::Remove(0..SECOND)).unwrap();
        let back = editor.apply(&cut, Change::Undo).unwrap();
        let set = change(serde_json::json!({ "movie": movie(720) }));
        let set = editor.apply(&back, set).unwrap();
        let both = change(serde_json::json!({ "gif": gif(640) }));
        let set = editor.apply(&set, both).unwrap();
        let wanted = |p: &Project| {
            let made = serde_json::to_value(p).unwrap();
            (made["movie"].clone(), made["gif"].clone())
        };
        assert_eq!(wanted(&set), (movie(720), gif(640)));
        assert_eq!(set.cuts, project.cuts);
        let read: Project = serde_json::from_slice(&serde_json::to_vec(&set).unwrap()).unwrap();
        assert_eq!(read, set);
        // The edit they came after can still be made again, and undone, without them.
        let again = editor.apply(&set, Change::Redo).unwrap();
        assert_eq!((&again.cuts, wanted(&again)), (&cut.cuts, wanted(&set)));
        let undone = editor.apply(&again, Change::Undo).unwrap();
        assert_eq!(
            (&undone.cuts, wanted(&undone)),
            (&project.cuts, wanted(&set))
        );

        // Those of a profile come and go with its look. One without any leaves the film its own.
        let wear = |movie: serde_json::Value| {
            change(serde_json::json!({
                "profile": { "id": "demo", "backdrop": null, "pointer": null, "movie": movie },
            }))
        };
        let worn = editor.apply(&undone, wear(movie(1080))).unwrap();
        assert_eq!(wanted(&worn), (movie(1080), gif(640)));
        let bare = editor.apply(&worn, wear(serde_json::Value::Null)).unwrap();
        assert_eq!(wanted(&bare), (movie(1080), gif(640)));
        let bare = editor.apply(&bare, Change::Undo).unwrap();
        let bare = editor.apply(&bare, Change::Undo).unwrap();
        assert_eq!(wanted(&bare), wanted(&set));

        for (good, bad) in [
            (r#"{"lines":720}"#, r#"{"lines":4320}"#),
            (r#"{"lines":720}"#, r#"{"percent":0}"#),
            (r#"{"lines":720}"#, r#""huge""#),
            (r#"{"kbps":2500}"#, r#"{"kbps":0}"#),
            (r#"{"kbps":2500}"#, r#"{"kbps":4294967295}"#),
            (r#"{"kbps":2500}"#, r#"{"quality":"best"}"#),
            (r#""fps":15"#, r#""fps":0"#),
            (r#""fps":15"#, r#""fps":15,"path":"C:/""#),
            (r#""fps":12"#, r#""fps":0"#),
            (r#""fps":12"#, r#""fps":100"#),
            (r#""quality":60"#, r#""quality":0"#),
            (r#""quality":60"#, r#""quality":101"#),
            (r#""width":640"#, r#""width":70000"#),
        ] {
            let text = serde_json::to_string(&set).unwrap();
            assert!(text.contains(good), "{good}");
            let hostile = serde_json::from_str::<Project>(&text.replace(good, bad));
            let refused = hostile.is_err() || hostile.unwrap().timeline().is_err();
            assert!(refused, "{bad}");
        }
    }

    #[test]
    fn a_drawing_appears_and_goes_away_at_its_own_pace() {
        let project: Project = serde_json::from_str(UNMARKED).unwrap();
        let one = |enter, exit| drawings::Drawing {
            span: SECOND..3 * SECOND,
            picture: "a".repeat(64),
            enter,
            exit,
        };
        let fading = one(SECOND, SECOND / 2);
        for (at, share) in [
            (SECOND - 1, 0),
            (SECOND, 0),
            (SECOND * 3 / 2, 128),
            (2 * SECOND, 255),
            (SECOND * 5 / 2, 255),
            (SECOND * 11 / 4, 128),
            (3 * SECOND, 0),
        ] {
            assert_eq!(fading.share(at), share, "{at}");
        }
        assert_eq!(one(0, 0).share(SECOND), 255);
        assert_eq!(one(0, 0).share(3 * SECOND - 1), 255);
        assert!(!one(0, 0).fades(&(0..4 * SECOND)));
        assert!(!fading.fades(&(2 * SECOND..SECOND * 5 / 2)));
        assert!(fading.fades(&(2 * SECOND..SECOND * 5 / 2 + 1)));
        for (enter, exit, good) in [
            (SECOND, SECOND, true),
            (SECOND, SECOND + 1, false),
            (-1, 0, false),
            (0, -1, false),
            (i64::MAX, 1, false),
        ] {
            let mut film = project.clone();
            film.drawings = vec![one(enter, exit)];
            assert_eq!(film.timeline().is_ok(), good, "{enter} {exit}");
        }
    }

    #[test]
    fn unsupported_invalid_and_oversized_descriptors_are_rejected() {
        let dir = scratch("limits");
        let path = dir.join("video.json");
        let json = serde_json::to_string(&edit()).unwrap();
        for (from, to) in [
            ("\"version\":1", "\"version\":2"),
            ("\"revision\":1", "\"revision\":0"),
            ("\"version\":1", "\"version\":1,\"unknownMask\":[]"),
            (SOURCE, "../other.mp4"),
            ("0.25", "1e999"),
            ("0.25", "NaN"),
            ("0.25", "-1"),
            ("320", "4294967295"),
            ("320", "0"),
            ("\"end\":6", "\"end\":5"),
            ("\"end\":70000000", "\"end\":310000000"),
            ("\"outputScale\":1.0", "\"outputScale\":null"),
            ("\"outputScale\":1.0", "\"outputScale\":0.5"),
        ] {
            let invalid = json.replace(from, to);
            assert_ne!(json, invalid);
            fs::write(&path, invalid).unwrap();
            assert!(Project::read(&File::open(&path).unwrap()).is_err(), "{to}");
        }
        let mut zoomed = edit();
        zoomed.zooms.push(crate::timeline::Zoom {
            span: SECOND..3 * SECOND,
            center: [320., 180.],
            factor: 8.,
            enter: SECOND,
            exit: SECOND,
            smooth: false,
            follow: None,
            whole: false,
        });
        type Spoil = fn(&mut crate::timeline::Zoom);
        let read = |project: &Project| {
            fs::write(&path, serde_json::to_vec(project).unwrap()).unwrap();
            Project::read(&File::open(&path).unwrap())
        };
        assert_eq!(read(&zoomed).unwrap(), zoomed);
        let bad: [(&str, Spoil); 9] = [
            ("early", |z| z.span.start = -1),
            ("empty", |z| {
                (z.span, z.enter, z.exit) = (SECOND..SECOND, 0, 0)
            }),
            ("late", |z| z.span.end = 30 * SECOND + 1),
            ("ramps", |z| z.exit += 1),
            ("negative ramp", |z| z.enter = -1),
            ("flat", |z| z.factor = 1.),
            ("too close", |z| z.factor = 8.1),
            ("right", |z| z.center[0] = 320.1),
            ("above", |z| z.center[1] = -0.1),
        ];
        for (name, spoil) in bad {
            let mut project = zoomed.clone();
            spoil(&mut project.zooms[0]);
            assert_eq!(read(&project).unwrap_err(), "invalid zoom", "{name}");
        }
        let mut following = zoomed.clone();
        following.zooms[0].follow = Some(crate::timeline::Follow {
            sensitivity: 100,
            softness: 100,
        });
        // Without the journal there is nothing to follow.
        assert_eq!(read(&following).unwrap_err(), "invalid zoom");
        following.gestures = Some([0; 32]);
        assert_eq!(read(&following).unwrap(), following);
        for field in ["sensitivity", "softness"] {
            let mut hostile = serde_json::to_value(&following).unwrap();
            hostile["zooms"][0]["follow"][field] = 101.into();
            let hostile: Project = serde_json::from_value(hostile).unwrap();
            assert_eq!(hostile.timeline().err().unwrap(), "invalid zoom", "{field}");
        }
        let mut invalid = edit();
        for n in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            invalid.masks[0].1[1] = n;
            assert!(invalid.timeline().is_err());
        }
        let mut large = edit();
        large.silence = vec![0..1; MAX_EDITS + 1];
        fs::write(&path, serde_json::to_vec(&large).unwrap()).unwrap();
        assert!(Project::read(&File::open(&path).unwrap()).is_err());
        let mut bytes = json.into_bytes();
        bytes.resize(MAX_BYTES as usize + 1, b' ');
        fs::write(&path, bytes).unwrap();
        assert!(Project::read(&File::open(&path).unwrap()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_passage_changes_speed_and_every_other_edit_still_lands_where_it_was_made() {
        use editing::{Change, Editor};
        let mut project = edit();
        project.audio = vec![Track {
            stream: 1,
            role: Role::Mixed,
            percent: 100,
            shift_ms: 0,
            clean: None,
        }];
        let before = serde_json::to_string(&project).unwrap();
        assert!(!before.contains("speeds"));
        let mut editor = Editor::new(&project);
        let speed = |index, span, percent| Change::Speed {
            index,
            span,
            percent,
            muted: false,
            enter: 0,
            exit: 0,
        };
        let tenths = |from: i64, to: i64| from * SECOND / 10..to * SECOND / 10;
        // 8 to 12 s of the source.
        project = editor
            .apply(&project, speed(None, tenths(60, 100), 200))
            .unwrap();
        assert_eq!(project.speeds[0].span, 8 * SECOND..12 * SECOND);
        assert_eq!(project.timeline().unwrap().duration(), 23 * SECOND);
        let view = serde_json::to_value(editor.view(&project).unwrap()).unwrap();
        assert_eq!(view["speeds"][0][0]["end"], 8 * SECOND);
        assert_eq!(view["cuts"][1][0], 12 * SECOND);
        assert_eq!(view["parts"][2][0]["start"], 8 * SECOND);
        // Another value keeps the passage.
        project = editor
            .apply(&project, speed(Some(0), tenths(60, 80), 400))
            .unwrap();
        assert_eq!(project.speeds[0].span, 8 * SECOND..12 * SECOND);
        assert_eq!(project.timeline().unwrap().duration(), 22 * SECOND);
        let refused = |change| editor.clone().apply(&project, change).unwrap_err();
        let across = speed(None, tenths(65, 90), 50);
        assert_eq!(refused(across), "overlapping speeds");
        for percent in [0, 24, 1601] {
            assert_eq!(
                refused(speed(Some(0), tenths(60, 70), percent)),
                "invalid speed"
            );
        }
        // One cut across its end, 10 to 13 s of the source, that one gesture brings back.
        project = editor
            .apply(&project, Change::Remove(tenths(65, 80)))
            .unwrap();
        assert_eq!(project.cuts[1], 10 * SECOND..13 * SECOND);
        assert_eq!(project.cuts.len(), 3);
        let restore = Change::Restore {
            index: 1,
            left: true,
            ticks: 3 * SECOND,
        };
        project = editor.apply(&project, restore).unwrap();
        assert_eq!(project.timeline().unwrap().duration(), 22 * SECOND);
        // A slower passage: 20 to 22 s of the source, from 12 to 20 s of the film.
        project = editor
            .apply(&project, speed(None, tenths(120, 140), 25))
            .unwrap();
        assert_eq!(project.speeds[1].span, 20 * SECOND..22 * SECOND);
        // Two zooms that touch, on a tick the source doesn't have. Their ramps fit in it.
        let zoom = |span| Change::Zoom {
            index: None,
            span,
            center: [160., 90.],
            factor: 2.,
            enter: SECOND / 2,
            exit: SECOND / 2,
            smooth: true,
            follow: None,
            whole: false,
        };
        let join = 14 * SECOND + 3;
        for span in [12 * SECOND..join, join..16 * SECOND] {
            project = editor.apply(&project, zoom(span)).unwrap();
        }
        let [left, right] = &project.zooms[..] else {
            panic!()
        };
        assert_eq!(left.span.end, right.span.start);
        assert_eq!((left.enter, left.exit), (SECOND / 4, SECOND / 4));
        let read = |project: &Project| -> Project {
            serde_json::from_slice(&serde_json::to_vec(project).unwrap()).unwrap()
        };
        assert_eq!(read(&project), project);
        let last = project.clone();
        for _ in 0..7 {
            project = editor.apply(&project, Change::Undo).unwrap();
        }
        project.revision = 1;
        assert_eq!(serde_json::to_string(&project).unwrap(), before);
        for _ in 0..7 {
            project = editor.apply(&project, Change::Redo).unwrap();
        }
        assert_eq!((project.speeds, project.zooms), (last.speeds, last.zooms));
        // A sound left out follows the picture: moving the track would let it out.
        let mut project = Project {
            cuts: Vec::new(),
            silence: Vec::new(),
            ..edit()
        };
        project.audio = last.audio;
        for muted in [false, true] {
            project.speeds = vec![Speed {
                span: 0..SECOND,
                percent: 200,
                muted,
                enter: 0,
                exit: 0,
            }];
            let shift = Change::Shift { stream: 1, ms: 5 };
            let moved = Editor::new(&project).apply(&project, shift);
            assert_eq!(moved.is_err(), muted);
        }
    }

    #[test]
    fn forged_speeds_are_refused() {
        let speeds = |speeds: serde_json::Value| {
            let mut project = serde_json::to_value(edit()).unwrap();
            project["speeds"] = speeds;
            let project: Project = serde_json::from_value(project).map_err(text)?;
            project.timeline().map(|timeline| timeline.duration())
        };
        let one = |start: i64, end: i64, percent: i64| serde_json::json!({ "span": { "start": start, "end": end }, "percent": percent });
        assert_eq!(
            speeds(serde_json::json!([one(8 * SECOND, 12 * SECOND, 200)])),
            Ok(23 * SECOND)
        );
        for (start, end, percent) in [
            (0, 5, 0),
            (0, 5, 24),
            (0, 5, 1601),
            (0, 5, -100),
            (0, 5, 65_636),
            (-1, 5, 200),
            (5, 5, 200),
            (6, 5, 200),
            (0, 30 * SECOND + 1, 200),
            (0, i64::MAX, 200),
        ] {
            let made = speeds(serde_json::json!([one(start, end, percent)]));
            assert!(made.is_err(), "{start} {end} {percent}");
        }
        for pair in [
            [one(0, 10, 200), one(9, 20, 200)],
            [one(10, 20, 200), one(0, 10, 200)],
        ] {
            assert_eq!(
                speeds(serde_json::json!(pair)).unwrap_err(),
                "overlapping speeds"
            );
        }
        let many: Vec<_> = (0..=MAX_EDITS as i64).map(|n| one(n, n + 1, 200)).collect();
        assert!(speeds(many.into()).is_err());
    }
}
