//! QPC dates are in 100 ns units for both graphics capture and WASAPI.
use crate::audio::{Packet, CHANNELS};
use crate::media::{RATE, SECOND};
use std::collections::VecDeque;

pub(super) fn nearest(ticks: i64, rate: u32) -> i64 {
    ((i128::from(ticks) * i128::from(rate) + i128::from(SECOND / 2)).div_euclid(i128::from(SECOND)))
        as i64
}

#[derive(Default)]
pub(super) struct ActiveTime {
    // Only unfinished audio may still receive packets from a previous run.
    spans: VecDeque<Span>,
    pub elapsed: i64,
}

struct Span {
    start: i64,
    base: i64,
    end: Option<i64>,
}

impl ActiveTime {
    pub fn running(&self) -> bool {
        self.spans.back().is_some_and(|s| s.end.is_none())
    }

    pub fn start(&mut self, at: i64) -> Result<(), String> {
        if at < 0
            || self.running()
            || self.spans.len() >= 64
            || self.spans.back().is_some_and(|s| s.end > Some(at))
        {
            return Err("invalid recording start".into());
        }
        self.spans.push_back(Span {
            start: at,
            base: self.elapsed,
            end: None,
        });
        Ok(())
    }

    pub fn active_at(&self, at: i64) -> Option<i64> {
        self.spans
            .back()
            .filter(|s| s.end.is_none() && at >= s.start)
            .map(|s| s.base + (at - s.start))
    }

    pub fn pause(&mut self, at: i64) -> Result<(), String> {
        self.elapsed = self.active_at(at).ok_or("invalid recording pause")?;
        self.spans.back_mut().ok_or("no recording")?.end = Some(at);
        Ok(())
    }

    pub fn prune(&mut self, written: i64) {
        while self.spans.front().is_some_and(|s| {
            s.end
                .is_some_and(|end| nearest(s.base + (end - s.start), RATE) <= written)
        }) {
            self.spans.pop_front();
        }
    }
}

#[derive(Default)]
pub(super) struct Sound {
    // Frame zero is the first sample the writer has not committed yet.
    pub samples: VecDeque<[i16; CHANNELS]>,
    // Original dates on the active clock, before jitter compensation.
    dates: VecDeque<i64>,
    previous: Option<(u64, i64)>,
    phase_error: i64,
    measured: i64,
}

impl Sound {
    pub fn clip_at(&mut self, end: i64) {
        for (frame, date) in self.samples.iter_mut().zip(&self.dates) {
            if *date >= end {
                *frame = [0; CHANNELS];
            }
        }
    }

    pub fn pause(&mut self, remaining: i64) {
        self.samples.truncate(remaining.max(0) as usize);
        self.dates.truncate(self.samples.len());
        self.previous = None;
        self.phase_error = 0;
        self.measured = 0;
    }

