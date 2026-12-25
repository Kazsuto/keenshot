//! Zooms proposed over the marks and the double clicks of a take. They are worked out again from the private journal
//! each time: the project only keeps the moments already settled, never a place.
use super::gestures::{Button, Motion};
use super::*;
use crate::media::SECOND;

/// The most double clicks looked at, and as many single ones: a received journal can hold anything.
const MAX_CLICKS: usize = 1000;
pub(super) const MAX_SETTLED: usize = MAX_MARKS + MAX_CLICKS;
/// Between the two presses of a double click, and how far apart they can be, in pixels of the film.
const DOUBLE: i64 = SECOND / 2;
const NEAR: f64 = 8.;

const FACTOR: f64 = 2.;
const RAMP: i64 = SECOND / 2;
/// How long before the first moment a zoom starts, and how long after the last one it ends.
const LEAD: i64 = SECOND * 8 / 10;
const HOLD: i64 = 2 * SECOND;
/// Moments closer than this share one zoom when it can show them all.
const JOIN: i64 = 4 * SECOND;
/// The part of the enlarged picture they must fit in.
const FRAME: f64 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    Mark,
    Left,
    Double,
    Right,
    Middle,
}

/// Something the user did, on the clock of the source and in pixels of the film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moment {
    pub at: i64,
    pub place: [f64; 2],
    pub kind: Kind,
}

impl Moment {
    /// Single clicks are too many to be worth one each.
    fn zooms(&self) -> bool {
        matches!(self.kind, Kind::Mark | Kind::Double)
    }
}

/// Every one of a film, in order. None without its journal: a mark alone does not say where to look.
pub(crate) fn moments(folder: &Path, project: &Project) -> Result<Vec<Moment>, String> {
    let mut found = Vec::new();
    if project.gestures.is_none() {
        return Ok(found);
    }
    let mut rows = pointer::rows(folder)?;
    let mut marks = project.marks.iter().copied().peekable();
    let (mut place, mut pressed) = (None, None::<(i64, [f64; 2])>);
    let (mut clicks, mut doubles) = (0, 0);
    loop {
        let event = rows()?;
        // The pointer stayed where the last row left it.
        while let Some(at) = marks.next_if(|at| event.as_ref().is_none_or(|e| *at < e.0)) {
            found.extend(place.map(|place| Moment {
                at,
                place,
                kind: Kind::Mark,
            }));
        }
        let Some(event) = event else { break };
        place = pointer::point(&event);
        let Some(now) = place else {
            pressed = None;
            continue;
        };
        let Some((.., Motion::Down(button))) = event.1 else {
            continue;
        };
        let left = button == Button::Left;
        let twice = pressed.take().filter(|(at, [x, y])| {
            left && event.0 - at <= DOUBLE && (now[0] - x).hypot(now[1] - y) <= NEAR
        });
        match twice {
            Some((at, place)) if doubles < MAX_CLICKS => {
                doubles += 1;
                // Its first press is no click of its own.
                let first = |m: &&mut Moment| m.at == at && m.kind == Kind::Left;
                match found.iter_mut().rev().find(first) {
                    Some(click) => {
                        click.kind = Kind::Double;
                        clicks -= 1;
                    }
                    None => found.push(Moment {
                        at,
                        place,
                        kind: Kind::Double,
                    }),
                }
            }
            None => {
                if left {
                    pressed = Some((event.0, now));
                }
                if clicks < MAX_CLICKS {
                    clicks += 1;
                    found.push(Moment {
                        at: event.0,
                        place: now,
                        kind: match button {
                            Button::Left => Kind::Left,
                            Button::Right => Kind::Right,
                            Button::Middle => Kind::Middle,
                        },
                    });
                }
            }
            _ => {}
        }
    }
    found.sort_by_key(|moment| moment.at);
    Ok(found)
}

/// A zoom to accept, change or refuse.
pub(super) struct Suggestion {
    /// Where it shows, on the edited clock.
    pub shown: Range<i64>,
    pub zoom: Zoom,
    /// The first moment it answers, on the same clock.
    pub at: i64,
    /// All of them, on the clock of the source.
    pub moments: Vec<i64>,
}

