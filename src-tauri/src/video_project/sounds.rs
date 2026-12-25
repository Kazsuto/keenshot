//! Music and voices added to a film. Each one starts with a moment of the source, then plays at its own speed on the
//! clock of the film: a cut or a faster passage under it doesn't break it. `drawings.bin` holds what they play, decoded
//! when they came in: a project from another PC never has Windows decode a sound nobody chose.
use super::*;
use crate::clean::{Meter, Reducer, MARGIN};
use media::{boundary, sample_at, RATE, SECOND};
use std::os::windows::fs::FileExt;

/// In one project.
pub(crate) const MAX: usize = 100;
/// The most one of them lasts.
// ponytail: a sound is whole in memory while it comes in or is saved, 345 MB at that length; by parts if longer ones are asked for.
pub(crate) const LONGEST: i64 = 1800 * SECOND;
/// How a record of a sound starts. Its channels follow, then its samples at `RATE`, 16-bit.
const HEAD: [u8; 3] = *b"PCM";
/// How long the music takes to go down before a passage, and to come back after it.
const DIP: usize = RATE as usize * 3 / 10;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Clip {
    /// The moment of the source it starts with. In a cut, it starts at the join.
    pub at: i64,
    /// Its record: the SHA-256 of its body.
    pub sound: String,
    /// How long the whole sound is.
    pub total: i64,
    /// The part of it that plays.
    pub start: i64,
    pub length: i64,
    pub percent: u16,
    #[serde(default, skip_serializing_if = "crate::timeline::is_zero")]
    pub enter: i64,
    #[serde(default, skip_serializing_if = "crate::timeline::is_zero")]
    pub exit: i64,
    /// For a voice: what is left of the music while it speaks, in percent. Music has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<u16>,
    /// Made cleaner. Its record stays as it came in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clean: Option<Clean>,
}

/// A passage of the source where the music goes down to `percent`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Dip {
    pub span: Range<i64>,
    pub percent: u16,
}

impl Clip {
    pub(super) fn valid(&self, duration: i64) -> bool {
        (0..duration).contains(&self.at)
            && drawings::named(&self.sound)
            && (1..=LONGEST).contains(&self.total)
            && (0..self.total).contains(&self.start)
            && (1..=self.total - self.start).contains(&self.length)
            && self.percent <= 200
            && (0..=self.length).contains(&self.enter)
            && (0..=self.length - self.enter).contains(&self.exit)
            && self.under.is_none_or(|percent| percent <= 100)
            && self.clean.as_ref().is_none_or(Clean::valid)
    }

    /// Where the film plays it, up to the end of the film.
    pub(super) fn shown(&self, timeline: &Timeline) -> Option<Range<i64>> {
        let start = timeline.reached(self.at);
        let end = (start + self.length).min(timeline.duration());
        (start < end).then_some(start..end)
    }
}

impl Dip {
    pub(super) fn valid(&self, duration: i64) -> bool {
        self.span.start >= 0
            && !self.span.is_empty()
            && self.span.end <= duration
            && self.percent <= 100
    }
}

/// The body of a record for this sound, interleaved stereo at `RATE`. One that is the same on both sides is kept once.
pub(crate) fn body(stereo: &[i16]) -> Vec<u8> {
    let pairs = stereo.as_chunks::<2>().0;
    let sides = if pairs.iter().all(|[a, b]| a == b) {
        1
    } else {
        2
    };
    let mut body = Vec::with_capacity(4 + pairs.len() * 2 * sides);
    body.extend(HEAD);
    body.push(sides as u8);
    for pair in pairs {
        for sample in &pair[..sides] {
            body.extend(sample.to_le_bytes());
        }
    }
    body
}

/// The first bytes of a record are those of a sound.
pub(super) fn is(body: &[u8]) -> bool {
    body.starts_with(&HEAD)
}

/// How many bytes a sample takes in a record that starts like this.
fn width(head: &[u8]) -> Option<usize> {
    match head.strip_prefix(&HEAD)? {
        [1, ..] => Some(2),
        [2, ..] => Some(4),
        _ => None,
    }
}

/// How long the sound of a record is, or nothing when it is none.
pub(crate) fn length(body: &[u8]) -> Option<i64> {
    let width = width(body)?;
    let bytes = body.len() - 4;
    let length = boundary((bytes / width) as i64, RATE);
    (bytes.is_multiple_of(width) && (1..=LONGEST).contains(&length)).then_some(length)
}

