//! The framing of a zoom that follows the pointer, worked out from the private journal: the project only keeps how it
//! follows, never where it goes.
use super::pointer::{covered, point, Mask, Trail, MOST, PICTURE};
use super::*;
use crate::media::SECOND;
use crate::timeline::Follow;
use std::collections::VecDeque;

/// How far the softness looks on each side, at 100 %.
const SOFT: i64 = SECOND;
/// The part of the frame, from its middle, the pointer crosses without moving it, at a sensitivity of 0 %.
const STILL: f64 = 0.8;
/// The part a soft movement keeps it in. That limit follows the average place over half of the softness: a pointer
/// that crosses the screen at once leaves the frame for a moment, rather than drag it as fast.
const SEEN: f64 = 0.9;

/// From `at` until the next one, where the pointer was last seen and the middle of a frame that would not be softened.
struct Step {
    at: i64,
    place: [f64; 2],
    center: [f64; 2],
}

/// How much of the weight around a moment comes before `u`, from -1 to 1: most of it is near 0.
fn before(u: f64) -> f64 {
    if u < 0. {
        (1. + u.max(-1.)).powi(2) / 2.
    } else {
        1. - (1. - u.min(1.)).powi(2) / 2.
    }
}

/// The nearest middle that keeps a frame of twice `half` inside `area`.
fn held(center: [f64; 2], area: [f64; 4], half: [f64; 2]) -> [f64; 2] {
    [0, 1].map(|n| center[n].clamp(area[n] + half[n], area[n] + area[n + 2] - half[n]))
}

/// The frame of one zoom, from the first picture asked for to the last: it only goes forward.
/// ponytail: it always starts at the head of the zoom, so a portion late in one that lasts for hours reads all its
/// journal: 0.4 s after an hour of moves in a debug build. Keep a few states along the way if that shows.
pub(crate) struct Camera<'a> {
    zoom: &'a Zoom,
    follow: &'a Follow,
    /// The part of the source the film keeps.
    area: [f64; 4],
    /// Half of the frame.
    half: [f64; 2],
    masks: Vec<Mask>,
    /// When a mask no longer hides a pointer that stayed there.
    bare: Vec<i64>,
    trail: Trail,
    next: Option<gestures::Event>,
    /// What the film keeps of the zoom, from the passage being read.
    runs: VecDeque<Range<i64>>,
    reading: bool,
    now: Option<[f64; 2]>,
    place: [f64; 2],
    center: [f64; 2],
    steps: VecDeque<Step>,
}

impl<'a> Camera<'a> {
    /// `source` is the video beside the journal. None for a zoom that stays where it is.
    pub fn open(
        source: &Path,
        zoom: &'a Zoom,
        masks: &[Mask],
        area: [f64; 4],
        timeline: &Timeline,
    ) -> Result<Option<Self>, String> {
        let Some(follow) = &zoom.follow else {
            return Ok(None);
        };
        let half = [area[2], area[3]].map(|side| side / zoom.factor / 2.);
        let center = held(zoom.center, area, half);
        let near = zoom.span.start - PICTURE..zoom.span.end + PICTURE;
        let hides = |span: &Range<i64>| span.start < near.end && span.end > near.start;
        let masks: Vec<_> = masks.iter().filter(|m| hides(&m.0)).cloned().collect();
        let mut bare: Vec<_> = masks.iter().map(|(span, _)| span.end + PICTURE).collect();
        bare.sort_unstable();
        let runs = timeline.segments().iter().filter_map(|segment| {
            let start = segment.source.start.max(zoom.span.start);
            let end = segment.source.end.min(zoom.span.end);
            (start < end).then_some(start..end)
        });
        Ok(Some(Self {
            zoom,
            follow,
            area,
            half,
            masks,
            bare,
            trail: Trail::open(source.parent().ok_or("missing project")?)?,
            next: None,
            runs: runs.collect(),
            reading: false,
            now: None,
            place: center,
            center,
            steps: VecDeque::new(),
        }))
    }

    fn reach(&self) -> i64 {
        SOFT * i64::from(self.follow.softness) / 100
    }

