//! Ordered, half-open intervals in 100 ns units, shared by every track.

use std::ops::Range;

#[derive(Debug, PartialEq, Eq)]
pub struct Segment {
    pub source: Range<i64>,
    pub output: Range<i64>,
}

#[cfg(test)]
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
