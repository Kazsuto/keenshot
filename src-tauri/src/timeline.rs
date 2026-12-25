//! Ordered, half-open intervals in 100 ns units, shared by every track.

use std::ops::Range;

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq)]
pub struct Segment {
    pub source: Range<i64>,
    pub output: Range<i64>,
    /// The film leaves its sound out.
    pub muted: bool,
    /// The parts played at one speed, in the source and in the film. Empty when the whole of it is.
    steps: Vec<Step>,
}

type Step = (Range<i64>, Range<i64>);

/// Where the tick `n` of `from` is in `to`, also past its ends. Each tick of the shorter one keeps a tick of the longer
/// one that leads back to it, so going there and back never drifts.
fn scaled(n: i64, from: &Range<i64>, to: &Range<i64>) -> i64 {
    let [length, wanted] = [from, to].map(|r| i128::from(r.end) - i128::from(r.start));
    let far = (i128::from(n) - i128::from(from.start)) * wanted;
    let up = if length < wanted { length - 1 } else { 0 };
    to.start
        .saturating_add((far + up).div_euclid(length) as i64)
}

impl Segment {
    /// The one of the steps before which `past` stops being true, or the last one.
    fn step(&self, past: impl Fn(&Step) -> bool) -> (&Range<i64>, &Range<i64>) {
        let index = self.steps.partition_point(past);
        let step = self.steps.get(index).or(self.steps.last());
        step.map_or((&self.source, &self.output), |(source, shown)| {
            (source, shown)
        })
    }

    pub fn source_of(&self, output: i64) -> i64 {
        let (source, shown) = self.step(|(_, shown)| shown.end <= output);
        scaled(output, shown, source)
    }

    pub fn output_of(&self, source: i64) -> i64 {
        let (from, shown) = self.step(|(from, _)| from.end <= source);
        scaled(source, from, shown)
    }

    /// Each part of the source played at one speed, then where it shows.
    pub fn steps(&self) -> impl Iterator<Item = Step> + '_ {
        let whole = self.steps.is_empty();
        let whole = whole.then(|| (self.source.clone(), self.output.clone()));
        self.steps.iter().cloned().chain(whole)
    }

    /// Played faster than it was recorded: several pictures can share an instant of the film.
    pub fn fast(&self) -> bool {
        self.output.end - self.output.start < self.source.end - self.source.start
    }

    /// Played as it was recorded.
    pub fn steady(&self) -> bool {
        self.output.end - self.output.start == self.source.end - self.source.start
    }

    /// Where the part `source` of this segment shows. Empty when there is none.
    fn shown(&self, source: &Range<i64>) -> Option<Range<i64>> {
        let start = source.start.max(self.source.start);
        let end = source.end.min(self.source.end);
        // The last tick, not the next one: going faster, they can show together.
        let last = if self.fast() {
            self.output_of(end - 1) + 1
        } else {
            self.output_of(end)
        };
        (start < end).then(|| self.output_of(start)..last)
    }

    /// Round a protected span outwards on the global output sample grid.
    pub fn muted_samples(&self, span: &Range<i64>, rate: u32) -> Option<Range<usize>> {
        let shown = self.shown(span)?;
        let position = |t| i128::from(t) * i128::from(rate);
        let second = i128::from(crate::media::SECOND);
        Some(
            (position(shown.start) / second) as usize
                ..((position(shown.end) + second - 1) / second) as usize,
        )
    }
}

/// A passage of the source played faster or slower.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Speed {
    pub span: Range<i64>,
    /// 200 plays it twice as fast.
    pub percent: u16,
    /// Leaves its sound out. Else voices keep their pitch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// How much of the source it takes to reach that speed, then to come back from it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub enter: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub exit: i64,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde gives a reference.
pub(crate) fn is_zero(ticks: &i64) -> bool {
    *ticks == 0
}

/// How many steps a ramp is made of: up to 16 times faster, none is over 10 % faster than the one before.
const STEPS: i64 = 32;
/// The recorded speed, in thousandths of a percent.
const RECORDED: i128 = 100_000;

