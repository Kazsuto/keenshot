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
    previous: Option<(u64, i64)>,
}

impl Sound {
    pub fn pause(&mut self, remaining: i64) {
        self.samples.truncate(remaining.max(0) as usize);
        self.previous = None;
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
            // Re-anchor every packet to the shared clock, never to the number
            // of samples received. A hole in device positions stays silent.
            let origin = nearest(span.base, RATE);
            let start = nearest(span.base + (packet.at - span.start), RATE);
            let mut from = (start + first as i64).max(origin);
            let mut to = start + last as i64;
            if let Some(end) = span.end {
                to = to.min(nearest(span.base + (end - span.start), RATE));
            }
            // Reconcile single-sample drift only on consecutive device data.
            // Stretch or shorten the current packet without moving its end.
            if let Some((position, edge)) = self.previous {
                if !packet.discontinuity
                    && position == packet.position
                    && first == 0
                    && edge >= origin
                    && edge.abs_diff(from) == 1
                {
                    from = edge;
                }
            }
            self.previous = Some((packet.position.saturating_add(last as u64), to));
            if to <= written || to <= from || to - written > i64::from(RATE) {
                continue;
            }
            let end = (to - written) as usize;
            if self.samples.len() < end {
                self.samples.resize(end, [0; CHANNELS]);
            }
            for n in from.max(written)..to {
                let i = (n - from) as usize * (last - first) / (to - from) as usize;
                self.samples[(n - written) as usize] = frames[first + i];
            }
        }
    }

    pub fn take(&mut self, frames: usize) -> Vec<i16> {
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