struct Group {
    span: Range<i64>,
    low: [f64; 2],
    high: [f64; 2],
    moments: Vec<i64>,
}

/// Those of the film as it is now. Not over a moment the edit removes or hides, nor over one already `settled`.
pub(super) fn propose(
    moments: &[Moment],
    project: &Project,
    timeline: &Timeline,
    settled: &[i64],
) -> Vec<Suggestion> {
    let area = project.kept();
    let size = [area[2], area[3]];
    let mut groups: Vec<Group> = Vec::new();
    let mut before = 0;
    for moment in moments.iter().filter(|moment| moment.zooms()) {
        let Moment { at, place, kind } = *moment;
        if settled.binary_search(&at).is_ok()
            || kind == Kind::Mark && project.marks.binary_search(&at).is_err()
            || project.zooms.iter().any(|zoom| zoom.span.contains(&at))
            || !reframe::keeps(area, place)
            || pointer::covered(&project.masks, at, place)
        {
            continue;
        }
        let Some(shown) = timeline.output_at(at) else {
            continue;
        };
        let apart = |zoom: &Zoom| (before..at).contains(&zoom.span.start);
        let last = groups
            .last_mut()
            .filter(|_| !project.zooms.iter().any(apart));
        before = at;
        if let Some(group) = last {
            let gap = shown - group.span.end;
            let low = [0, 1].map(|n| group.low[n].min(place[n]));
            let high = [0, 1].map(|n| group.high[n].max(place[n]));
            let fits = [0, 1]
                .iter()
                .all(|&n| high[n] - low[n] <= size[n] / FACTOR * FRAME);
            if fits && gap <= JOIN {
                (group.low, group.high, group.span.end) = (low, high, shown);
                group.moments.push(at);
                continue;
            }
            // No time to leave this place and reach the other.
            if gap < LEAD + 2 * RAMP {
                group.moments.push(at);
                continue;
            }
        }
        groups.push(Group {
            span: shown..shown,
            low: place,
            high: place,
            moments: vec![at],
        });
    }
    let taken: Vec<_> = project
        .zooms
        .iter()
        .filter_map(|zoom| timeline.shown(&zoom.span))
        .collect();
    let starts: Vec<_> = groups.iter().map(|group| group.span.start).collect();
    let mut made = Vec::new();
    for (n, group) in groups.into_iter().enumerate() {
        let Range { start, end } = group.span;
        let next = starts.get(n + 1).map_or(i64::MAX, |next| next - LEAD);
        let mut shown = (start - LEAD).max(0)..(end + HOLD).min(next).min(timeline.duration());
        for other in &taken {
            if other.start > end {
                shown.end = shown.end.min(other.start);
            } else {
                shown.start = shown.start.max(other.end);
            }
        }
        let Some(span) = (shown.end - shown.start >= 2 * RAMP)
            .then(|| timeline.covered(&shown))
            .flatten()
        else {
            continue;
        };
        // One whose whole passage is removed still holds its place.
        let crosses = |zoom: &Zoom| zoom.span.start < span.end && span.start < zoom.span.end;
        if project.zooms.iter().any(crosses) {
            continue;
        }
        let (enter, exit) = crate::timeline::fitted(&span, RAMP, RAMP);
        made.push(Suggestion {
            shown,
            zoom: Zoom {
                span,
                center: [0, 1].map(|n| (group.low[n] + group.high[n]) / 2.),
                factor: FACTOR,
                enter,
                exit,
                smooth: true,
                follow: None,
                whole: false,
            },
            at: start,
            moments: group.moments,
        });
    }
    made
}

/// The moments settled once `more` are too: only ones the film has, so they stay bounded.
pub(super) fn settle(moments: &[Moment], settled: &mut Vec<i64>, more: impl Fn(i64) -> bool) {
    let mut all: Vec<_> = moments
        .iter()
        .filter(|moment| moment.zooms())
        .map(|moment| moment.at)
        .filter(|at| settled.binary_search(at).is_ok() || more(*at))
        .collect();
    all.dedup();
    *settled = all;
}

#[cfg(test)]
mod tests {
    use super::gestures::{Button::*, Event, Motion::*, Shape::Arrow, NAME};
    use super::*;
    use crate::video_project::editing::{Change, Editor};
    use crate::video_project::tests::scratch;
    use serde_json::{json, Value};

