//! Passages where nobody speaks or acts: waits proposed to play faster, whose picture hardly changes, and shorter
//! silences proposed to leave the film, whose picture doesn't change at all: such a cut is not seen, and shows nothing
//! less. A search reads the whole take, so it only runs when asked. The project keeps what it found and nobody refused.
use super::gestures::Motion;
use super::*;
use crate::media::{merge_spans, SECOND};

pub(super) const MAX: usize = 1000;

/// What a search looks for.
pub(crate) struct Sought {
    /// Shorter ones gain too little to be worth a change.
    least: i64,
    /// What stays around a sound.
    breath: i64,
    /// How large two pictures are compared, and how many pixels there are for each one that can change.
    width: u32,
    still: usize,
    /// It leaves the film: its pictures are compared with its first one, for what comes little by little, what stays
    /// around it needs a picture of its own, and someone must speak somewhere.
    leaves: bool,
}

/// More changes than a progress bar or a line that comes when something happens.
pub(crate) const WAIT: Sought = Sought {
    least: 3 * SECOND,
    breath: MARGIN,
    width: 320,
    still: 50,
    leaves: false,
};
/// Two or three letters that are typed change more, a caret that blinks less.
pub(crate) const PAUSE: Sought = Sought {
    least: SECOND * 6 / 10,
    breath: SECOND * 3 / 10,
    width: 640,
    still: 8_000,
    leaves: true,
};
/// What stays at its own speed around all that happens.
const MARGIN: i64 = SECOND / 2;
/// How long a wait should last in the film, up to `FASTEST` percent.
const WANTED: i64 = 2 * SECOND;
const FASTEST: i64 = 800;
/// How much of the source it takes to reach that speed, and to come back.
const RAMP: i64 = SECOND;
/// A hand that rests on the mouse can move it by that much, in pixels of the film.
const STILL: f64 = 8.;
/// How often two pictures are compared.
const STEP: i64 = SECOND / 5;

type Spans = Vec<Range<i64>>;

/// What `holes` leave of `spans`, themselves in order and apart, when it is long enough.
fn without(spans: &[Range<i64>], mut holes: Spans, least: i64) -> Spans {
    holes.retain(|hole| !hole.is_empty());
    merge_spans(&mut holes);
    let mut left = Vec::new();
    for span in spans {
        let mut at = span.start;
        let first = holes.partition_point(|hole| hole.end <= at);
        for hole in holes.iter().skip(first) {
            if hole.start >= span.end {
                break;
            }
            left.push(at..hole.start);
            at = hole.end;
        }
        left.push(at..span.end);
    }
    left.retain(|span| span.end - span.start >= least);
    left
}

fn around(span: Range<i64>) -> Range<i64> {
    span.start - MARGIN..span.end + MARGIN
}

/// When the pointer moves, a button is held, or it comes or goes.
fn gestures(folder: &Path, busy: &mut Spans) -> Result<(), String> {
    let mut rows = pointer::rows(folder)?;
    let (mut rest, mut before, mut held) = (None::<[f64; 2]>, 0, false);
    while let Some(event) = rows()? {
        let at = event.0;
        let place = pointer::point(&event);
        let moved = match (rest, place) {
            (Some([x, y]), Some(now)) => (now[0] - x).hypot(now[1] - y) > STILL,
            (rest, now) => rest.is_some() != now.is_some(),
        };
        let motion = event.1.map(|(.., motion)| motion);
        let pressed = !matches!(motion, None | Some(Motion::Move));
        if held || moved || pressed {
            let span = around(if held { before } else { at }..at);
            // Thousands of rows make one gesture.
            match busy.last_mut().filter(|last| last.end >= span.start) {
                Some(last) => last.end = last.end.max(span.end),
                None => busy.push(span),
            }
        }
        if moved || pressed {
            rest = place;
        }
        held = match motion {
            Some(Motion::Down(_)) => true,
            Some(Motion::Move) => held,
            _ => false,
        };
        before = at;
    }
    Ok(())
}

/// From which peak a tenth of a second is heard, over the breath of its track: in doubt, it is speech. A track that is
/// never quiet is heard all along.
fn audible(peaks: &[(i64, u8)]) -> u8 {
    let mut levels: Vec<_> = peaks.iter().map(|(_, peak)| *peak).collect();
    levels.sort_unstable();
    let breath = levels.get(levels.len() / 10).copied().unwrap_or(0);
    breath.saturating_mul(2).saturating_add(2).clamp(3, 8)
}