/// One sound as the film plays it, in samples of the film.
struct Playing {
    range: Range<usize>,
    /// Where its first sample is in the file, and how many bytes each one takes.
    at: u64,
    width: usize,
    gain: f32,
    enter: usize,
    exit: usize,
    music: bool,
    reducer: Option<Reducer>,
}

/// What plays over the sound of a film.
pub(crate) struct Added {
    file: File,
    playing: Vec<Playing>,
    /// Where the music goes down, and what is left of it.
    dips: Vec<(Range<usize>, f32)>,
    /// Where the film is silent: a voice made cleaner takes nothing from there to its neighbours.
    pub silence: Vec<Range<usize>>,
}

/// From 0 at the ends of a range to 1 once `length` inside it.
fn ramp(elapsed: usize, length: usize) -> f32 {
    if elapsed >= length {
        1.
    } else {
        elapsed as f32 / length as f32
    }
}

impl Added {
    /// The page can add a record while this one reads: they only ever go to the end of the file, and one written again
    /// is another file.
    pub fn open(
        folder: &Path,
        clips: &[Clip],
        dips: &[Dip],
        timeline: &Timeline,
    ) -> Result<Option<Self>, String> {
        let samples = |span: Range<i64>| sample_at(span.start)..sample_at(span.end);
        let share = |percent: u16| f32::from(percent) / 100.;
        let shown = clips
            .iter()
            .filter(|clip| clip.percent > 0)
            .filter_map(|clip| Some((clip, clip.shown(timeline)?)));
        let shown: Vec<_> = shown.collect();
        if shown.is_empty() {
            return Ok(None);
        }
        let file = drawings::patiently(|| admission::growing(folder, drawings::NAME))?;
        let mut lows: Vec<_> = dips
            .iter()
            .filter_map(|dip| Some((samples(timeline.shown(&dip.span)?), share(dip.percent))))
            .collect();
        let names = shown.iter().map(|(clip, _)| clip.sound.as_str());
        let places = drawings::places(&file, names)?;
        let mut playing = Vec::new();
        for ((clip, range), place) in shown.into_iter().zip(places) {
            let mut head = [0; 4];
            file.seek_read(&mut head, place.start).map_err(text)?;
            let width = width(&head).ok_or("invalid sound")?;
            let at = place.start + 4 + (sample_at(clip.start) * width) as u64;
            let mut range = samples(range);
            let left = place.end.saturating_sub(at) as usize / width;
            range.end = range.end.min(range.start + left);
            if let Some(under) = clip.under {
                lows.push((range.clone(), share(under)));
            }
            playing.push(Playing {
                range,
                at,
                width,
                gain: share(clip.percent) * clip.clean.as_ref().map_or(1., Clean::gain),
                enter: sample_at(clip.enter),
                exit: sample_at(clip.exit),
                music: clip.under.is_none(),
                reducer: clip.clean.as_ref().and_then(Reducer::new),
            });
        }
        Ok(Some(Self {
            file,
            playing,
            dips: lows,
            silence: Vec::new(),
        }))
    }

    /// Listens to the whole sound of a clip, as it came in, for what would make its voice cleaner.
    pub fn measure(
        folder: &Path,
        clip: &Clip,
        cancelled: impl Fn() -> bool,
    ) -> Result<Option<Clean>, String> {
        let whole = Clip {
            at: 0,
            start: 0,
            length: clip.total,
            percent: 100,
            enter: 0,
            exit: 0,
            clean: None,
            ..clip.clone()
        };
        let alone = Timeline::new(clip.total, &[], &[]).ok_or("no sound")?;
        let sound = Self::open(folder, &[whole], &[], &alone)?.ok_or("no sound")?;
        let mut meter = Meter::new();
        let end = sample_at(clip.total);
        for from in (0..end).step_by(RATE as usize) {
            if cancelled() {
                return Err("cancelled".into());
            }
            let mut pcm = vec![0.; 2 * (end - from).min(RATE as usize)];
            sound.mix(from, &mut pcm)?;
            meter.hear(&pcm);
        }
        Ok(meter.finish())
    }