    fn read(&mut self) -> Result<(), String> {
        self.next = Trail::row(&mut self.trail.file)?.map(|(event, _)| event);
        Ok(())
    }

    /// The frame stays while the pointer is well inside, out of what the film keeps or under a mask.
    fn step(&mut self, at: i64) {
        let seen = |place: &[f64; 2]| {
            let [x, y, w, h] = self.area;
            let inside = (x..x + w).contains(&place[0]) && (y..y + h).contains(&place[1]);
            inside && !covered(&self.masks, at, *place)
        };
        if let Some(place) = self.now.filter(seen) {
            let still = STILL * (1. - f64::from(self.follow.sensitivity) / 100.);
            self.place = place;
            let center = [0, 1].map(|n| {
                let free = self.half[n] * still;
                self.center[n].clamp(place[n] - free, place[n] + free)
            });
            self.center = held(center, self.area, self.half);
        }
        let (place, center) = (self.place, self.center);
        let last = self.steps.back();
        if last.is_none_or(|last| (last.place, last.center) != (place, center)) {
            self.steps.push_back(Step { at, place, center });
        }
    }

    /// Reads the passage `run` up to `until`, and keeps what counts from `from` on.
    fn walk(
        &mut self,
        run: &Range<i64>,
        from: i64,
        until: i64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), String> {
        // A picture more: the next one looks at how the last one ended.
        let from = from - self.reach() - PICTURE;
        if !self.reading {
            // What the film removes counts for nothing, except where it leaves the pointer.
            self.reading = true;
            self.now = None;
            self.steps.clear();
            self.trail.seek(run.start)?;
            self.read()?;
            while let Some(event) = self.next.filter(|event| event.0 <= run.start) {
                self.now = point(&event);
                self.read()?;
            }
            self.step(run.start);
            self.bare.retain(|at| *at > run.start);
        }
        for row in 1_u64.. {
            // A newer preview waits for this one to give up.
            if row % 4096 == 0 && cancelled() {
                return Err(media::SUPERSEDED.into());
            }
            let event = self.next.map_or(i64::MAX, |event| event.0);
            let at = event.min(self.bare.first().copied().unwrap_or(i64::MAX));
            if at > until || at >= run.end {
                break;
            }
            if let Some(event) = self.next.filter(|event| event.0 == at) {
                self.now = point(&event);
                self.read()?;
            } else {
                self.bare.retain(|bare| *bare > at);
            }
            self.step(at);
            while self.steps.get(1).is_some_and(|step| step.at <= from) {
                self.steps.pop_front();
            }
            if self.steps.len() > MOST {
                return Err("gesture track too dense".into());
            }
        }
        Ok(())
    }

    fn hold(&mut self, from: i64, until: i64, cancelled: &impl Fn() -> bool) -> Result<(), String> {
        while let Some(run) = self.runs.front().cloned() {
            if run.end > from {
                let until = until.saturating_add(self.reach());
                return self.walk(&run, from, until, cancelled);
            }
            // The next passage starts with the frame this one ends with.
            self.walk(&run, from, run.end, cancelled)?;
            self.runs.pop_front();
            self.reading = false;
        }
        Ok(())
    }

