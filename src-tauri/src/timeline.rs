//! Ordered, half-open intervals in 100 ns units, shared by every track.

use std::ops::Range;

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq)]
pub struct Segment {
    pub source: Range<i64>,
    pub output: Range<i64>,
}

impl Segment {
    /// Round a protected span outwards on the global output sample grid.
    pub fn muted_samples(&self, span: &Range<i64>, rate: u32) -> Option<Range<usize>> {
        let start = span.start.max(self.source.start);
        let end = span.end.min(self.source.end);
        if start >= end {
            return None;
        }
        let position =
            |t| i128::from(self.output.start + (t - self.source.start)) * i128::from(rate);
        let second = i128::from(crate::media::SECOND);
        Some((position(start) / second) as usize..((position(end) + second - 1) / second) as usize)
    }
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
    duration: i64,
}

impl Timeline {
    /// The caller keeps the original cut boundaries. To restore a cut, omit it
    /// from this list without changing the source times of any other cut.
    pub fn from_cuts(source_duration: i64, cuts: &[Range<i64>]) -> Option<Self> {
        let mut timeline = Self {
            segments: Vec::new(),
            duration: 0,
        };
        let mut start = 0;
        for cut in cuts {
            if cut.start < start || cut.is_empty() || cut.end > source_duration {
                return None;
            }
            timeline.keep(start..cut.start);
            start = cut.end;
        }
        timeline.keep(start..source_duration);
        (timeline.duration > 0).then_some(timeline)
    }

    fn keep(&mut self, source: Range<i64>) {
        if source.is_empty() {
            return;
        }
        let start = self.duration;
        // The kept intervals are disjoint, so their sum fits the source duration.
        self.duration += source.end - source.start;
        self.segments.push(Segment {
            source,
            output: start..self.duration,
        });
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn duration(&self) -> i64 {
        self.duration
    }

    /// Excluded source events have no output time.
    pub fn output_at(&self, source: i64) -> Option<i64> {
        let index = self.segments.partition_point(|s| s.source.end <= source);
        let segment = self.segments.get(index)?;
        segment
            .source
            .contains(&source)
            .then(|| segment.output.start + (source - segment.source.start))
    }

    /// A join belongs to the segment that starts there.
    pub fn source_at(&self, output: i64) -> Option<i64> {
        let index = self.segments.partition_point(|s| s.output.end <= output);
        let segment = self.segments.get(index)?;
        segment
            .output
            .contains(&output)
            .then(|| segment.source.start + (output - segment.output.start))
    }

    /// Where a source span shows, joins folded. None once it is all cut.
    pub fn shown(&self, source: &Range<i64>) -> Option<Range<i64>> {
        let mut parts = self.segments.iter().filter_map(|s| {
            let start = source.start.max(s.source.start);
            let end = source.end.min(s.source.end);
            let offset = s.output.start - s.source.start;
            (start < end).then(|| start + offset..end + offset)
        });
        let first = parts.next()?;
        Some(first.start..parts.next_back().map_or(first.end, |last| last.end))
    }

    /// The source span behind an output range, removed passages included.
    pub fn covered(&self, output: &Range<i64>) -> Option<Range<i64>> {
        if output.is_empty() {
            return None;
        }
        Some(self.source_at(output.start)?..self.source_at(output.end - 1)? + 1)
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
                },
                Segment {
                    source: 7 * SECOND..16 * SECOND,
                    output: 5 * SECOND..14 * SECOND,
                },
                Segment {
                    source: 19 * SECOND..30 * SECOND,
                    output: 14 * SECOND..25 * SECOND,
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
}