    /// Its samples, from the first one it plays, as interleaved stereo.
    fn read(&self, one: &Playing, part: Range<usize>) -> Result<Vec<f32>, String> {
        let mut bytes = vec![0; part.len() * one.width];
        let mut at = one.at + (part.start * one.width) as u64;
        let mut rest = bytes.as_mut_slice();
        while !rest.is_empty() {
            let read = self.file.seek_read(rest, at).map_err(text)?;
            if read == 0 {
                return Err("truncated sound".into());
            }
            at += read as u64;
            rest = &mut rest[read..];
        }
        let sides = bytes.chunks_exact(one.width).flat_map(|bytes| {
            [0, one.width - 2].map(|at| f32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]])))
        });
        Ok(sides.collect())
    }

    /// Adds them to `pcm`, interleaved stereo that starts at sample `from` of the film.
    pub fn mix(&self, from: usize, pcm: &mut [f32]) -> Result<(), String> {
        let until = from + pcm.len() / 2;
        let near: Vec<_> = self
            .dips
            .iter()
            .filter(|(span, _)| span.start < until + DIP && span.end + DIP > from)
            .collect();
        // The lowest wins: two voices at once don't take it down twice.
        let left = |at: usize| {
            near.iter().fold(1_f32, |least, (span, low)| {
                let away = if at < span.start {
                    span.start - at
                } else {
                    (at + 1).saturating_sub(span.end)
                };
                least.min(low + (1. - low) * ramp(away, DIP))
            })
        };
        for one in &self.playing {
            let (a, b) = (one.range.start.max(from), one.range.end.min(until));
            if a >= b {
                continue;
            }
            let part = a - one.range.start..b - one.range.start;
            let sound = match &one.reducer {
                Some(reducer) => {
                    let first = part.start.saturating_sub(MARGIN);
                    let last = (part.end + MARGIN).min(one.range.len());
                    let mut sound = self.read(one, first..last)?;
                    let start = one.range.start + first;
                    for span in &self.silence {
                        let [a, b] = [span.start, span.end]
                            .map(|at| at.clamp(start, start + last - first) - start);
                        sound[2 * a..2 * b].fill(0.);
                    }
                    reducer.reduce(&sound, first, part)
                }
                None => self.read(one, part)?,
            };
            let pairs = &mut pcm.as_chunks_mut::<2>().0[a - from..];
            for ((n, pair), sound) in (a..b).zip(pairs).zip(sound.as_chunks::<2>().0) {
                let faded =
                    ramp(n - one.range.start, one.enter).min(ramp(one.range.end - n, one.exit));
                let gain = one.gain * faded * if one.music { left(n) } else { 1. };
                pair[0] += sound[0] * gain;
                pair[1] += sound[1] * gain;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::video_project::tests::{edit, fixture, scratch};
    use editing::{Change, Editor};
    use std::os::windows::fs::OpenOptionsExt;

    /// A steady sound, on both sides or on each its own.
    pub(crate) fn flat(length: i64, sides: [i16; 2]) -> Vec<i16> {
        std::iter::repeat_n(sides, sample_at(length))
            .flatten()
            .collect()
    }

    /// Keeps it in a draft, and plays all of it from `at` as music.
    pub(crate) fn lay(folder: &Path, at: i64, stereo: &[i16]) -> Clip {
        let body = body(stereo);
        let total = length(&body).unwrap();
        Clip {
            at,
            sound: drawings::add(folder, &body, (320, 180)).unwrap(),
            total,
            start: 0,
            length: total,
            percent: 100,
            enter: 0,
            exit: 0,
            under: None,
            clean: None,
        }
    }

    fn film(cut: &Option<Range<i64>>) -> Timeline {
        Timeline::from_cuts(10 * SECOND, cut.as_slice()).unwrap()
    }

    /// What is heard on the left from `at` to `until`, given out by parts of `part` samples.
    fn heard(added: &Added, span: Range<i64>, part: usize) -> Vec<f32> {
        let (mut at, end) = (sample_at(span.start), sample_at(span.end));
        let mut all = Vec::new();
        while at < end {
            let next = (at + part).min(end);
            let mut pcm = vec![0.; 2 * (next - at)];
            added.mix(at, &mut pcm).unwrap();
            all.extend(pcm);
            at = next;
        }
        all.as_chunks::<2>().0.iter().map(|pair| pair[0]).collect()
    }

    #[test]
    fn a_sound_starts_with_its_moment_and_goes_on_through_the_cuts() {
        let dir = scratch("sounds-cuts");
        let clip = Clip {
            start: SECOND,
            length: 4 * SECOND,
            enter: SECOND,
            exit: SECOND,
            ..lay(&dir, 4 * SECOND, &flat(6 * SECOND, [1000, -500]))
        };
        let open = |clip: &Clip, cut: &Option<Range<i64>>| {
            Added::open(&dir, std::slice::from_ref(clip), &[], &film(cut)).unwrap()
        };
        // Before it, in it, over its start, up to it: only its start follows the film.
        for (cut, start) in [
            (None, 4),
            (Some(0..SECOND), 3),
            (Some(5 * SECOND..6 * SECOND), 4),
            (Some(3 * SECOND..5 * SECOND), 3),
            (Some(2 * SECOND..4 * SECOND), 2),
        ] {
            let added = open(&clip, &cut).unwrap();
            let all = heard(&added, 0..film(&cut).duration(), 4800);
            let at = |tenths: i64| all[sample_at(start * SECOND + tenths * SECOND / 10)];
            assert_eq!([at(0), at(5), at(10), at(29)], [0., 500., 1000., 1000.]);
            assert_eq!(at(35), 500., "{cut:?}");
            assert_eq!(all[sample_at(start * SECOND) - 1], 0.);
            assert_eq!(all[sample_at((start + 4) * SECOND)], 0.);
            // A portion gives what the whole film has there, from any sample.
            for from in [0, start * SECOND + 1, (start + 1) * SECOND - 777] {
                let part = heard(&added, from..from + SECOND, 999);
                let first = sample_at(from);
                assert_eq!(part, all[first..first + part.len()], "{cut:?} {from}");
            }
        }
        // The film ends first: it still goes away little by little.
        let long = Clip {
            at: 8 * SECOND,
            ..clip.clone()
        };
        let all = heard(&open(&long, &None).unwrap(), 0..10 * SECOND, 4800);
        assert_eq!(all[sample_at(9 * SECOND)], 1000.);
        assert_eq!(all[sample_at(95 * SECOND / 10)], 500.);
        // Its moment is in a removed end: nothing is left to start with.
        assert!(open(&long, &Some(7 * SECOND..10 * SECOND)).is_none());
        // Both sides are kept apart, and one that is the same on both weighs half as much.
        let mut pcm = [0.; 2];
        open(&clip, &None)
            .unwrap()
            .mix(sample_at(6 * SECOND), &mut pcm)
            .unwrap();
        assert_eq!(pcm, [1000., -500.]);
        let same = flat(SECOND, [7, 7]);
        assert_eq!(body(&same).len(), 4 + same.len());
        assert_eq!(length(&body(&same)), Some(SECOND));
        // Another sound is being added, and holds the file as `drawings::add` does.
        let adding = File::options()
            .write(true)
            .share_mode(1)
            .open(dir.join(drawings::NAME));
        assert!(open(&clip, &None).is_some());
        drop(adding.unwrap());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_music_goes_down_under_a_passage_and_follows_it_once_a_cut_moves() {
        let dir = scratch("sounds-dip");
        let music = lay(&dir, 0, &flat(10 * SECOND, [1000; 2]));
        // Said from six to seven seconds.
        let dips = [Dip {
            span: 6 * SECOND..7 * SECOND,
            percent: 20,
        }];
        let level = |cut: Option<Range<i64>>, tenths: i64| {
            let clips = std::slice::from_ref(&music);
            let added = Added::open(&dir, clips, &dips, &film(&cut))
                .unwrap()
                .unwrap();
            let at = tenths * SECOND / 10;
            heard(&added, at..at + SECOND / 1000, 48)[0].round()
        };
        let around = [59, 60, 65, 69, 73].map(|at| level(None, at));
        assert_eq!(around, [467., 200., 200., 200., 1000.]);
        assert_eq!([57, 70, 75].map(|at| level(None, at)), [1000., 200., 1000.]);
        // The cut before it moves, then takes a part of it, then all of it.
        assert_eq!(
            [50, 55, 63].map(|at| level(Some(0..SECOND), at)),
            [200., 200., 1000.]
        );
        assert_eq!(
            [40, 45, 53].map(|at| level(Some(0..2 * SECOND), at)),
            [200., 200., 1000.]
        );
        let half = 6 * SECOND..65 * SECOND / 10;
        assert_eq!(
            [62, 68].map(|at| level(Some(half.clone()), at)),
            [200., 1000.]
        );
        assert_eq!(
            [57, 60, 63].map(|at| level(Some(5 * SECOND..8 * SECOND), at)),
            [1000.; 3]
        );

        // A voice does it by itself, and is not lowered.
        let voice = Clip {
            under: Some(30),
            ..lay(&dir, 2 * SECOND, &flat(SECOND, [4000; 2]))
        };
        let clips = [music.clone(), voice];
        let added = Added::open(&dir, &clips, &dips, &film(&None))
            .unwrap()
            .unwrap();
        let all = heard(&added, 0..10 * SECOND, 4800);
        let at = |tenths: i64| all[sample_at(tenths * SECOND / 10)].round();
        assert_eq!([15, 25, 35, 65].map(at), [1000., 4300., 1000., 200.]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_voice_made_cleaner_keeps_its_record_and_takes_nothing_from_a_silence() {
        let dir = scratch("sounds-clean");
        let mut seed = 1_u32;
        // A breath, a word in each second, and a secret from 4.0 to 4.5 s.
        let voice: Vec<_> = (0..sample_at(6 * SECOND))
            .flat_map(|n| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let breath = (f64::from(seed >> 16) / 65_536. - 0.5) * 600.;
                let turn = n as f64 * std::f64::consts::TAU / f64::from(RATE);
                let word = match n / 4800 {
                    40..45 => 20_000. * (turn * 3000.).sin(),
                    at if at % 10 < 5 && at < 40 => {
                        // As rich as a voice.
                        (1..30)
                            .map(|n| (turn * 220. * f64::from(n)).sin())
                            .sum::<f64>()
                            * 300.
                    }
                    _ => 0.,
                };
                [(breath + word) as i16; 2]
            })
            .collect();
        let clip = Clip {
            under: Some(30),
            ..lay(&dir, SECOND, &voice)
        };
        let file = dir.join(drawings::NAME);
        let before = fs::read(&file).unwrap();
        let clean = Added::measure(&dir, &clip, || false).unwrap().unwrap();
        assert!(clean.reduce && clean.valid(), "{clean:?}");
        assert!(Added::measure(&dir, &clip, || true).is_err());
        let cleaned = Clip {
            start: SECOND / 3,
            length: 5 * SECOND,
            clean: Some(Clean {
                percent: 200,
                level: true,
                ..clean
            }),
            ..clip
        };
        let film = film(&None);
        let open = |clip: &Clip, silence: Option<Range<i64>>| {
            let clips = std::slice::from_ref(clip);
            let mut added = Added::open(&dir, clips, &[], &film).unwrap().unwrap();
            let silence = silence.iter();
            added.silence = silence
                .map(|s| sample_at(s.start)..sample_at(s.end))
                .collect();
            added
        };
        let whole = 0..10 * SECOND;
        let new = heard(&open(&cleaned, None), whole.clone(), 4800);
        let raw = Clip {
            clean: None,
            ..cleaned.clone()
        };
        let old = heard(&open(&raw, None), whole.clone(), 4800);
        let loudest = |all: &[f32], from: i64, to: i64| {
            let part = &all[sample_at(from * SECOND / 100)..sample_at(to * SECOND / 100)];
            part.iter().fold(0_f32, |most, x| most.max(x.abs()))
        };
        // The clip shows its record 2/3 s later: the words of 1.0 s are at 1.67 s, the breath after them at 2.17 s.
        let (breath, word) = ((225, 260), (175, 210));
        assert!(loudest(&new, breath.0, breath.1) < loudest(&old, breath.0, breath.1) * 0.6);
        let gain = loudest(&new, word.0, word.1) / loudest(&old, word.0, word.1);
        assert!((1.7..2.1).contains(&gain), "{gain}");
        // The same by parts of any size, and from any sample.
        for (from, part) in [(0, 999), (SECOND + 4321, 480), (2 * SECOND - 77, 20_000)] {
            let part = heard(&open(&cleaned, None), from..from + SECOND / 2, part);
            let first = sample_at(from);
            assert_eq!(part, new[first..first + part.len()], "{from}");
        }
        // The secret shows from 4.67 to 5.17 s. A silence over it leaves nothing of it beside it either.
        let hidden = 466 * SECOND / 100..517 * SECOND / 100;
        let hushed = heard(&open(&cleaned, Some(hidden)), whole, 4800);
        assert!(loudest(&new, 458, 466) > 1000.);
        assert!(loudest(&hushed, 458, 466) < 300. && loudest(&hushed, 517, 525) < 300.);
        assert_eq!(fs::read(&file).unwrap(), before);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_sound_keeps_its_moment_until_it_is_moved() {
        let sound = "a".repeat(64);
        let clip = Clip {
            at: 0,
            sound,
            total: 60 * SECOND,
            start: 0,
            length: 60 * SECOND,
            percent: 50,
            enter: 0,
            exit: 0,
            under: None,
            clean: None,
        };
        let mut project = edit();
        project.cuts.clear();
        let mut editor = Editor::new(&project);
        let change = |index, at, clip: &Clip| Change::Sound {
            index,
            at,
            clip: clip.clone(),
        };
        project = editor
            .apply(&project, change(None, 6 * SECOND, &clip))
            .unwrap();
        project = editor
            .apply(&project, Change::Remove(5 * SECOND..8 * SECOND))
            .unwrap();
        let shown = |editor: &Editor, project: &Project| {
            let view = serde_json::to_value(editor.view(project).unwrap()).unwrap();
            let [range, _, moved] = &view["sounds"][0].as_array().unwrap()[..] else {
                panic!()
            };
            (range["start"].as_i64(), moved.as_i64().unwrap())
        };
        // At the join, two seconds of the source later.
        assert_eq!(shown(&editor, &project), (Some(5 * SECOND), 2 * SECOND));
        // Another setting leaves it there; the cut gone, it is back where it was.
        let louder = Clip {
            percent: 80,
            // Fades that don't fit shrink together.
            enter: 60 * SECOND,
            exit: 60 * SECOND,
            ..clip.clone()
        };
        project = editor
            .apply(&project, change(Some(0), 5 * SECOND, &louder))
            .unwrap();
        assert_eq!(project.sounds[0].at, 6 * SECOND);
        assert_eq!(
            (project.sounds[0].enter, project.sounds[0].exit),
            (30 * SECOND, 30 * SECOND)
        );
        let restore = Change::Restore {
            index: 0,
            left: true,
            ticks: 3 * SECOND,
        };
        project = editor.apply(&project, restore).unwrap();
        assert_eq!(shown(&editor, &project), (Some(6 * SECOND), 0));
        project = editor
            .apply(&project, change(Some(0), SECOND, &clip))
            .unwrap();
        assert_eq!(project.sounds[0].at, SECOND);
        // Past the end of the film, or nowhere in its sound.
        let end = 30 * SECOND;
        assert!(editor.apply(&project, change(None, end, &clip)).is_err());
        project = editor.apply(&project, Change::RemoveSound(0)).unwrap();
        assert!(project.sounds.is_empty() && editor.records().count() > 0);
        project = editor.apply(&project, Change::Undo).unwrap();
        assert_eq!(project.sounds.len(), 1);
    }

    #[test]
    fn a_descriptor_with_impossible_sounds_is_refused() {
        let good = serde_json::json!({
            "at": 5, "sound": "a".repeat(64), "total": 100, "start": 10, "length": 90,
            "percent": 100, "enter": 45, "exit": 45, "under": 30
        });
        let read = |sounds: Vec<serde_json::Value>, dips: serde_json::Value| {
            let mut project = serde_json::to_value(edit()).unwrap();
            project["sounds"] = sounds.into();
            project["dips"] = dips;
            let project: Project = serde_json::from_value(project).map_err(text)?;
            project.timeline().map(|_| project)
        };
        let dip = |start: i64, end: i64, percent: u16| serde_json::json!([{ "span": { "start": start, "end": end }, "percent": percent }]);
        let none = || serde_json::json!([]);
        assert!(read(vec![good.clone(); MAX], dip(0, 9, 100)).is_ok());
        assert!(read(vec![good.clone(); MAX + 1], none()).is_err());
        for (key, value) in [
            ("at", (-1).into()),
            ("at", (30 * SECOND).into()),
            ("sound", "../source".into()),
            ("total", 0.into()),
            ("total", i64::MAX.into()),
            ("start", (-1).into()),
            ("start", i64::MAX.into()),
            ("length", 0.into()),
            ("length", 91.into()),
            ("length", i64::MIN.into()),
            ("percent", 201.into()),
            ("enter", (-1).into()),
            ("enter", 46.into()),
            ("exit", i64::MAX.into()),
            ("under", 101.into()),
            ("path", "other.wav".into()),
        ] {
            let mut bad: serde_json::Value = good.clone();
            bad[key] = value;
            assert!(read(vec![bad.clone()], none()).is_err(), "{bad}");
        }
        for bad in [
            dip(-1, 5, 0),
            dip(5, 5, 0),
            dip(0, i64::MAX, 0),
            dip(0, 5, 101),
        ] {
            assert!(read(vec![], bad).is_err());
        }
        // One written before they were known reads as it is, and stays the same.
        let old = serde_json::to_string(&edit()).unwrap();
        assert!(!old.contains("sounds") && !old.contains("dips"));
    }

    #[test]
    fn a_missing_or_damaged_sound_never_costs_the_film() {
        let dir = scratch("sounds-lost");
        let mut project = fixture(&dir);
        let long = lay(&dir, 5, &flat(SECOND, [9, 8]));
        let lied = Clip {
            total: long.total - 1,
            length: long.length - 1,
            ..long.clone()
        };
        project.sounds = vec![long.clone()];
        Slot::Saved.save(&dir, &project).unwrap();
        assert_eq!(Slot::Saved.open(&dir).unwrap(), project);
        // One that is not as long as it says is refused, even beside one that is right.
        project.sounds.push(lied);
        project.revision += 1;
        assert!(Slot::Saved.save(&dir, &project).is_err());
        assert!(drawings::salvage(&dir, &mut project, true).unwrap());
        assert_eq!(project.sounds, [long]);
        // A record that is not a sound is none.
        let bytes = fs::read(dir.join(drawings::NAME)).unwrap();
        for damage in ["cut", "changed", "gone"] {
            let mut bad = bytes.clone();
            match damage {
                "cut" => bad.truncate(bytes.len() - 1),
                "changed" => bad[1000] ^= 1,
                _ => bad.clear(),
            }
            fs::write(dir.join(drawings::NAME), bad).unwrap();
            assert!(Slot::Saved.open(&dir).is_err(), "{damage}");
            let mut left = project.clone();
            assert!(drawings::salvage(&dir, &mut left, true).unwrap());
            assert!(left.sounds.is_empty(), "{damage}");
        }
        for bad in [
            &b"PCM\x03\0\0"[..],
            b"PCM\x02\0\0",
            b"PCM\x01",
            b"PCM\x01\0",
        ] {
            assert!(drawings::add(&dir, bad, (320, 180)).is_err(), "{bad:?}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let size = 2 * samples.len() as u32;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + size).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        wav.extend(channels.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * u32::from(channels) * 2).to_le_bytes());
        wav.extend((channels * 2).to_le_bytes());
        wav.extend(b"\x10\0data");
        wav.extend(size.to_le_bytes());
        wav.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        wav
    }

    #[test]
    fn a_file_of_any_rate_comes_in_whole_and_what_is_none_is_refused() {
        let dir = scratch("sounds-files");
        let path = dir.join("voice.wav");
        let tone = |rate: u32, hz: f64, count: u32| -> Vec<i16> {
            let turn = hz * std::f64::consts::TAU / f64::from(rate);
            let wave = (0..count).map(|n| ((f64::from(n) * turn).sin() * 8000.) as i16);
            wave.collect()
        };
        for (rate, channels) in [(48_000, 2), (44_100, 1), (22_050, 2), (96_000, 1)] {
            let mono = tone(rate, 440., rate);
            let all: Vec<_> = mono
                .iter()
                .flat_map(|n| std::iter::repeat_n(*n, channels.into()))
                .collect();
            fs::write(&path, wav(rate, channels, &all)).unwrap();
            let pcm = media::whole_sound(&path, 2 * SECOND).unwrap();
            let length = pcm.len() as f64 / 96_000.;
            assert!((length - 1.).abs() < 0.002, "{rate} Hz: {length} s");
            let own = media::tests::tone_strength(&pcm, 440.);
            let whole = 8000. * f64::from(RATE) / 2.;
            assert!((own / whole - 1.).abs() < 0.05, "{rate} Hz: {own}");
        }
        assert_eq!(
            media::whole_sound(&path, SECOND / 2).unwrap_err(),
            "sound too long"
        );
        let playlist = b"#EXTM3U\nhttp://127.0.0.1:9/a.mp3\n".to_vec();
        for bad in [Vec::new(), playlist, wav(48_000, 2, &[]), b"RIFF".to_vec()] {
            fs::write(&path, bad).unwrap();
            assert!(media::whole_sound(&path, SECOND).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