impl Speed {
    pub fn valid(&self, duration: i64) -> bool {
        (25..=1600).contains(&self.percent)
            && self.span.start >= 0
            && !self.span.is_empty()
            && self.span.end <= duration
            && self.enter >= 0
            && self.exit >= 0
            && self.enter.saturating_add(self.exit) <= self.span.end - self.span.start
    }

    /// Where each step ends in the source, and its speed in thousandths of a percent.
    fn paces(&self) -> impl Iterator<Item = (i64, i128)> + '_ {
        let whole = i128::from(self.percent) * 1000;
        let ramp = move |from: i64, length: i64, back: bool| {
            // Equal shares of a ratio look like a steady change.
            let pace = move |n: i64| {
                let n = if back { STEPS - 1 - n } else { n };
                let share = (n as f64 + 0.5) / STEPS as f64;
                (RECORDED as f64 * (f64::from(self.percent) / 100.).powf(share)).round() as i128
            };
            let end = move |n: i64| {
                from + (i128::from(length) * i128::from(n + 1) / i128::from(STEPS)) as i64
            };
            let steps = if length > 0 { STEPS } else { 0 };
            (0..steps).map(move |n| (end(n), pace(n)))
        };
        let slow = self.span.end - self.exit;
        ramp(self.span.start, self.enter, false)
            .chain([(slow, whole)])
            .chain(ramp(slow, self.exit, true))
    }
}

/// Ramps too long for `span` shrink together. Those of a forged change stay invalid.
pub fn fitted(span: &Range<i64>, enter: i64, exit: i64) -> (i64, i64) {
    let length = span.end.saturating_sub(span.start);
    let both = i128::from(enter) + i128::from(exit);
    if enter < 0 || exit < 0 || length < 0 || both <= i128::from(length) {
        return (enter, exit);
    }
    let share = |ramp: i64| (i128::from(ramp) * i128::from(length) / both) as i64;
    (share(enter), share(exit))
}

/// Enlarge the picture around `center` (source pixels). Times use the source
/// clock, so a cut hides part of a zoom without moving the rest of it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Zoom {
    pub span: Range<i64>,
    pub center: [f64; 2],
    pub factor: f64,
    pub enter: i64,
    pub exit: i64,
    pub smooth: bool,
    /// Left out, the frame stays around `center`. Else it starts there, moved towards the pointer as `sensitivity` asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    /// What surrounds the film grows with it. Else only the film does, in its place.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
}

/// How a zoom follows the pointer, in percent.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Follow {
    /// 100 keeps the pointer in the middle, 0 only moves the frame near its edges.
    pub sensitivity: u8,
    /// How long each move takes.
    pub softness: u8,
}

impl Zoom {
    pub fn valid(&self, (w, h): (u32, u32), duration: i64) -> bool {
        let length = self.span.end.saturating_sub(self.span.start);
        self.span.start >= 0
            && length > 0
            && self.span.end <= duration
            && self.enter >= 0
            && self.exit >= 0
            && self.enter.saturating_add(self.exit) <= length
            && (1.01..=8.).contains(&self.factor)
            && (0. ..=f64::from(w)).contains(&self.center[0])
            && (0. ..=f64::from(h)).contains(&self.center[1])
            && self
                .follow
                .as_ref()
                .is_none_or(|follow| follow.sensitivity <= 100 && follow.softness <= 100)
    }

    /// Whether the framing can change while this source range is shown.
    pub fn moves(&self, shown: &Range<i64>) -> bool {
        let enter = self.span.start..self.span.start + self.enter.max(1);
        let exit = self.span.end - self.exit.max(1)..self.span.end;
        [enter, exit]
            .iter()
            .any(|ramp| shown.start < ramp.end && shown.end > ramp.start)
    }