    /// Whether it changes while this source range is shown.
    pub fn moves(
        &mut self,
        shown: &Range<i64>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<bool, String> {
        let until = shown.end.min(self.zoom.span.end);
        // Never from before a join: the passage that ends there says nothing of this one.
        let runs = self.runs.iter().take_while(|run| run.start < until);
        let Some(run) = runs.last() else {
            return Ok(false);
        };
        let from = shown.start.max(run.start);
        if from >= until {
            return Ok(false);
        }
        self.hold(from, until, cancelled)?;
        let around = from - self.reach()..=until + self.reach();
        let mut pairs = self.steps.iter().zip(self.steps.iter().skip(1));
        Ok(pairs.any(|(a, b)| a.center != b.center && around.contains(&b.at)))
    }

    /// The average around `at` of what each step holds, never past the ends of its passage.
    fn mean(&self, at: i64, reach: i64, of: impl Fn(&Step) -> [f64; 2]) -> Option<[f64; 2]> {
        if reach == 0 {
            let next = self.steps.partition_point(|step| step.at <= at).max(1);
            return self.steps.get(next - 1).map(of);
        }
        let first = of(self.steps.front()?);
        let (mut sum, mut last) = (first, first);
        for step in self.steps.iter().skip(1) {
            let left = 1. - before((step.at - at) as f64 / reach as f64);
            if left <= 0. {
                break;
            }
            let now = of(step);
            // By differences: a frame that rests does not move by a rounding.
            sum = [0, 1].map(|n| sum[n] + (now[n] - last[n]) * left);
            last = now;
        }
        Some(sum)
    }

    /// Like `Zoom::within`, around the pointer.
    pub fn crop(
        &mut self,
        at: i64,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<[f64; 4]>, String> {
        if !self.zoom.span.contains(&at) {
            return Ok(None);
        }
        self.hold(at, at, cancelled)?;
        let reach = self.reach();
        let center = self.mean(at, reach, |step| step.center);
        let place = self.mean(at, reach / 2, |step| step.place);
        let center = center.zip(place).map_or(self.center, |(center, place)| {
            [0, 1].map(|n| {
                let seen = self.half[n] * SEEN;
                center[n].clamp(place[n] - seen, place[n] + seen)
            })
        });
        let zoom = Zoom {
            center,
            ..self.zoom.clone()
        };
        Ok(zoom.within(at, self.area))
    }
}

#[cfg(test)]
mod tests {
    use super::gestures::{Event, Motion::Move, Shape::Arrow, NAME};
    use super::*;
    use crate::video_project::tests::scratch;

    const FILM: [f64; 4] = [0., 0., 1920., 1080.];
    const MS: i64 = SECOND / 1000;

    /// Moves at these milliseconds, or exits.
    fn journal(name: &str, events: &[(i64, Option<(u32, u32)>)]) -> std::path::PathBuf {
        let folder = scratch(name);
        let mut file = File::create_new(folder.join(NAME)).unwrap();
        for (at, place) in events {
            let place = place.map(|(x, y)| (x, y, Arrow, Move));
            Event(at * MS, place).append(&mut file).unwrap();
        }
        folder
    }

    fn zoom(sensitivity: u8, softness: u8) -> Zoom {
        Zoom {
            span: SECOND..19 * SECOND,
            center: [480., 270.],
            factor: 2.,
            enter: 0,
            exit: 0,
            smooth: false,
            follow: Some(Follow {
                sensitivity,
                softness,
            }),
        }
    }

    /// The middle of the frame at each of these milliseconds, in one go.
    fn centers(
        folder: &Path,
        zoom: &Zoom,
        masks: &[Mask],
        cuts: &[Range<i64>],
        times: impl IntoIterator<Item = i64>,
    ) -> Vec<[f64; 2]> {
        let timeline = Timeline::from_cuts(20 * SECOND, cuts).unwrap();
        let source = folder.join(SOURCE);
        let mut camera = Camera::open(&source, zoom, masks, FILM, &timeline)
            .unwrap()
            .unwrap();
        let mut found = Vec::new();
        for at in times {
            let [x, y, w, h] = camera.crop(at * MS, &|| false).unwrap().unwrap();
            assert!(x >= 0. && y >= 0. && x + w <= 1920.001 && y + h <= 1080.001);
            found.push([x + w / 2., y + h / 2.]);
        }
        found
    }

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6
    }

    #[test]
    fn a_crop_holds_the_frame_and_what_it_leaves_out_moves_nothing() {
        // Inside the part kept, then past its right edge, then back near it.
        let places = [(0, 600), (5000, 1500), (8000, 890)].map(|(at, x)| (at, Some((x, 500))));
        let folder = journal("follow-crop", &places);
        let zoom = zoom(100, 0);
        let area = [400., 300., 500., 400.];
        let timeline = Timeline::from_cuts(20 * SECOND, &[]).unwrap();
        let source = folder.join(SOURCE);
        let mut camera = Camera::open(&source, &zoom, &[], area, &timeline)
            .unwrap()
            .unwrap();
        let mut left = |at: i64| camera.crop(at * MS, &|| false).unwrap().unwrap();
        assert_eq!(left(2000), [475.5, 400.5, 250., 200.]);
        assert_eq!(left(6000), [475.5, 400.5, 250., 200.]);
        assert_eq!(left(9000), [650., 400.5, 250., 200.]);
        drop(camera);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_frame_keeps_the_pointer_in_sight_and_rests_with_it() {
        // Small moves around a place, a fast one to the far corner of the screen, then a slow way back.
        let mut events: Vec<_> = (0..400)
            .map(|n| (n * 10, Some((480 + n as u32 % 90, 270))))
            .collect();
        events.extend((1..=10).map(|n| {
            let n = n as u32;
            (
                4000 + i64::from(n) * 10,
                Some((480 + n * 143, 270 + n * 80)),
            )
        }));
        events.extend((1..=300).map(|n| (8000 + n * 10, Some((1910 - n as u32 * 5, 1070)))));
        let folder = journal("follow-sight", &events);
        for (sensitivity, softness) in [(0, 0), (0, 100), (50, 50), (100, 0), (100, 100)] {
            let tag = format!("{sensitivity} {softness}");
            let zoom = zoom(sensitivity, softness);
            let whole = centers(&folder, &zoom, &[], &[], (1000..19_000).step_by(20));
            for (n, center) in whole.iter().enumerate() {
                let at = 1000 + n as i64 * 20;
                let last = events.iter().rev().find(|event| event.0 <= at).unwrap();
                let (x, y) = last.1.unwrap();
                // Except around the fast move, as long as it is softened.
                let soft = i64::from(softness) * 5;
                if !(4000 - soft..4100 + soft).contains(&at) {
                    assert!((f64::from(x) + 0.5 - center[0]).abs() <= 480., "{tag} {at}");
                    assert!((f64::from(y) + 0.5 - center[1]).abs() <= 270., "{tag} {at}");
                }
                // A portion shows the same frame.
                if n % 45 == 0 {
                    let alone = centers(&folder, &zoom, &[], &[], [at]);
                    assert!(near(alone[0], *center), "{tag} {at}");
                }
            }
            // At the edges of the screen it stops with them, and at rest it no longer moves.
            assert!(near(whole[300], [1440., 810.]), "{tag}: {:?}", whole[300]);
            assert!(whole[600..].iter().all(|center| *center == whole[600]));
            if sensitivity == 0 {
                assert!(whole[..90].iter().all(|center| *center == [480., 270.]));
            }
            let widest = whole
                .windows(2)
                .map(|pair| (pair[1][0] - pair[0][0]).abs())
                .fold(0., f64::max);
            // From one picture to the next, 20 ms later.
            match softness {
                0 => assert!(widest > 200., "{tag}: {widest}"),
                50 => assert!(widest < 90., "{tag}: {widest}"),
                _ => assert!(widest < 50., "{tag}: {widest}"),
            }
        }
        // Nothing to draw again while nothing moves, whatever the pointer does inside the frame.
        let timeline = Timeline::from_cuts(20 * SECOND, &[]).unwrap();
        let (source, zoom) = (folder.join(SOURCE), zoom(0, 50));
        let mut camera = Camera::open(&source, &zoom, &[], FILM, &timeline)
            .unwrap()
            .unwrap();
        for (from, to, moves) in [
            (0, 900, false),
            (900, 3000, false),
            (3000, 3600, true),
            (4400, 4700, true),
            (5000, 7000, false),
            (8000, 11_000, true),
            (12_000, 19_000, false),
            (19_000, 20_000, false),
        ] {
            let shown = from * MS..to * MS;
            assert_eq!(camera.moves(&shown, &|| false).unwrap(), moves, "{from}");
        }
        drop(camera);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_cut_an_exit_and_a_mask_never_pull_the_frame() {
        let events = [
            (0, Some((480, 270))),
            // Far away in the passage removed, and back before its end.
            (5000, Some((1900, 1000))),
            (6500, Some((480, 270))),
            // Out of the film, then back at the other side.
            (9000, None),
            (11_000, Some((1500, 270))),
            // Over a secret, where it stays.
            (14_000, Some((1500, 1000))),
        ];
        let folder = journal("follow-hidden", &events);
        let cut = 4900 * MS..7000 * MS;
        let secret = (13_000 * MS..16_000 * MS, [1400., 900., 1600., 1080.]);
        for (sensitivity, softness) in [(0, 0), (50, 100), (100, 50)] {
            let tag = format!("{sensitivity} {softness}");
            let zoom = zoom(sensitivity, softness);
            let shown = |masks: &[Mask], cuts: &[Range<i64>], times: &[i64]| {
                centers(&folder, &zoom, masks, cuts, times.iter().copied())
            };
            let start = match sensitivity {
                100 => [480.5, 270.5],
                _ => [480., 270.],
            };
            let cuts = std::slice::from_ref(&cut);
            // Neither before the join nor after it.
            for center in shown(&[], cuts, &[3900, 4500, 4899, 7000, 7100, 9500]) {
                assert!(near(center, start), "{tag}: {center:?}");
            }
            assert!(!near(shown(&[], &[], &[6000])[0], start), "{tag}");
            // Under the mask the frame stays, then goes where the pointer shows again.
            let masks = std::slice::from_ref(&secret);
            let held = shown(masks, &[], &[12_500, 14_500, 14_990, 17_500]);
            assert!(near(held[0], held[1]) && near(held[0], held[2]), "{tag}");
            assert!(held[3][1] > held[0][1] + 100., "{tag}: {held:?}");
            assert!(
                shown(&[], &[], &[15_100])[0][1] > held[0][1] + 100.,
                "{tag}"
            );
        }
        // What moved in the passage removed is where the next one finds it.
        let zoom = zoom(100, 50);
        let cut = 4900 * MS..6000 * MS;
        let cuts = std::slice::from_ref(&cut);
        let after = centers(&folder, &zoom, &[], cuts, [4899, 6000]);
        assert!(near(after[0], [480.5, 270.5]) && near(after[1], [1440., 810.]));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_join_carries_the_frame_and_the_edge_of_the_screen_rests_it() {
        let events = [
            (0, Some((480, 270))),
            (3000, Some((1500, 270))),
            // Inside the frame it has now, and the one it would have without the move.
            (5000, Some((850, 270))),
            (12_000, Some((1800, 270))),
            (15_000, Some((1900, 270))),
        ];
        let folder = journal("follow-join", &events);
        let cut = 6000 * MS..7000 * MS;
        let cuts = std::slice::from_ref(&cut);
        let slow = zoom(0, 50);
        let whole = centers(&folder, &slow, &[], cuts, [5900, 7000, 9000]);
        assert!(whole[0][0] > 1100., "{whole:?}");
        assert!(whole.iter().all(|center| near(*center, whole[0])));
        let alone = centers(&folder, &slow, &[], cuts, [9000]);
        assert!(near(alone[0], whole[0]), "{alone:?}");

        let timeline = Timeline::from_cuts(20 * SECOND, cuts).unwrap();
        let (source, quick) = (folder.join(SOURCE), zoom(100, 0));
        let mut camera = Camera::open(&source, &quick, &[], FILM, &timeline)
            .unwrap()
            .unwrap();
        let mut moves = |from, to| camera.moves(&(from * MS..to * MS), &|| false).unwrap();
        assert!(moves(11_000, 13_000));
        assert!(!moves(14_000, 16_000));
        drop(camera);

        // Less than a picture is removed: what counts comes after it, not in the passage that ends there.
        let cut = 11_000 * MS..11_010 * MS;
        let timeline = Timeline::from_cuts(20 * SECOND, std::slice::from_ref(&cut)).unwrap();
        let mut camera = Camera::open(&source, &quick, &[], FILM, &timeline)
            .unwrap()
            .unwrap();
        let shown = 10_980 * MS..13_000 * MS;
        assert!(camera.moves(&shown, &|| false).unwrap());
        drop(camera);
        fs::remove_dir_all(folder).unwrap();
    }
}