    pub fn put(&mut self, clock: &ActiveTime, written: i64, packet: Packet) {
        let frames = packet.stereo.as_chunks::<CHANNELS>().0;
        for span in &clock.spans {
            // Clip in source time first, even for a packet delivered after resume.
            let index = |at: i64| {
                let delta = i128::from(at.saturating_sub(packet.at));
                ((delta * i128::from(RATE) + i128::from(SECOND - 1)) / i128::from(SECOND))
                    .clamp(0, frames.len() as i128) as usize
            };
            let first = index(span.start);
            let last = span.end.map_or(frames.len(), index);
            if first >= last {
                continue;
            }
            // Compare each packet to the shared clock. A hole in device
            // positions stays silent.
            let origin = nearest(span.base, RATE);
            let start = nearest(span.base + (packet.at - span.start), RATE);
            let mut from = (start + first as i64).max(origin);
            let mut to = start + last as i64;
            let active_end = span
                .end
                .map(|end| nearest(span.base + (end - span.start), RATE));
            if let Some(end) = active_end {
                to = to.min(end);
            }
            // A continuous device counter is sample accurate. Re-anchoring
            // every packet to a noisy timestamp tears the waveform. Smooth
            // small clock errors over 100 ms and slew at most one sample.
            // A gap, an explicit discontinuity or a clock jump starts anew.
            let contiguous = self.previous.filter(|&(position, edge)| {
                !packet.discontinuity
                    && position == packet.position
                    && first == 0
                    && edge >= origin.max(written)
                    && edge.abs_diff(from) <= u64::from(RATE / 200)
            });
            if let Some((_, edge)) = contiguous {
                let error = from - edge;
                let count = to - from;
                from = edge;
                self.phase_error += error * count;
                self.measured += count;
                to = edge + count;
                if self.measured >= i64::from(RATE / 10) {
                    if self.phase_error.abs() * 2 >= self.measured {
                        to += self.phase_error.signum();
                    }
                    self.phase_error = 0;
                    self.measured = 0;
                }
                if let Some(end) = active_end {
                    to = to.min(end);
                }
            } else {
                // A short run can end before the averaging window. Extend
                // its last sample only if the device counter confirms a
                // one-sample timing gap in addition to the missing data.
                if let Some((position, edge)) = self.previous {
                    if !packet.discontinuity
                        && position < packet.position
                        && self.measured > 0
                        && self.phase_error == self.measured
                        && edge - written == self.samples.len() as i64
                        && u64::try_from(from - edge - 1) == Ok(packet.position - position)
                        && self.samples.len() < RATE as usize
                    {
                        if let (Some(&sample), Some(&date)) =
                            (self.samples.back(), self.dates.back())
                        {
                            self.samples.push_back(sample);
                            self.dates.push_back(date);
                        }
                    }
                }
                self.phase_error = 0;
                self.measured = 0;
            }
            self.previous = Some((packet.position.saturating_add(last as u64), to));
            if to <= written || to <= from || to - written > i64::from(RATE) {
                continue;
            }
            let end = (to - written) as usize;
            if self.samples.len() < end {
                self.samples.resize(end, [0; CHANNELS]);
                self.dates.resize(end, -1);
            }
            for n in from.max(written)..to {
                let i = (n - from) as usize * (last - first) / (to - from) as usize;
                self.samples[(n - written) as usize] = frames[first + i];
                self.dates[(n - written) as usize] = span.base
                    + (packet.at - span.start)
                    + crate::media::boundary((first + i) as i64, RATE);
            }
        }
    }