    /// Like `crop`, in the part [x, y, width, height] the film keeps of the source: the frame never leaves it,
    /// wherever the target is.
    pub fn within(&self, time: i64, [x, y, w, h]: [f64; 4]) -> Option<[f64; 4]> {
        let zoom = Self {
            center: [self.center[0] - x, self.center[1] - y],
            ..self.clone()
        };
        let [left, top, width, height] = zoom.crop(time, (w as u32, h as u32))?;
        Some([x + left, y + top, width, height])
    }

    /// The source rectangle [x, y, width, height] shown at `time`.
    pub fn crop(&self, time: i64, (w, h): (u32, u32)) -> Option<[f64; 4]> {
        if !self.span.contains(&time) {
            return None;
        }
        let ramp = |elapsed: i64, length: i64| {
            if elapsed >= length {
                1.
            } else {
                elapsed as f64 / length as f64
            }
        };
        let mut p =
            ramp(time - self.span.start, self.enter).min(ramp(self.span.end - time, self.exit));
        if self.smooth {
            p = p * p * (3. - 2. * p);
        }
        // Equal steps of a power look like a steady movement. The corner
        // follows the scale, so the frame never leaves the source.
        let scale = self.factor.powf(p);
        let share = (1. - 1. / scale) / (1. - 1. / self.factor);
        let side = |center: f64, length: u32| {
            let length = f64::from(length);
            let last =
                (center - length / self.factor / 2.).clamp(0., length - length / self.factor);
            (last * share, length / scale)
        };
        let ((x, width), (y, height)) = (side(self.center[0], w), side(self.center[1], h));
        Some([x, y, width, height])
    }
}

pub struct Timeline {
    segments: Vec<Segment>,
    /// The passages kept between two cuts, whatever their speeds.
    runs: Vec<Range<i64>>,
    duration: i64,
}

/// A speed gives fractions of a tick. They add up in this unit, so many passages never drift.
const FINE: i128 = 1 << 32;

impl Timeline {
    #[cfg(test)]
    pub fn from_cuts(source_duration: i64, cuts: &[Range<i64>]) -> Option<Self> {
        Self::new(source_duration, cuts, &[])
    }

    /// The caller keeps the original cut boundaries. To restore a cut, omit it
    /// from this list without changing the source times of any other cut.
    /// The speeds are valid, in order and apart.
    pub fn new(source_duration: i64, cuts: &[Range<i64>], speeds: &[Speed]) -> Option<Self> {
        let mut runs = Vec::new();
        let mut start = 0;
        for cut in cuts {
            if cut.start < start || cut.is_empty() || cut.end > source_duration {
                return None;
            }
            runs.push(start..cut.start);
            start = cut.end;
        }
        runs.push(start..source_duration);
        runs.retain(|run| !run.is_empty());
        let mut timeline = Self {
            segments: Vec::new(),
            runs,
            duration: 0,
        };
        let mut fine = 0;
        for run in timeline.runs.clone() {
            let mut at = run.start;
            let first = speeds.partition_point(|speed| speed.span.end <= run.start);
            for speed in speeds[first..].iter() {
                if speed.span.start >= run.end {
                    break;
                }
                let (start, end) = (speed.span.start.max(run.start), speed.span.end.min(run.end));
                timeline.keep(at..start, [(start, RECORDED)], false, &mut fine)?;
                timeline.keep(start..end, speed.paces(), speed.muted, &mut fine)?;
                at = end;
            }
            timeline.keep(at..run.end, [(run.end, RECORDED)], false, &mut fine)?;
        }
        (timeline.duration > 0).then_some(timeline)
    }