    /// A time in tenths of a second, then what happened and where.
    type Said = (i64, Option<(u32, u32, Motion)>);

    /// A film of 30 s, 320 by 180, and the journal of what these say.
    fn film(name: &str, events: &[Said]) -> (Project, Vec<Moment>) {
        let folder = scratch(&format!("suggested-{name}"));
        let mut file = File::create_new(folder.join(NAME)).unwrap();
        for (at, event) in events {
            let event = event.map(|(x, y, motion)| (x, y, Arrow, motion));
            Event(at * SECOND / 10, event).append(&mut file).unwrap();
        }
        drop(file);
        let project = json!({
            "version": 1, "revision": 1, "source": SOURCE, "sha256": ([0; 32]), "size": [320, 180],
            "duration": 30 * SECOND, "gestures": ([0; 32]), "audio": [], "cuts": [], "masks": [],
            "silence": [], "marks": [50_000_000, 250_000_000], "outputScale": 1.0
        });
        let project = serde_json::from_value(project).unwrap();
        let found = moments(&folder, &project).unwrap();
        fs::remove_dir_all(folder).unwrap();
        (project, found)
    }

    fn twice(at: i64, x: u32, y: u32) -> [Said; 2] {
        [at, at + 2].map(|at| (at, Some((x, y, Down(Left)))))
    }

    /// Where the suggestions of a project just reopened show, in tenths of a second, and around what.
    fn shown(project: &Project, moments: &[Moment]) -> Vec<(i64, i64, [f64; 2])> {
        let project: Project =
            serde_json::from_slice(&serde_json::to_vec(project).unwrap()).unwrap();
        project.timeline().unwrap();
        let editor = Editor::new(&project).over(moments.to_vec());
        let view = serde_json::to_value(editor.view(&project).unwrap()).unwrap();
        let tenths = |time: &Value| time.as_i64().unwrap() / (SECOND / 10);
        let made = view["suggestions"].as_array().unwrap().iter();
        made.map(|made| {
            let center = serde_json::from_value(made[1]["center"].clone()).unwrap();
            (tenths(&made[0]["start"]), tenths(&made[0]["end"]), center)
        })
        .collect()
    }

    #[test]
    fn only_double_clicks_and_marks_with_a_place_are_moments() {
        let one = |at, x, button| (at, Some((x, 20, Down(button))));
        let events = [
            // Too slow, too far apart, another button, then one that left the film in between.
            (one(1, 10, Left), one(7, 10, Left)),
            (one(20, 10, Left), one(21, 19, Left)),
            (one(30, 10, Right), one(31, 10, Right)),
            (one(35, 10, Left), one(36, 10, Right)),
            (one(40, 10, Left), (41, None)),
            // The first mark, at 5 s, has no place. The one at 25 s has the last known.
            (one(42, 10, Left), (43, None)),
            (one(100, 10, Left), one(103, 12, Left)),
            // The third press of three starts nothing with the fourth, much later.
            (one(104, 12, Left), one(120, 12, Left)),
        ];
        let events: Vec<_> = events.into_iter().flat_map(|(a, b)| [a, b]).collect();
        let (mut project, found) = film("moments", &events);
        let expected = |at: i64, x, kind| Moment {
            at: at * SECOND / 10,
            place: [x, 20.5],
            kind,
        };
        let zooms: Vec<_> = found.iter().filter(|m| m.zooms()).copied().collect();
        assert_eq!(
            zooms,
            [
                expected(100, 10.5, Kind::Double),
                expected(250, 12.5, Kind::Mark)
            ]
        );
        // Every press can be a step of a guide, and a double click only one.
        let presses: Vec<_> = found.iter().map(|m| (m.at * 10 / SECOND, m.kind)).collect();
        let left = [1, 7, 20, 21, 35, 40, 42, 104, 120].map(|at| (at, Kind::Left));
        let right = [30, 31, 36].map(|at| (at, Kind::Right));
        let mut all = [&left[..], &right].concat();
        all.extend([(100, Kind::Double), (250, Kind::Mark)]);
        all.sort_by_key(|(at, _)| *at);
        assert_eq!(presses, all);
        // A forged journal gives no more than a project can settle.
        let many: Vec<_> = (0..MAX_CLICKS as i64 + 5)
            .flat_map(|n| twice(n * 10, 0, 0))
            .collect();
        let (_, many) = film("many", &many);
        let zooms = many.iter().filter(|m| m.zooms()).count();
        assert_eq!(zooms, MAX_SETTLED - MAX_MARKS + 2);
        let single = (0..MAX_CLICKS as i64 + 5).map(|n| (n * 10, Some((0, 0, Down(Left)))));
        assert_eq!(
            film("single", &single.collect::<Vec<_>>()).1.len(),
            MAX_CLICKS + 2
        );
        // Without the journal, nothing to read: not even a missing file.
        project.gestures = None;
        assert_eq!(moments(Path::new("missing"), &project).unwrap(), []);
    }