/// When a track the film keeps is heard, whatever its level, with `breath` around.
fn sounds(
    source: &Path,
    project: &Project,
    breath: i64,
    busy: &mut Spans,
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    let whole = Timeline::new(project.duration, &[], &[]).ok_or("empty film")?;
    let trial = media::ProjectTrial {
        shifts: project
            .audio
            .iter()
            .map(|t| (t.stream, t.shift_ms))
            .collect(),
        // Without its noise, the pauses of a voice are quiet.
        cleans: project
            .audio
            .iter()
            .filter_map(|t| {
                let clean = t.clean.clone()?;
                let level = false;
                Some((t.stream, Clean { level, ..clean }))
            })
            .collect(),
        ..Default::default()
    };
    for track in project.audio.iter().filter(|track| track.percent > 0) {
        let alone = |other: &Track| media::TrackLevel {
            stream: other.stream,
            percent: if other.stream == track.stream { 100 } else { 0 },
        };
        let levels: Vec<_> = project.audio.iter().map(alone).collect();
        let mut peaks = Vec::new();
        let mut start = 0;
        while start < project.duration {
            let end = (start + 512 * SECOND / 10).min(project.duration);
            let part = trial.peaks(source, &whole, &levels, start..end, cancelled)?;
            let slot = |n: usize| start + (end - start) * n as i64 / part.len() as i64;
            peaks.extend(part.iter().enumerate().map(|(n, peak)| (slot(n), *peak)));
            start = end;
        }
        let audible = audible(&peaks);
        let heard = peaks.iter().filter(|(_, peak)| *peak >= audible);
        busy.extend(heard.map(|(at, _)| at - breath..at + SECOND / 10 + breath));
    }
    Ok(())
}

/// When the picture changes too much in `span`.
fn pictures(
    frames: &mut media::Frames,
    span: &Range<i64>,
    sought: &Sought,
    busy: &mut Spans,
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    // From the picture the decoder starts with: the first one of the span can be new.
    frames.seek((span.start - 1).max(0))?;
    let mut last: Option<(i64, Vec<u8>)> = None;
    let mut from = 0;
    while let Some((at, picture)) = frames.next_bgra(from)? {
        if cancelled() {
            return Err("cancelled".into());
        }
        if at >= span.end {
            break;
        }
        if let Some((before, known)) = &mut last {
            let pairs = known
                .as_chunks::<4>()
                .0
                .iter()
                .zip(picture.as_chunks::<4>().0);
            let far = |(a, b): &(&[u8; 4], &[u8; 4])| (0..3).any(|n| a[n].abs_diff(b[n]) > 24);
            if pairs.filter(far).count() * sought.still > picture.len() / 4 {
                // It is new now, or one of those passed over since. A picture that only stayed longer did nothing.
                busy.push(around(*before..from));
                busy.push(around(at..at));
            } else if sought.leaves {
                *before = at;
                from = at + STEP;
                continue;
            }
        }
        last = Some((at, picture));
        from = at + STEP;
    }
    Ok(())
}

/// Those that leave a picture in all that stays around them. A video can hold one for a long time, and a cut never shows
/// what comes before it again.
fn apart(frames: &mut media::Frames, found: Spans, duration: i64) -> Result<Spans, String> {
    let mut shows = |from: i64, to: i64| -> Result<bool, String> {
        if from == to {
            return Ok(true);
        }
        frames.seek((from - 1).max(0))?;
        Ok(frames.next_bgra(from)?.is_some_and(|(at, _)| at < to))
    };
    let mut kept = Spans::new();
    for span in found {
        if shows(kept.last().map_or(0, |last| last.end), span.start)? {
            kept.push(span);
        }
    }
    while let Some(last) = kept.last() {
        if shows(last.end, duration)? {
            break;
        }
        kept.pop();
    }
    Ok(kept)
}

/// Every wait or silence of the take, on its own clock.
pub(crate) fn find(
    source: &Path,
    project: &Project,
    sought: &Sought,
    cancelled: impl Fn() -> bool,
) -> Result<Spans, String> {
    let whole = 0..project.duration;
    let whole = std::slice::from_ref(&whole);
    let mut busy = Vec::new();
    if project.gestures.is_some() {
        gestures(source.parent().ok_or("missing project")?, &mut busy)?;
    }
    let acts = busy.len();
    sounds(source, project, sought.breath, &mut busy, &cancelled)?;
    // Where nobody ever speaks, a film is made of silence.
    if sought.leaves && busy.len() == acts {
        return Ok(Vec::new());
    }
    // Only what is still a wait is worth decoding.
    let left = without(whole, busy, sought.least);
    let mut frames = media::Frames::decode(source, Some(sought.width), true)?;
    let mut changes = Vec::new();
    for span in &left {
        pictures(&mut frames, span, sought, &mut changes, &cancelled)?;
    }
    let mut found = without(&left, changes, sought.least);
    if sought.leaves {
        found = apart(&mut frames, found, project.duration)?;
    }
    found.truncate(MAX);
    Ok(found)
}