    /// A passage too short to show at its speed leaves no segment. `paces`: as `Speed::paces` gives them, also around it.
    fn keep(
        &mut self,
        source: Range<i64>,
        paces: impl IntoIterator<Item = (i64, i128)>,
        muted: bool,
        fine: &mut i128,
    ) -> Option<()> {
        let output = self.duration;
        let mut steps: Vec<Step> = Vec::new();
        let (mut from, mut at) = (source.start, source.start);
        for (end, pace) in paces {
            let end = end.min(source.end);
            if end <= at {
                continue;
            }
            let shown = self.duration;
            *fine += i128::from(end - at) * FINE * RECORDED / pace;
            self.duration = i64::try_from((*fine + FINE / 2) / FINE).ok()?;
            at = end;
            // Too short to show alone, it goes with the one after it.
            if shown < self.duration {
                steps.push((from..end, shown..self.duration));
                from = end;
            }
        }
        if let Some((last, _)) = steps.last_mut() {
            last.end = source.end;
            if steps.len() == 1 {
                steps.clear();
            }
            self.segments.push(Segment {
                source,
                output: output..self.duration,
                muted,
                steps,
            });
        }
        Some(())
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn runs(&self) -> &[Range<i64>] {
        &self.runs
    }

    /// The passage between two cuts that holds this segment.
    pub fn run(&self, segment: &Segment) -> Range<i64> {
        let index = self
            .runs
            .partition_point(|run| run.end <= segment.source.start);
        self.runs
            .get(index)
            .cloned()
            .unwrap_or(segment.source.clone())
    }

    pub fn duration(&self) -> i64 {
        self.duration
    }

    /// Whether a part of the film plays faster than recorded: it then has a rate of its own.
    pub fn faster(&self) -> bool {
        self.segments.iter().any(Segment::fast)
    }

    /// Excluded source events have no output time.
    pub fn output_at(&self, source: i64) -> Option<i64> {
        let index = self.segments.partition_point(|s| s.source.end <= source);
        let segment = self.segments.get(index)?;
        segment
            .source
            .contains(&source)
            .then(|| segment.output_of(source))
    }

    /// Where the film is once it has shown all that comes before `source`: for a cut, its join.
    pub fn reached(&self, source: i64) -> i64 {
        let index = self.segments.partition_point(|s| s.source.end <= source);
        self.segments.get(index).map_or(self.duration, |segment| {
            segment.output_of(source.max(segment.source.start))
        })
    }

    /// A join belongs to the segment that starts there.
    pub fn at(&self, output: i64) -> Option<&Segment> {
        let index = self.segments.partition_point(|s| s.output.end <= output);
        self.segments
            .get(index)
            .filter(|segment| segment.output.contains(&output))
    }

    pub fn source_at(&self, output: i64) -> Option<i64> {
        Some(self.at(output)?.source_of(output))
    }

    /// Where a source span shows, joins folded. None once it is all cut.
    pub fn shown(&self, source: &Range<i64>) -> Option<Range<i64>> {
        let mut parts = self.segments.iter().filter_map(|s| s.shown(source));
        let first = parts.next()?;
        Some(first.start..parts.next_back().map_or(first.end, |last| last.end))
    }

    /// The source span behind an output range, removed passages included.
    /// Two ranges that only touch give two spans that only touch.
    pub fn covered(&self, output: &Range<i64>) -> Option<Range<i64>> {
        if output.is_empty() {
            return None;
        }
        let start = self.source_at(output.start)?;
        let end = self.at(output.end - 1)?.source_of(output.end);
        Some(start..end.max(start + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::SECOND;

    #[test]
    fn privacy_spans_split_at_joins_and_cover_partial_samples() {
        let edit =
            Timeline::from_cuts(4 * SECOND, &[SECOND..2 * SECOND, 3 * SECOND..4 * SECOND]).unwrap();
        let [left, right] = edit.segments() else {
            panic!()
        };
        let across = SECOND - 1..2 * SECOND + 1;
        assert_eq!(left.muted_samples(&across, 48000), Some(47999..48000));
        assert_eq!(right.muted_samples(&across, 48000), Some(48000..48001));
        assert_eq!(right.muted_samples(&(SECOND..2 * SECOND), 48000), None);
    }

    #[test]
    fn a_zoom_reaches_each_corner_and_never_leaves_the_picture() {
        let size = (1920, 1080);
        for (center, corner) in [
            ([0., 0.], [0., 0.]),
            ([1920., 0.], [1440., 0.]),
            ([0., 1080.], [0., 810.]),
            ([1920., 1080.], [1440., 810.]),
        ] {
            for smooth in [false, true] {
                let zoom = Zoom {
                    span: 20 * SECOND..23 * SECOND,
                    center,
                    factor: 4.,
                    enter: SECOND,
                    exit: SECOND / 2,
                    smooth,
                    follow: None,
                    whole: false,
                };
                assert_eq!(zoom.crop(20 * SECOND - 1, size), None);
                assert_eq!(zoom.crop(23 * SECOND, size), None);
                let whole = [0., 0., 1920., 1080.];
                assert_eq!(zoom.crop(20 * SECOND, size), Some(whole));
                for held in [21 * SECOND, 22 * SECOND + SECOND / 2] {
                    let crop = zoom.crop(held, size).unwrap();
                    let expected = [corner[0], corner[1], 480., 270.];
                    for (a, b) in crop.iter().zip(expected) {
                        assert!((a - b).abs() < 1e-6, "{crop:?}");
                    }
                }
                let mut width = 1920.;
                for n in 0..=300 {
                    let time = 20 * SECOND + n * SECOND / 100;
                    let Some([x, y, w, h]) = zoom.crop(time, size) else {
                        assert_eq!(n, 300);
                        break;
                    };
                    assert!(x >= 0. && y >= 0. && x + w <= 1920.001 && y + h <= 1080.001);
                    assert!((w / h - 16. / 9.).abs() < 1e-6);
                    // In, then out: never back and forth.
                    assert!(if n <= 250 { w <= width } else { w >= width }, "{n}");
                    width = w;
                }
            }
        }
    }

    #[test]
    fn two_cuts_leave_25_seconds_and_restoring_the_first_leaves_27() {
        let cuts = [5 * SECOND..7 * SECOND, 16 * SECOND..19 * SECOND];
        let edit = Timeline::from_cuts(30 * SECOND, &cuts).unwrap();
        assert_eq!(edit.duration(), 25 * SECOND);
        assert_eq!(
            edit.segments(),
            [
                Segment {
                    source: 0..5 * SECOND,
                    output: 0..5 * SECOND,
                    muted: false,
                    steps: Vec::new(),
                },
                Segment {
                    source: 7 * SECOND..16 * SECOND,
                    output: 5 * SECOND..14 * SECOND,
                    muted: false,
                    steps: Vec::new(),
                },
                Segment {
                    source: 19 * SECOND..30 * SECOND,
                    output: 14 * SECOND..25 * SECOND,
                    muted: false,
                    steps: Vec::new(),
                },
            ]
        );
        for (start, end, join) in [(5, 7, 5), (16, 19, 14)] {
            assert_eq!(edit.source_at(join * SECOND - 1), Some(start * SECOND - 1));
            assert_eq!(edit.output_at(start * SECOND), None);
            assert_eq!(edit.output_at(end * SECOND - 1), None);
            assert_eq!(edit.source_at(join * SECOND), Some(end * SECOND));
            assert_eq!(edit.output_at(end * SECOND), Some(join * SECOND));
            assert_eq!(edit.source_at(join * SECOND + 1), Some(end * SECOND + 1));
        }
        assert_eq!(edit.output_at(17 * SECOND), None);
        for (source, output) in [(20, 15), (21, 16), (23, 18)] {
            assert_eq!(edit.output_at(source * SECOND), Some(output * SECOND));
        }

        let restored = Timeline::from_cuts(30 * SECOND, &cuts[1..]).unwrap();
        assert_eq!(restored.duration(), 27 * SECOND);
        assert_eq!(restored.output_at(6 * SECOND), Some(6 * SECOND));
        assert_eq!(restored.output_at(17 * SECOND), None);
        assert_eq!(restored.source_at(16 * SECOND), Some(19 * SECOND));
        assert_eq!(restored.output_at(21 * SECOND), Some(18 * SECOND));
    }

    #[test]
    fn every_subset_of_eight_ticks_round_trips_in_source_order() {
        for mask in 0..256 {
            let removed = |tick: &i64| mask & (1 << tick) != 0;
            let cuts: Vec<_> = (0..8).filter(removed).map(|t| t..t + 1).collect();
            let edit = Timeline::from_cuts(8, &cuts);
            if mask == 255 {
                assert!(edit.is_none());
                continue;
            }
            let edit = edit.unwrap();
            let mut output = 0;
            for source in 0..8 {
                if removed(&source) {
                    assert_eq!(edit.output_at(source), None);
                } else {
                    assert_eq!(edit.output_at(source), Some(output));
                    assert_eq!(edit.source_at(output), Some(source));
                    output += 1;
                }
            }
            assert_eq!(edit.duration(), output);
            assert_eq!(edit.source_at(output), None);
            assert_eq!(edit.output_at(8), None);
            assert_eq!(edit.source_at(-1), None);
            assert_eq!(edit.output_at(-1), None);
        }
    }

    #[test]
    fn pauses_are_removed_before_editing_active_time() {
        let pauses = [SECOND..4 * SECOND, 903 * SECOND..906 * SECOND];
        let active = Timeline::from_cuts(1806 * SECOND, &pauses).unwrap();
        assert_eq!(active.duration(), 1800 * SECOND);
        for (pause, resume, at) in [(1, 4, 1), (903, 906, 900)] {
            assert_eq!(active.output_at(pause * SECOND - 1), Some(at * SECOND - 1));
            assert_eq!(active.output_at(pause * SECOND), None);
            assert_eq!(active.output_at(resume * SECOND - 1), None);
            assert_eq!(active.output_at(resume * SECOND), Some(at * SECOND));
            assert_eq!(active.source_at(at * SECOND), Some(resume * SECOND));
        }
        let cut = 1798 * SECOND..1799 * SECOND;
        let edit = Timeline::from_cuts(active.duration(), std::slice::from_ref(&cut)).unwrap();
        let source = active.output_at(1805 * SECOND).unwrap();
        assert_eq!(edit.output_at(source), Some(1798 * SECOND));
    }

    #[test]
    fn invalid_cuts_and_empty_results_are_rejected() {
        assert!(Timeline::from_cuts(0, &[]).is_none());
        assert!(Timeline::from_cuts(-1, &[]).is_none());
        for (start, end) in [(-1, 1), (1, 1), (3, 2), (9, 11), (0, 10)] {
            assert!(Timeline::from_cuts(10, std::slice::from_ref(&(start..end))).is_none());
        }
        assert!(Timeline::from_cuts(10, &[3..5, 4..6]).is_none());
        assert!(Timeline::from_cuts(10, &[5..7, 1..3]).is_none());
    }

    #[test]
    fn late_seeks_preserve_single_ticks_without_overflow() {
        let end = i64::MAX;
        let edit = Timeline::from_cuts(end, &[0..1, 7200 * SECOND..7201 * SECOND]).unwrap();
        assert_eq!(edit.duration(), end - SECOND - 1);
        assert_eq!(edit.output_at(end - 1), Some(end - SECOND - 2));
        assert_eq!(edit.source_at(end - SECOND - 2), Some(end - 1));
        assert_eq!(edit.output_at(i64::MIN), None);
        assert_eq!(edit.source_at(i64::MIN), None);
    }
    fn speed(span: Range<i64>, percent: u16) -> Speed {
        Speed {
            span,
            percent,
            muted: false,
            enter: 0,
            exit: 0,
        }
    }

    #[test]
    fn four_seconds_twice_as_fast_leave_23_and_every_track_agrees() {
        let cuts = [5 * SECOND..7 * SECOND, 16 * SECOND..19 * SECOND];
        let fast = [speed(8 * SECOND..12 * SECOND, 200)];
        let edit = Timeline::new(30 * SECOND, &cuts, &fast).unwrap();
        assert_eq!(edit.duration(), 23 * SECOND);
        for (source, output) in [(7, 5), (8, 6), (10, 7), (12, 8), (21, 14), (23, 16)] {
            assert_eq!(edit.output_at(source * SECOND), Some(output * SECOND));
            assert_eq!(edit.source_at(output * SECOND), Some(source * SECOND));
        }
        assert_eq!(edit.output_at(17 * SECOND), None);
        assert_eq!(edit.reached(16 * SECOND), 12 * SECOND);
        // Its limits are no cut: the picture goes on through them.
        assert_eq!(
            edit.runs(),
            [
                0..5 * SECOND,
                7 * SECOND..16 * SECOND,
                19 * SECOND..30 * SECOND
            ]
        );
        // A cut across a limit only takes its part of the passage.
        let cut = 10 * SECOND..14 * SECOND;
        let edit = Timeline::new(30 * SECOND, std::slice::from_ref(&cut), &fast).expect("a film");
        assert_eq!(edit.duration(), 25 * SECOND);
        assert_eq!(edit.output_at(14 * SECOND), Some(9 * SECOND));
        // The protected sound follows, rounded outwards.
        let across = 9 * SECOND + 1..15 * SECOND;
        let muted = |s: &Segment| s.muted_samples(&across, 48000);
        let muted: Vec<_> = edit.segments().iter().filter_map(muted).collect();
        assert_eq!(muted, [408_000..432_000, 432_000..480_000]);
    }

    #[test]
    fn any_speed_goes_there_and_back_and_never_drifts() {
        for percent in [25, 30, 75, 133, 150, 700, 1600] {
            let edit = Timeline::new(1000, &[], &[speed(100..900, percent)]).unwrap();
            let slow = percent < 100;
            let mut before = -1;
            for n in 0..edit.duration() {
                let source = edit.source_at(n).unwrap();
                assert!(source >= before && source < 1000, "{percent} {n}");
                before = source;
                if !slow {
                    assert_eq!(edit.output_at(source), Some(n), "{percent}");
                }
            }
            if slow {
                for source in 0..1000 {
                    let output = edit.output_at(source).unwrap();
                    assert_eq!(edit.source_at(output), Some(source), "{percent}");
                }
            }
            // Two items that touch on the ruler never share a tick of the source.
            for join in 1..edit.duration() {
                let left = edit.covered(&(0..join)).unwrap();
                let right = edit.covered(&(join..edit.duration())).unwrap();
                assert!(left.end <= right.start.max(1), "{percent} {join}");
                if !slow {
                    assert_eq!(edit.shown(&left), Some(0..join), "{percent}");
                }
            }
        }
        // Three thousand passages whose lengths all have a remainder.
        let speeds: Vec<_> = (0..3000)
            .map(|n| speed(n * 1000..n * 1000 + 500, 300))
            .collect();
        let edit = Timeline::new(3_000_000, &[], &speeds).unwrap();
        assert_eq!(edit.duration(), 1_500_000 + 500_000);
        assert!(edit
            .segments()
            .iter()
            .skip(1)
            .step_by(2)
            .all(Segment::steady));
    }

    #[test]
    fn a_ramp_goes_from_one_speed_to_the_other_and_back_without_a_jump() {
        let ramped = |span: Range<i64>, percent, enter, exit| Speed {
            enter,
            exit,
            ..speed(span, percent)
        };
        for percent in [25, 200, 800, 1600] {
            let fast = ramped(10 * SECOND..20 * SECOND, percent, 2 * SECOND, 3 * SECOND);
            let edit = Timeline::new(30 * SECOND, &[], std::slice::from_ref(&fast)).unwrap();
            let [_, segment, _] = edit.segments() else {
                panic!()
            };
            // The time a ramp takes: its length times the mean of 1 / speed.
            let ratio = f64::from(percent) / 100.;
            let mean = (1. - 1. / ratio) / ratio.ln();
            let length = (5. / ratio + 5. * mean) * SECOND as f64;
            let shown = (segment.output.end - segment.output.start) as f64;
            assert!((shown / length - 1.).abs() < 1e-3, "{percent}");
            let paces: Vec<_> = segment
                .steps()
                .map(|(from, to)| (from.end - from.start) as f64 / (to.end - to.start) as f64)
                .collect();
            let (low, high) = (ratio.min(1.), ratio.max(1.));
            assert!(paces.iter().all(|pace| (low..=high).contains(pace)));
            for pair in [1.]
                .iter()
                .chain(&paces)
                .chain(&[1.])
                .collect::<Vec<_>>()
                .windows(2)
            {
                assert!((pair[1] / pair[0]).ln().abs() < 0.1, "{percent} {pair:?}");
            }
            // The steps follow one another in both clocks.
            let steps: Vec<_> = segment.steps().collect();
            assert!(steps
                .windows(2)
                .all(|w| w[0].0.end == w[1].0.start && w[0].1.end == w[1].1.start));
        }
        // A cut takes its part of a ramp, and the rest of it plays as before.
        let fast = [ramped(0..8 * SECOND, 400, 4 * SECOND, 4 * SECOND)];
        let whole = Timeline::new(8 * SECOND, &[], &fast).unwrap();
        let cut = 2 * SECOND + 7..6 * SECOND;
        let edit = Timeline::new(8 * SECOND, std::slice::from_ref(&cut), &fast).unwrap();
        assert_eq!(
            edit.output_at(cut.start - 1),
            whole.output_at(cut.start - 1)
        );
        let left = |edit: &Timeline, at| edit.duration() - edit.output_at(at).unwrap();
        assert!((left(&edit, 7 * SECOND) - left(&whole, 7 * SECOND)).abs() <= 1);
    }

    #[test]
    fn a_ramp_of_any_length_goes_there_and_back() {
        for percent in [25, 99, 101, 150, 700, 1600] {
            for (enter, exit) in [(1, 0), (0, 1), (5, 40), (400, 400), (800, 0), (33, 767)] {
                let one = Speed {
                    enter,
                    exit,
                    ..speed(100..900, percent)
                };
                assert!(one.valid(1000));
                let edit = Timeline::new(1000, &[], &[one]).unwrap();
                let said = format!("{percent} {enter} {exit}");
                for n in 0..edit.duration() {
                    let source = edit.source_at(n).unwrap();
                    assert!((0..1000).contains(&source), "{said}");
                    if percent > 100 {
                        assert_eq!(edit.output_at(source), Some(n), "{said}");
                    }
                }
                for source in 0..1000 {
                    let output = edit.output_at(source).unwrap();
                    if percent < 100 {
                        assert_eq!(edit.source_at(output), Some(source), "{said}");
                    }
                }
                for join in 1..edit.duration() {
                    let left = edit.covered(&(0..join)).unwrap();
                    let right = edit.covered(&(join..edit.duration())).unwrap();
                    assert!(left.end <= right.start.max(1), "{said} {join}");
                }
            }
        }
        for (enter, exit) in [(-1, 0), (0, -1), (401, 400), (i64::MAX, i64::MAX), (-5, 9)] {
            let forged = Speed {
                enter,
                exit,
                ..speed(100..900, 200)
            };
            assert!(!forged.valid(1000), "{enter} {exit}");
        }
    }

    #[test]
    fn a_passage_too_short_or_too_slow_to_show_breaks_nothing() {
        let edit = Timeline::new(100, &[], &[speed(50..51, 1600)]).unwrap();
        assert_eq!((edit.duration(), edit.output_at(50)), (99, None));
        assert_eq!(edit.reached(50), 50);
        assert_eq!(edit.runs(), std::slice::from_ref(&(0..100)));
        assert!(Timeline::new(1, &[], &[speed(0..1, 1600)]).is_none());
        assert!(Timeline::new(i64::MAX, &[], &[speed(0..i64::MAX, 25)]).is_none());
    }

    #[test]
    fn ramps_that_no_longer_fit_shrink_together() {
        assert_eq!(fitted(&(5..15), 4, 6), (4, 6));
        assert_eq!(fitted(&(0..7), 5, 5), (3, 3));
        assert_eq!(fitted(&(0..1), i64::MAX, i64::MAX), (0, 0));
        assert_eq!(fitted(&(0..1), -5, 9), (-5, 9));
    }
}