    #[test]
    fn suggestions_group_what_is_close_and_follow_cuts_masks_and_zooms() {
        let events = [
            twice(20, 40, 40),
            twice(40, 60, 60), // With the first one.
            twice(100, 40, 40),
            twice(130, 300, 160), // Close in time, too far to share a frame.
            twice(200, 40, 40),
            twice(205, 300, 160), // Too close to have its own.
        ];
        let (mut project, found) = film("groups", &events.concat());
        project.marks = vec![25 * SECOND];
        let one = |at: i64, end, x, y| (at - 8, end, [x, y]);
        let whole = [
            one(20, 60, 50.5, 50.5),
            one(100, 120, 40.5, 40.5),
            one(130, 150, 300.5, 160.5),
            one(200, 220, 40.5, 40.5),
            one(250, 270, 300.5, 160.5),
        ];
        assert_eq!(shown(&project, &found), whole);

        // What a crop leaves out suggests nothing.
        let mut cropped = project.clone();
        cropped.reframe.crop = Some([0, 0, 96, 180]);
        let kept = [
            one(20, 60, 50.5, 50.5),
            one(100, 120, 40.5, 40.5),
            one(200, 220, 40.5, 40.5),
        ];
        assert_eq!(shown(&cropped, &found), kept);

        // A cut takes the moment it removes and moves the later ones. A mark removed takes its own.
        let mut edited = project.clone();
        edited.cuts.push(9 * SECOND..11 * SECOND);
        edited.marks.clear();
        let later = [
            one(20, 60, 50.5, 50.5),
            one(110, 130, 300.5, 160.5),
            one(180, 200, 40.5, 40.5),
        ];
        assert_eq!(shown(&edited, &found), later);

        // A masked click says nothing, a mask elsewhere or later changes nothing.
        let mut edited = project.clone();
        let corner = [290., 150., 310., 170.];
        edited.masks = vec![(12 * SECOND..14 * SECOND, corner)];
        let mut without = whole.to_vec();
        without.remove(2);
        assert_eq!(shown(&edited, &found), without);

        // Zooms already there keep their place, one whose passage is removed too.
        let mut edited = project.clone();
        let zoom = |span| Zoom {
            span,
            center: [0.; 2],
            factor: 2.,
            enter: 0,
            exit: 0,
            smooth: false,
            follow: None,
            whole: false,
        };
        edited.cuts.push(16 * SECOND..17 * SECOND);
        edited.zooms = vec![
            zoom(3 * SECOND..35 * SECOND / 10),
            zoom(95 * SECOND / 10..105 * SECOND / 10),
            zoom(16 * SECOND..17 * SECOND),
            zoom(21 * SECOND..22 * SECOND),
        ];
        let around = [
            one(20, 30, 40.5, 40.5),
            (35, 60, [60.5, 60.5]),
            one(130, 150, 300.5, 160.5),
            one(190, 200, 40.5, 40.5),
            one(240, 260, 300.5, 160.5),
        ];
        assert_eq!(shown(&edited, &found), around);
    }