pub(super) fn valid(waits: &[Range<i64>], duration: i64) -> bool {
    waits.len() <= MAX
        && waits
            .iter()
            .all(|wait| wait.start >= 0 && !wait.is_empty() && wait.end <= duration)
        && waits.windows(2).all(|pair| pair[0].end <= pair[1].start)
}

/// A wait to accept or refuse.
pub(super) struct Suggestion {
    /// Where it shows now, on the edited clock.
    pub shown: Range<i64>,
    pub speed: Speed,
    /// How much shorter the film gets.
    pub saved: i64,
}

/// What stays as it is in the film. A drawing is there to be read and a mark to be seen; a zoom keeps its movements. An
/// added voice speaks of what it is heard over, when music only fills.
fn taken(project: &Project, timeline: &Timeline) -> Spans {
    let mut holes: Spans = project.speeds.iter().map(|s| s.span.clone()).collect();
    if !project.drawings_hidden {
        holes.extend(project.drawings.iter().map(|d| d.span.clone()));
    }
    let voices = project.sounds.iter();
    let voices = voices.filter(|clip| clip.under.is_some() && clip.percent > 0);
    holes.extend(voices.filter_map(|clip| timeline.covered(&clip.shown(timeline)?)));
    holes.extend(project.marks.iter().map(|&at| around(at..at)));
    holes.extend(project.zooms.iter().flat_map(|zoom| {
        let Range { start, end } = zoom.span;
        [start..start + zoom.enter, end - zoom.exit..end]
    }));
    holes
}

/// The silences of the film as it is now, in the source, none of them cut yet.
pub(super) fn silences(project: &Project, timeline: &Timeline) -> Spans {
    let mut holes = taken(project, timeline);
    holes.extend(project.cuts.iter().cloned());
    // A music placed over the last silence would leave the film with it: the end stays.
    let ends = |span: &&Range<i64>| timeline.reached(span.end) == timeline.duration();
    let end = project.pauses.iter().rfind(ends);
    let last = |clip: &sounds::Clip| end.filter(|span| span.contains(&clip.at));
    let ended = project.sounds.iter();
    holes.extend(ended.filter_map(|clip| Some(clip.at - MARGIN..last(clip)?.end)));
    let made = without(&project.pauses, holes, PAUSE.least);
    let mut cuts = [made.as_slice(), &project.cuts].concat();
    cuts.sort_by_key(|cut| cut.start);
    // What was said can have been cut since: something must stay.
    let film = Timeline::new(project.duration, &cuts, &project.speeds);
    film.map_or(Vec::new(), |_| made)
}

/// The waits of the film as it is now.
pub(super) fn propose(project: &Project, timeline: &Timeline) -> Vec<Suggestion> {
    let alone = |speeds: &[Speed]| {
        Timeline::new(project.duration, &project.cuts, speeds).map(|film| film.duration())
    };
    let before = alone(&[]);
    let made = without(&project.waits, taken(project, timeline), WAIT.least)
        .into_iter()
        .filter_map(|span| {
            let shown = timeline.shown(&span)?;
            let length = shown.end - shown.start;
            if length < WAIT.least {
                return None;
            }
            let percent = (length * 100 / WANTED).clamp(200, FASTEST) / 50 * 50;
            let speed = Speed {
                span: timeline.covered(&shown)?,
                percent: percent as u16,
                muted: false,
                enter: RAMP,
                exit: RAMP,
            };
            let saved = before? - alone(std::slice::from_ref(&speed))?;
            Some(Suggestion {
                shown,
                speed,
                saved,
            })
        });
    made.collect()
}

/// The waits left once these are refused.
pub(super) fn refuse(waits: &[Range<i64>], refused: &[Suggestion]) -> Spans {
    let refused = refused.iter().map(|s| s.speed.span.clone());
    without(waits, refused.collect(), WAIT.least)
}

/// The silences left once these are refused.
pub(super) fn leave(pauses: &[Range<i64>], refused: Spans) -> Spans {
    without(pauses, refused, PAUSE.least)
}

#[cfg(test)]
mod tests {
    use super::gestures::{Button::Left, Event, Shape::Arrow, NAME};
    use super::*;
    use crate::video_project::editing::{Change, Editor};
    use crate::video_project::tests::{edit, scratch};