    pub fn take(&mut self, frames: usize) -> Vec<i16> {
        self.dates.drain(..frames.min(self.dates.len()));
        let mut out: Vec<_> = self
            .samples
            .drain(..frames.min(self.samples.len()))
            .flatten()
            .collect();
        out.resize(frames * CHANNELS, 0);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::boundary;

    #[test]
    fn project_review_contiguous_clock_drift_survives_timestamp_jitter() {
        for fps in [30, 60] {
            for second in [1, 3599, 3600, 7199, 7200, 7201] {
                let mut clock = ActiveTime::default();
                clock.start(0).unwrap();
                let start = nearest(boundary(second * i64::from(fps), fps), RATE);
                let pc = start + start / 10_000;
                let mut sound = Sound::default();
                let mut written = start - 480;
                let mut peak = 0;
                let mut corrections = 0;
                // Two seconds at +100 ppm. Only the dates wobble by one
                // sample either way. No device position is ever skipped.
                for n in 0..200 {
                    let position = pc + n * 480;
                    let date = position * SECOND * 10 / 480_048;
                    let jitter = [0, 1, 0, -1][n as usize % 4];
                    let mut p = packet(date + boundary(jitter, RATE), position as u64, 1);
                    p.stereo[0..2].fill(2);
                    let before = sound.samples.len();
                    sound.put(&clock, written, p);
                    let added = sound.samples.len() - before;
                    corrections += usize::from(n > 0 && added != 480);
                    let marker = sound.samples.iter().rposition(|s| *s == [2, 2]).unwrap();
                    peak = peak.max((written + marker as i64).abs_diff(nearest(date, RATE)));
                    sound.take(480);
                    written += 480;
                }
                println!("{fps} fps {second}s: {corrections} corrections, peak {peak} samples");
                assert!((8..=11).contains(&corrections));
                assert!(peak <= 1);
            }
        }
    }

    fn packet(at: i64, position: u64, value: i16) -> Packet {
        Packet {
            at,
            position,
            discontinuity: false,
            stereo: vec![value; 960],
        }
    }

    #[test]
    fn project_recording_clips_both_edges_and_leaves_packet_loss_silent() {
        let mut clock = ActiveTime::default();
        clock.start(0).unwrap();
        let mut sound = Sound::default();
        let written = 48_000 - 480;
        sound.put(&clock, written, packet(SECOND - 50_000, 0, 3));
        clock.pause(SECOND).unwrap();
        sound.pause(480);
        assert_eq!(sound.samples.len(), 480);
        clock.start(4 * SECOND).unwrap();
        sound.put(&clock, written, packet(2 * SECOND, 480, 99));
        sound.put(&clock, written, packet(4 * SECOND - 50_000, 960, 5));
        sound.put(&clock, written, packet(4 * SECOND + 150_000, 1920, 6));
        let pcm = sound.take(1680);
        assert_eq!(
            pcm,
            [
                vec![0; 480],
                vec![3; 480],
                vec![5; 480],
                vec![0; 960],
                vec![6; 960]
            ]
            .concat()
        );
        sound.put(&clock, written, packet(10 * SECOND, 2400, 7));
        assert!(sound.samples.is_empty());
        clock.prune(48_000);
        assert_eq!(clock.spans.len(), 1);
    }

    #[test]
    fn project_recording_preserves_initial_offset_and_reconciles_only_contiguous_data() {
        let mut clock = ActiveTime::default();
        clock.start(SECOND).unwrap();
        let mut sound = Sound::default();
        sound.put(&clock, 0, packet(SECOND + 100_000, 0, 1));
        sound.put(&clock, 0, packet(SECOND + 200_208, 480, 2));
        sound.put(&clock, 0, packet(SECOND + 300_417, 961, 3));
        let mut last = packet(SECOND + 400_625, 1441, 4);
        last.discontinuity = true;
        sound.put(&clock, 0, last);
        let pcm = sound.take(2403);
        assert_eq!(
            pcm,
            [
                vec![0; 960],
                vec![1; 960],
                vec![2; 962],
                vec![0; 2],
                vec![3; 960],
                vec![0; 2],
                vec![4; 960]
            ]
            .concat()
        );
    }

    #[test]
    fn project_recording_late_jitter_cannot_cross_the_active_pause_boundary() {
        let mut clock = ActiveTime::default();
        clock.start(SECOND).unwrap();
        clock.pause(SECOND + 190_000).unwrap();
        clock.start(4 * SECOND).unwrap();
        let mut sound = Sound::default();
        // Contiguous late packets with 1 ms timestamp jitter. Only the
        // first 19 ms of the active timeline belong to the previous run.
        sound.put(&clock, 0, packet(SECOND, 0, 3));
        sound.put(&clock, 0, packet(SECOND + 90_000, 480, 5));
        let pcm = sound.take(960);
        assert!(pcm[..960].iter().all(|&s| s == 3));
        assert!(pcm[960..1824].iter().all(|&s| s == 5));
        assert!(pcm[1824..].iter().all(|&s| s == 0));
    }

    #[test]
    fn project_recording_keeps_a_continuous_tone_through_timestamp_jitter() {
        let mut clock = ActiveTime::default();
        clock.start(0).unwrap();
        let mut sound = Sound::default();
        let mut expected = Vec::new();
        // The device delivered every sample in order. Only its correlation
        // to the performance counter wobbles, by up to one millisecond.
        for (i, jitter) in [0, 9, -18, 30, -40, 48, -22, 12, -9, 15]
            .into_iter()
            .enumerate()
        {
            let first = i * 480;
            let mut p = packet(boundary(first as i64 + jitter, RATE), first as u64, 0);
            for (j, pair) in p
                .stereo
                .as_chunks_mut::<CHANNELS>()
                .0
                .iter_mut()
                .enumerate()
            {
                let phase = (first + j) as f64 * 1800. * std::f64::consts::TAU / f64::from(RATE);
                pair.fill((1500. * phase.sin()) as i16);
            }
            expected.extend_from_slice(&p.stereo);
            sound.put(&clock, 0, p);
        }
        let actual = sound.take(4800);
        let amplitude = crate::media::tests::tone_strength(&actual, 1800.) / (2400. * 32768.);
        assert!(amplitude > 0.03, "1800 Hz amplitude {amplitude}");
        assert_eq!(actual, expected);
    }

    #[test]
    fn project_recording_corrects_drift_at_both_rates() {
        for fps in [30, 60] {
            let mut clock = ActiveTime::default();
            clock.start(SECOND).unwrap();
            for second in [1, 3599, 3600, 3601, 7199, 7200, 7201, 7202] {
                let wall = (second + 1) * SECOND;
                let active = clock.active_at(wall).unwrap();
                assert_eq!(active, boundary(second * i64::from(fps), fps));
                let mic = second * i64::from(RATE);
                let pc = mic + mic / 10_000;
                let mut sound = Sound::default();
                // The device clock has run at 48,004.8 Hz since the start.
                // Derive the date from the device counter, not the marker.
                let at = SECOND + (pc * SECOND * 10 / 480_048);
                sound.put(&clock, mic - 480, packet(at, pc as u64, 1));
                let pcm = sound.take(960);
                let index = pcm.iter().position(|&s| s != 0).unwrap() as i64 / 2;
                assert!(index.abs_diff(480) <= 1);
                if second == 7201 {
                    assert_eq!(pc - mic, 34_564);
                    println!(
                        "{fps} fps at {second}s: injected {} samples, residual {}",
                        pc - mic,
                        index - 480
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "local scenario file"]
    fn project_recording_replays_dated_events() {
        let path = std::env::var_os("KEENSHOT_TEST_SCENARIOS").unwrap();
        let data: Vec<serde_json::Value> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(data.len(), 6);
        for case in data {
            let fps = case["fps"].as_u64().unwrap() as u32;
            let mut clock = ActiveTime::default();
            clock.start(0).unwrap();
            let mut pauses = case["pauses"].as_array().unwrap().iter().peekable();
            let events = case["events"].as_array().unwrap();
            for event in events {
                let wall = event["wall"].as_i64().unwrap();
                if let Some(p) = pauses.next_if(|p| p["resume"].as_i64().unwrap() <= wall) {
                    let pause = p["pause"].as_i64().unwrap();
                    let resume = p["resume"].as_i64().unwrap();
                    clock.pause(pause).unwrap();
                    assert_eq!(clock.active_at(pause), None);
                    clock.start(resume).unwrap();
                    let written = nearest(clock.elapsed, RATE) - 480;
                    for p in p["packets"].as_array().unwrap() {
                        assert!(p["received"].as_i64().unwrap() > resume);
                        let mut sound = Sound::default();
                        let packet = packet(p["time"].as_i64().unwrap(), 0, 1);
                        assert_eq!(
                            packet.stereo.len() as i64 / 2,
                            p["frames"].as_i64().unwrap()
                        );
                        sound.put(&clock, written, packet);
                        let kept = sound.samples.iter().filter(|s| **s == [1, 1]).count();
                        assert_eq!(kept as u64, p["keep"].as_u64().unwrap());
                        println!("pause {pause}, received {}: kept {kept}", p["received"]);
                    }
                }
                let active = clock.active_at(wall).unwrap();
                assert_eq!(active, event["active"].as_i64().unwrap());
                assert_eq!(boundary(event["frame"].as_i64().unwrap(), fps), active);
                let sample = nearest(active, RATE);
                assert_eq!(sample, event["mic"].as_i64().unwrap());
                let pc = event["pc"].as_i64().unwrap();
                let at = wall - active
                    + pc * SECOND * 10 / (480_000 + case["ppm"].as_i64().unwrap() * 48 / 100);
                let mut sound = Sound::default();
                sound.put(&clock, sample - 480, packet(at, pc as u64, 1));
                let marker = sound.samples.iter().position(|s| *s == [1, 1]).unwrap();
                assert!(marker.abs_diff(480) <= 1);
            }
            assert!(pauses.next().is_none());
            println!(
                "{fps} fps, {} ticks, {} events",
                case["duration"],
                events.len()
            );
        }
    }
}