    #[test]
    fn an_accepted_zoom_answers_all_that_its_suggestion_did() {
        // The second is too close to the first for its own, and out of the passage that the third cuts short.
        let events = [twice(200, 0, 0), twice(217, 300, 0), twice(219, 300, 160)];
        let (mut project, found) = film("answered", &events.concat());
        project.marks.clear();
        let all = shown(&project, &found);
        assert_eq!(all.len(), 2);
        let mut editor = Editor::new(&project).over(found.clone());
        let change = Change::Zoom {
            index: None,
            span: 192 * SECOND / 10..211 * SECOND / 10,
            center: [100., 50.],
            factor: 3.,
            enter: 0,
            exit: 0,
            smooth: false,
            follow: None,
            whole: false,
        };
        let edited = editor.apply(&project, change).unwrap();
        assert_eq!(shown(&edited, &found), all[1..]);
    }

    #[test]
    fn a_refused_zoom_never_comes_back_unless_asked_for() {
        let events = [
            twice(1, 0, 0),
            twice(100, 40, 40),
            twice(103, 300, 160),
            twice(200, 319, 179),
        ];
        let (mut project, found) = film("refused", &events.concat());
        project.marks.clear();
        let all = shown(&project, &found);
        assert_eq!(all.len(), 3);
        let mut editor = Editor::new(&project).over(found.clone());
        let again = |project: &Project| {
            let editor = Editor::new(project).over(found.clone());
            serde_json::to_value(editor.view(project).unwrap()).unwrap()["settled"] == true
        };
        assert!(!again(&project));
        assert!(editor
            .clone()
            .apply(&project, Change::RefuseZoom(Some(3)))
            .is_err());

        let first = editor.apply(&project, Change::RefuseZoom(Some(1))).unwrap();
        // Nor what it answered with it, nor once a cut groups the others in another way.
        assert_eq!(shown(&first, &found), [all[0], all[2]]);
        assert!(first.zooms.is_empty() && again(&first));
        let mut cut = first.clone();
        cut.cuts.push(11 * SECOND..19 * SECOND);
        assert_eq!(shown(&cut, &found).len(), 2);

        // Accepted as the page sends it, then deleted: it was an answer too.
        let view = serde_json::to_value(editor.view(&first).unwrap()).unwrap();
        let mut accepted = view["suggestions"][0][1].clone();
        accepted["span"] = view["suggestions"][0][0].clone();
        accepted["index"] = Value::Null;
        let change = serde_json::from_value(json!({ "zoom": accepted })).unwrap();
        let second = editor.apply(&first, change).unwrap();
        assert_eq!(shown(&second, &found), [all[2]]);
        assert_eq!(second.zooms[0].center, [0.5, 0.5]);
        let bare = editor.apply(&second, Change::RemoveZoom(0)).unwrap();
        assert_eq!(shown(&bare, &found), [all[2]]);

        let last = editor.apply(&bare, Change::AcceptZooms).unwrap();
        assert_eq!(last.zooms.len(), 1);
        assert_eq!(shown(&last, &found), []);
        assert!(editor.clone().apply(&last, Change::AcceptZooms).is_err());
        // One already in the film does not come back beside itself.
        let asked = editor.apply(&last, Change::SuggestAgain).unwrap();
        assert_eq!(shown(&asked, &found), all[..2]);
        assert!(!again(&asked));
        let mut undone = asked;
        for left in [
            vec![],
            vec![all[2]],
            vec![all[2]],
            vec![all[0], all[2]],
            all,
        ] {
            undone = editor.apply(&undone, Change::Undo).unwrap();
            assert_eq!(shown(&undone, &found), left);
        }
        assert_eq!(undone.settled, project.settled);

        let none = Change::RefuseZoom(None);
        let none = Editor::new(&project)
            .over(found.clone())
            .apply(&project, none)
            .unwrap();
        assert_eq!(shown(&none, &found), []);
        assert!(none.zooms.is_empty() && again(&none));

        for bad in [vec![-1], vec![30 * SECOND], vec![5, 5], vec![6, 5]] {
            project.settled = bad;
            assert!(project.timeline().is_err(), "{:?}", project.settled);
        }
        // They go with the journal.
        project.settled = vec![5];
        project.timeline().unwrap();
        project.gestures = None;
        assert!(project.timeline().is_err());
        let many: Vec<_> = (0..=MAX_SETTLED).collect();
        let mut hostile = serde_json::to_value(&undone).unwrap();
        hostile["settled"] = json!(many);
        assert!(serde_json::from_value::<Project>(hostile).is_err());
    }
}