    fn seconds(spans: &[(i64, i64)]) -> Spans {
        spans.iter().map(|(a, b)| a * SECOND..b * SECOND).collect()
    }

    fn film(waits: &[(i64, i64)]) -> Project {
        Project {
            cuts: Vec::new(),
            waits: seconds(waits),
            ..edit()
        }
    }

    /// In tenths of a second.
    fn journal(folder: &Path, events: &[(i64, u32, Option<Motion>)]) {
        let mut file = File::create_new(folder.join(NAME)).unwrap();
        for (at, x, motion) in events {
            let event = motion.map(|motion| (*x, 50, Arrow, motion));
            Event(at * SECOND / 10, event).append(&mut file).unwrap();
        }
    }

    #[test]
    fn a_hand_at_rest_waits_and_one_that_acts_does_not() {
        let folder = scratch("waits-hand");
        use Motion::*;
        let shakes = (10..90).map(|n| (n, 100 + n as u32 % 5, Some(Move)));
        let mut events: Vec<_> = shakes.collect();
        events.extend([
            (90, 100, Some(Down(Left))), // Held without a move.
            (140, 100, Some(Up(Left))),
            (200, 109, Some(Move)),
            (250, 0, None),
            (290, 109, Some(Move)),
        ]);
        journal(&folder, &events);
        let mut busy = Vec::new();
        gestures(&folder, &mut busy).unwrap();
        let tenths: Vec<_> = without(&seconds(&[(0, 30)]), busy, WAIT.least)
            .iter()
            .map(|span| [span.start, span.end].map(|at| at * 10 / SECOND))
            .collect();
        assert_eq!(tenths, [[15, 85], [145, 195], [205, 245], [255, 285]]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_faint_voice_is_heard_over_the_breath_of_its_track() {
        let track = |levels: &[u8]| -> Vec<_> { levels.iter().map(|peak| (0, *peak)).collect() };
        let heard = |levels: &[u8]| {
            let least = audible(&track(levels));
            levels.iter().filter(|peak| **peak >= least).count()
        };
        // Digital silence, then a breath: the voice alone.
        assert_eq!(heard(&[0, 0, 0, 0, 0, 3, 9]), 2);
        assert_eq!(heard(&[1, 2, 2, 1, 3, 2, 7, 12]), 2);
        // Music, or a voice that never stops: all of it, however loud.
        assert_eq!(heard(&[40, 60, 45, 50, 41]), 5);
        assert_eq!(heard(&[8, 9, 8, 10]), 4);
        assert_eq!(heard(&[0; 9]), 0);
    }

    #[test]
    fn only_what_waits_in_the_film_is_proposed_and_a_refusal_lasts() {
        let mut project = film(&[(2, 6), (8, 28)]);
        project.audio = vec![Track {
            stream: 1,
            role: Role::Microphone,
            percent: 0,
            shift_ms: 0,
            clean: None,
        }];
        let shown = |project: &Project| -> Vec<_> {
            let project: Project =
                serde_json::from_slice(&serde_json::to_vec(project).unwrap()).unwrap();
            let made = propose(&project, &project.timeline().unwrap());
            let tenths = |at: i64| at * 10 / SECOND;
            made.iter()
                .map(|s| (tenths(s.shown.start), tenths(s.shown.end), s.speed.percent))
                .collect()
        };
        assert_eq!(shown(&project), [(20, 60, 200), (80, 280, 800)]);
        // The time said is the time won, ramps included.
        let mut editor = Editor::new(&project);
        let won: i64 = propose(&project, &project.timeline().unwrap())
            .iter()
            .map(|s| s.saved)
            .sum();
        let quick = editor.apply(&project, Change::AcceptWaits).unwrap();
        assert_eq!(quick.speeds.len(), 2);
        assert_eq!(quick.timeline().unwrap().duration(), 30 * SECOND - won);
        assert_eq!(shown(&quick), []);
        // One deleted comes back as a proposal. One refused never does.
        let back = editor.apply(&quick, Change::RemoveSpeed(0)).unwrap();
        assert_eq!(shown(&back).len(), 1);
        let back = editor.apply(&back, Change::Undo).unwrap();
        let back = editor.apply(&back, Change::Undo).unwrap();
        assert_eq!(shown(&back).len(), 2);
        let less = editor.apply(&back, Change::RefuseWait(Some(0))).unwrap();
        assert_eq!(shown(&less), [(80, 280, 800)]);
        assert!(editor
            .clone()
            .apply(&less, Change::RefuseWait(Some(1)))
            .is_err());
        let none = editor.apply(&less, Change::RefuseWait(None)).unwrap();
        assert_eq!((shown(&none), none.waits.len()), (vec![], 0));
        assert!(editor.clone().apply(&none, Change::AcceptWaits).is_err());

        // A track heard again, or moved, can speak there.
        for change in [
            Change::Level {
                stream: 1,
                percent: 80,
            },
            Change::Shift { stream: 1, ms: 5 },
        ] {
            let project = Project {
                silence: Vec::new(),
                ..project.clone()
            };
            let heard = Editor::new(&project).apply(&project, change).unwrap();
            assert_eq!(heard.waits, []);
        }

        // A cut, a mark, a drawing to read, the movements of a zoom and another speed stay as they are.
        let one = || film(&[(8, 28)]);
        let cut = Project {
            cuts: seconds(&[(9, 25)]),
            ..one()
        };
        assert_eq!(shown(&cut), [(80, 120, 200)]);
        // Too short once cut.
        let cut = Project {
            cuts: seconds(&[(9, 27)]),
            ..one()
        };
        assert_eq!(shown(&cut), []);
        let marked = Project {
            marks: vec![12 * SECOND],
            ..one()
        };
        assert_eq!(shown(&marked), [(80, 115, 200), (125, 280, 750)]);
        let zoomed = Project {
            zooms: vec![Zoom {
                span: 5 * SECOND..20 * SECOND,
                center: [160., 90.],
                factor: 2.,
                enter: SECOND,
                exit: 2 * SECOND,
                smooth: true,
                follow: None,
            }],
            ..one()
        };
        assert_eq!(shown(&zoomed), [(80, 180, 500), (200, 280, 400)]);
        let mut drawn = Project {
            drawings: vec![drawings::Drawing {
                span: 9 * SECOND..27 * SECOND,
                picture: "0".repeat(64),
                enter: 0,
                exit: 0,
            }],
            ..one()
        };
        let made = |project: &Project| propose(project, &project.timeline().unwrap()).len();
        assert_eq!(made(&drawn), 0);
        drawn.drawings_hidden = true;
        assert_eq!(made(&drawn), 1);
        // An added voice speaks from 12 to 17 seconds. Music, or a voice that is not heard, leaves the wait whole.
        let spoken = |under, percent| Project {
            sounds: vec![sounds::Clip {
                at: 12 * SECOND,
                sound: "0".repeat(64),
                total: 5 * SECOND,
                start: 0,
                length: 5 * SECOND,
                percent,
                enter: 0,
                exit: 0,
                under,
                clean: None,
            }],
            ..one()
        };
        assert_eq!(
            shown(&spoken(Some(30), 100)),
            [(80, 120, 200), (170, 280, 550)]
        );
        assert_eq!(shown(&spoken(None, 100)).len(), 1);
        assert_eq!(shown(&spoken(Some(30), 0)).len(), 1);
    }

    #[test]
    fn a_silence_leaves_the_film_alone_or_with_the_others_and_each_comes_back() {
        let mut project = film(&[]);
        project.pauses = seconds(&[(0, 2), (8, 12), (20, 21), (25, 30)]);
        let tenths = |spans: &[Range<i64>]| -> Vec<_> {
            let tenths = |at: i64| at * 10 / SECOND;
            spans
                .iter()
                .map(|s| (tenths(s.start), tenths(s.end)))
                .collect()
        };
        let shown = |project: &Project| tenths(&silences(project, &project.timeline().unwrap()));
        let all = [(0, 20), (80, 120), (200, 210), (250, 300)];
        assert_eq!(shown(&project), all);
        let mut editor = Editor::new(&project);
        // One refused stays in the film, whatever happens to the others.
        let less = editor.apply(&project, Change::RefusePause(Some(2)));
        let less = less.unwrap();
        assert_eq!(shown(&less), [all[0], all[1], all[3]]);
        let one = editor.apply(&less, Change::AcceptPauses(Some(1))).unwrap();
        assert_eq!(tenths(&one.cuts), [(80, 120)]);
        assert_eq!(shown(&one), [all[0], all[3]]);
        let none = editor.apply(&one, Change::AcceptPauses(None)).unwrap();
        assert_eq!(tenths(&none.cuts), [all[0], all[1], all[3]]);
        assert_eq!(none.timeline().unwrap().duration(), 19 * SECOND);
        assert!(shown(&none).is_empty());
        for refused in [
            Change::AcceptPauses(None),
            Change::RefusePause(None),
            Change::AcceptPauses(Some(9)),
        ] {
            assert!(editor.clone().apply(&none, refused).is_err());
        }
        // Each one is a cut of its own.
        let back = Change::Restore {
            index: 1,
            left: true,
            ticks: 4 * SECOND,
        };
        let back = editor.apply(&none, back).unwrap();
        assert_eq!(tenths(&back.cuts), [all[0], all[3]]);
        assert_eq!(shown(&back), [all[1]]);
        let gone = editor.apply(&back, Change::RefusePause(None)).unwrap();
        assert!(shown(&gone).is_empty());

        // Across a cut, on both sides of a mark, under a speed.
        let useful = Project {
            cuts: seconds(&[(9, 10)]),
            marks: vec![27 * SECOND],
            speeds: vec![Speed {
                span: 0..SECOND * 3 / 2,
                percent: 200,
                muted: false,
                enter: 0,
                exit: 0,
            }],
            ..project.clone()
        };
        let left = [(80, 90), (100, 120), (200, 210), (250, 265), (275, 300)];
        assert_eq!(shown(&useful), left);
        // All that was said is cut: the film can't lose the rest too.
        project.cuts = seconds(&[(2, 8), (12, 20), (21, 25)]);
        assert!(shown(&project).is_empty());
        // A music that ends the film stays, with the pictures it plays over. Elsewhere, it starts at the join.
        let mut closed = film(&[]);
        closed.pauses = seconds(&[(8, 12), (22, 30)]);
        let music = |at| sounds::Clip {
            at: at * SECOND,
            sound: "0".repeat(64),
            total: 9 * SECOND,
            start: 0,
            length: 9 * SECOND,
            percent: 100,
            enter: 0,
            exit: 0,
            under: None,
            clean: None,
        };
        closed.sounds = vec![music(10), music(25)];
        assert_eq!(shown(&closed), [(80, 120), (220, 245)]);
        // A track heard again can speak there.
        let mut muted = film(&[]);
        muted.pauses = seconds(&[(8, 12)]);
        muted.audio = vec![Track {
            stream: 1,
            role: Role::Microphone,
            percent: 0,
            shift_ms: 0,
            clean: None,
        }];
        let level = Change::Level {
            stream: 1,
            percent: 80,
        };
        let louder = Editor::new(&muted).apply(&muted, level).unwrap();
        assert_eq!(louder.pauses, []);
    }

    #[test]
    fn forged_waits_are_refused() {
        for (waits, fine) in [
            (vec![(0, 5), (5, 30)], true),
            (vec![(-1, 5)], false),
            (vec![(5, 5)], false),
            (vec![(6, 5)], false),
            (vec![(0, 31)], false),
            (vec![(10, 20), (0, 5)], false),
            (vec![(0, 10), (9, 20)], false),
        ] {
            assert_eq!(film(&waits).timeline().is_ok(), fine, "{waits:?}");
            let mut silent = film(&[]);
            silent.pauses = seconds(&waits);
            assert_eq!(silent.timeline().is_ok(), fine, "{waits:?}");
        }
        let mut many = film(&[]);
        assert!(!serde_json::to_string(&many).unwrap().contains("waits"));
        many.waits = (0..=MAX as i64).map(|n| n * 2..n * 2 + 1).collect();
        let many = serde_json::to_vec(&many).unwrap();
        assert!(serde_json::from_slice::<Project>(&many).is_err());
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_wait_holds_no_word_no_gesture_and_no_new_picture() {
        let folder = scratch("waits");
        let path = folder.join(SOURCE);
        let size = (320, 180);
        let rate = crate::media::RATE as usize;
        let bpp = crate::media::SCREEN_BPP;
        let mut writer =
            crate::media::Writer::open(&path, size, size, 10, &[2, 2], bpp, true).unwrap();
        let mut seed = 1_u32;
        for tenth in 0..400 {
            // Another page from 13 to 14 s, and a small wheel that turns all along.
            let grey = if (130..140).contains(&tenth) {
                (tenth - 130) as u8 * 20
            } else {
                200
            };
            let mut picture = vec![grey; 320 * 180 * 4];
            let left = 20 + 10 * (tenth as usize % 4);
            for row in 80..96 {
                picture[(row * 320 + left) * 4..(row * 320 + left + 16) * 4].fill(0);
            }
            writer.video(&picture, tenth * SECOND / 10).unwrap();
            // A faint voice over a breath until 5 s, then the breath. The PC plays from 28 to 34 s.
            let mut noise = |loud: f64| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (f64::from(seed >> 16) / 65_536. - 0.5) * 2. * loud
            };
            let at = |n: usize| (tenth as usize * rate / 10 + n) as f64 / rate as f64;
            let wave = |n: usize, hertz: f64| (at(n) * hertz * std::f64::consts::TAU).sin();
            let voice = if tenth < 50 { 1300. } else { 0. };
            let mic: Vec<_> = (0..rate / 10)
                .flat_map(|n| [(noise(150.) + voice * wave(n, 180.)) as i16; 2])
                .collect();
            let music = if (280..340).contains(&tenth) {
                6000.
            } else {
                0.
            };
            let system: Vec<_> = (0..rate / 10)
                .flat_map(|n| [(music * wave(n, 440.)) as i16; 2])
                .collect();
            writer.audio(0, &mic, tenth * SECOND / 10).unwrap();
            writer.audio(1, &system, tenth * SECOND / 10).unwrap();
        }
        writer.finish().unwrap();
        // A click at 20 s, then a hand that trembles.
        let mut events = vec![
            (0, 100, Some(Motion::Move)),
            (200, 100, Some(Motion::Down(Left))),
        ];
        events.push((201, 100, Some(Motion::Up(Left))));
        events.extend((202..400).map(|n| (n, 100 + n as u32 % 4, Some(Motion::Move))));
        journal(&folder, &events);
        let levels = crate::retouch::project_levels(&path).unwrap();
        // The file lists the last track written first.
        let [mic, system] = [1, 0].map(|n| levels[n].stream);
        let track = |stream, percent, shift_ms| Track {
            stream,
            role: Role::Unlabeled,
            percent,
            shift_ms,
            clean: None,
        };
        let mut project = film(&[]);
        project.duration = 40 * SECOND;
        project.gestures = Some([0; 32]);
        project.audio = vec![track(mic, 100, 0), track(system, 100, 0)];
        let found = |project: &Project| -> Vec<_> {
            let spans = find(&path, project, &WAIT, || false).unwrap();
            let tenths = |at: i64| (at as f64 * 10. / SECOND as f64).round() as i64;
            spans
                .iter()
                .map(|span| (tenths(span.start), tenths(span.end)))
                .collect()
        };
        // Within two tenths, never on the side of what happens.
        let near = |project: &Project, wanted: &[(i64, i64)]| {
            let found = found(project);
            assert_eq!(found.len(), wanted.len(), "{found:?}");
            for (is, was) in found.iter().zip(wanted) {
                assert!((was.0..=was.0 + 4).contains(&is.0), "{found:?} {wanted:?}");
                assert!((was.1 - 4..=was.1).contains(&is.1), "{found:?} {wanted:?}");
            }
        };
        near(&project, &[(55, 125), (145, 195), (206, 275), (345, 400)]);
        // Without the gestures: the click is not known. Without the PC: its sound neither.
        project.gestures = None;
        near(&project, &[(55, 125), (145, 275), (345, 400)]);
        project.audio[1].percent = 0;
        near(&project, &[(55, 125), (145, 400)]);
        // The voice is heard 3 s later.
        project.audio[0].shift_ms = 3000;
        near(&project, &[(85, 125), (145, 400)]);
        project.audio.iter_mut().for_each(|track| track.percent = 0);
        near(&project, &[(0, 125), (145, 400)]);
        assert!(find(&path, &project, &WAIT, || true).is_err());

        // A silence is shorter, and nothing at all moves in it: the wheel leaves none here.
        let pauses = |path: &Path, project: &Project| -> Vec<_> {
            let spans = find(path, project, &PAUSE, || false).unwrap();
            let tenths = |at: i64| (at as f64 * 10. / SECOND as f64).round() as i64;
            spans
                .iter()
                .map(|span| (tenths(span.start), tenths(span.end)))
                .collect()
        };
        project.audio[0] = track(mic, 100, 0);
        assert!(pauses(&path, &project).is_empty());
        // The same words over a page that stays. A caret blinks, then a word is typed from 6 to 8 s without a sound.
        let typed = folder.join("typed.mp4");
        let wide = (1280, 720);
        let mut writer =
            crate::media::Writer::open(&typed, wide, wide, 10, &[2], bpp, true).unwrap();
        for tenth in 0..160 {
            let mut picture = vec![250; 1280 * 720 * 4];
            let mut ink = |left: usize, width: usize| {
                for row in 300..318 {
                    let at = (row * 1280 + left) * 4;
                    picture[at..at + width * 4].fill(20);
                }
            };
            let letters = (tenth as usize).clamp(60, 80) - 60;
            (0..letters / 2).for_each(|n| ink(200 + 12 * n, 8));
            if tenth % 10 < 5 {
                ink(200 + 12 * (letters / 2), 1);
            }
            writer.video(&picture, tenth * SECOND / 10).unwrap();
            // Words until 2 s, from 4 to 5 s and from 12 to 13 s, over a breath.
            let spoken = matches!(tenth, 0..20 | 40..50 | 120..130);
            let voice = if spoken { 500. } else { 0. };
            let pcm: Vec<_> = (0..rate / 10)
                .flat_map(|n| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let breath = (f64::from(seed >> 16) / 65_536. - 0.5) * 3000.;
                    let at = (tenth as usize * rate / 10 + n) as f64 / rate as f64;
                    // As rich as a voice.
                    let turn = at * 220. * std::f64::consts::TAU;
                    let word: f64 = (1..30).map(|n| (turn * f64::from(n)).sin()).sum();
                    [(breath + voice * word) as i16; 2]
                })
                .collect();
            writer.audio(0, &pcm, tenth * SECOND / 10).unwrap();
        }
        writer.finish().unwrap();
        project.duration = 16 * SECOND;
        project.audio = vec![track(1, 100, 0)];
        project.audio[0].stream = crate::media::project_streams(&typed).unwrap()[0];
        // So loud a breath hides them, until it is taken down.
        assert!(pauses(&typed, &project).is_empty());
        let levels = [media::TrackLevel {
            stream: project.audio[0].stream,
            percent: 100,
        }];
        let clean = media::ProjectTrial::default().measure(&typed, &levels, 16 * SECOND, || false);
        project.audio[0].clean = clean.unwrap();
        let found = pauses(&typed, &project);
        let wanted = [(23, 37), (53, 57), (85, 117), (133, 160)];
        // The second one is too short to be one.
        assert_eq!(found.len(), 3, "{found:?}");
        for (is, was) in found.iter().zip([wanted[0], wanted[2], wanted[3]]) {
            assert!((was.0..=was.0 + 4).contains(&is.0), "{found:?}");
            assert!((was.1 - 4..=was.1).contains(&is.1), "{found:?}");
        }
        // Nobody speaks at all: the film is not one long silence.
        project.audio[0].percent = 0;
        assert!(pauses(&typed, &project).is_empty());

        // A film can hold a still picture for as long as it stays, here from 1 to 8 s, then show another one.
        let sparse = folder.join("sparse.mp4");
        let mut writer =
            crate::media::Writer::open(&sparse, size, size, 10, &[], bpp, true).unwrap();
        for tenth in (0..=10).chain(80..120) {
            let picture = vec![if tenth < 80 { 200 } else { 40 }; 320 * 180 * 4];
            let tenths = if tenth == 10 { 70 } else { 1 };
            let time = tenth * SECOND / 10;
            writer
                .video_for(&picture, time, tenths * SECOND / 10)
                .unwrap();
        }
        writer.finish().unwrap();
        let mut frames = media::Frames::decode(&sparse, Some(320), true).unwrap();
        let mut still = |from: i64, to: i64| {
            let (span, mut busy) = (from * SECOND..to * SECOND, Vec::new());
            pictures(&mut frames, &span, &WAIT, &mut busy, &|| false).unwrap();
            without(&[span], busy, WAIT.least)
        };
        let rest = still(1, 12);
        assert_eq!(rest.len(), 2, "{rest:?}");
        assert!(rest[0].start < 2 * SECOND && rest[0].end == 15 * SECOND / 2);
        // The first picture of a passage can be the new one.
        assert_eq!(still(8, 12)[0].start, 17 * SECOND / 2);
        // A silence only leaves if a picture starts in what stays between it and the one before, or after the last one.
        let mut left = |found: &[(i64, i64)]| {
            let tenths = |span: &(i64, i64)| span.0 * SECOND / 10..span.1 * SECOND / 10;
            let found = found.iter().map(tenths).collect();
            let kept = apart(&mut frames, found, 12 * SECOND).unwrap();
            let tenths = |span: &Range<i64>| (span.start * 10 / SECOND, span.end * 10 / SECOND);
            kept.iter().map(tenths).collect::<Vec<_>>()
        };
        assert_eq!(
            left(&[(15, 30), (40, 60), (85, 120)]),
            [(15, 30), (85, 120)]
        );
        assert_eq!(left(&[(0, 5), (8, 30)]), [(0, 5), (8, 30)]);
        let mut short = |found: Spans| apart(&mut frames, found, 7 * SECOND).unwrap();
        assert_eq!(short(seconds(&[(2, 4)])), []);
        fs::remove_dir_all(folder).unwrap();
    }
}
