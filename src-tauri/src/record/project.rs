//! Private recording trial. The caller supplies frames and Windows dates,
//! and decides whether to proceed if a requested input failed to open.
#[cfg(test)]
mod chart;
pub(crate) mod live;
pub(crate) mod pointer;
mod sync;
use self::sync::{nearest, ActiveTime, Sound};
use super::*;
use crate::media::boundary;
use crate::video_project::{storage::Storage, Role, SOURCE};

fn role(input: &Input) -> Role {
    match input {
        Input::Mic(_) => Role::Microphone,
        Input::System => Role::System,
    }
}

struct Track {
    input: Input,
    endpoint: Option<String>,
    source: Option<Source>,
    sound: Sound,
}

pub(crate) struct Take<'a> {
    storage: &'a Storage<'a>,
    id: u128,
    writer: Writer,
    sources: Vec<Track>,
    roles: Vec<(u32, Role)>,
    channels: u32,
    written: i64,
    bytes: usize,
    fps: u32,
    next: i64,
    picture_slot: i64,
    previous: Option<Vec<u8>>,
    acquisition: Option<(u64, i64)>,
    armed: bool,
    clock: ActiveTime,
    last: i64,
    pointer: pointer::Journal,
}

impl<'a> Take<'a> {
    // Pass Source::timed for live audio. A request never enables an input
    // just because it was used in a previous recording.
    pub fn begin(
        storage: &'a Storage,
        request: &Request,
        settings: &Settings,
        estimate: u64,
        mut start: impl FnMut(Input, Option<String>) -> Result<Source, String>,
        mut missing: impl FnMut(Role, String) -> Result<(), String>,
    ) -> Result<Self, String> {
        let (x, y, right, bottom) = request.rect;
        let source = (right.saturating_sub(x) & !1, bottom.saturating_sub(y) & !1);
        if request.agent.is_some()
            || request.gif
            || source.0 == 0
            || source.1 == 0
            || !matches!(settings.video_fps, 30 | 60)
        {
            return Err("invalid manual project take".into());
        }
        let size = output_size(source, request.scale, settings);
        let bytes = (source.0 as usize)
            .checked_mul(source.1 as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("invalid frame size")?;
        let sources = open_sources(
            request.mic,
            request.system,
            settings,
            |input| start(input, None),
            |input, error| missing(role(input), error),
        )?;
        let channels = if settings.audio_mono { 1 } else { 2 };
        let tracks = track_layout(sources.len(), true, channels);
        let (id, folder) = storage.begin(estimate)?;
        let writer = Writer::create(
            &folder.join(SOURCE),
            source,
            size,
            settings.video_fps.into(),
            &tracks,
            media::SCREEN_BPP,
        )?;
        let roles = writer
            .audio_ids()?
            .into_iter()
            .zip(sources.iter().map(|pending| role(&pending.input)))
            .collect::<Vec<_>>();
        storage.note_manual_take(id, &roles)?;
        Ok(Self {
            storage,
            id,
            writer,
            sources: sources
                .into_iter()
                .map(|pending| Track {
                    input: pending.input,
                    endpoint: Some(pending.source.endpoint.clone()),
                    source: Some(pending.source),
                    sound: Sound::default(),
                })
                .collect(),
            roles,
            channels,
            written: 0,
            bytes,
            fps: settings.video_fps.into(),
            next: 0,
            picture_slot: 0,
            previous: None,
            acquisition: None,
            armed: true,
            clock: ActiveTime::default(),
            last: -1,
            pointer: pointer::Journal::new(request.rect, source, size),
        })
    }

    fn poll(&mut self, mut lost: impl FnMut(Role)) {
        for track in &mut self.sources {
            if let Some(source) = &track.source {
                for packet in source.packets() {
                    track.sound.put(&self.clock, self.written, packet);
                }
                if source.lost() {
                    lost(role(&track.input));
                    track.source = None;
                    track.endpoint = None;
                }
            }
        }
    }

    fn write_to(&mut self, until: i64) -> Result<(), String> {
        let target = nearest(until.max(0), RATE);
        while self.written < target && !self.sources.is_empty() {
            let next = target.min(self.written + i64::from(RATE / 10));
            let at = boundary(self.written, RATE);
            for (index, track) in self.sources.iter_mut().enumerate() {
                let samples = track.sound.take((next - self.written) as usize);
                let pcm = if self.channels == 1 {
                    mix(&[samples], 1)
                } else {
                    samples
                };
                self.writer
                    .audio_for(index, &pcm, at, boundary(next, RATE) - at)?;
            }
            self.written = next;
        }
        self.clock.prune(target);
        Ok(())
    }

    pub fn active_at(&self, at: i64) -> Option<i64> {
        self.clock.active_at(at)
    }

    // The caller owns Grabbing and drops it on pause or error. Pass a new
    // Latest after each resume, once first_frame has returned (even on timeout).
    pub fn frame(
        &mut self,
        latest: &Latest,
        now: i64,
        lost: impl FnMut(Role),
    ) -> Result<(), String> {
        if !self.armed || now < self.last {
            return Err("recording is paused or time went backwards".into());
        }
        let Some((number, at, pixels)) = capture_frame(latest, self.bytes, now, self.acquisition)
            .filter(|(_, at, _)| {
                if self.clock.running() {
                    self.active_at(*at).is_some()
                } else {
                    *at >= self.last
                }
            })
        else {
            self.pause(now, lost)?;
            return Err("no valid video frame".into());
        };
        if !self.clock.running() {
            if let Err(error) = self.clock.start(at) {
                self.pause(now, lost)?;
                return Err(error);
            }
        }
        self.last = now;
        let active = self.active_at(now).ok_or("invalid video time")?;
        // Keep one pending picture. Two adjacent acquisitions can round to
        // the same slot when their dates jitter around a half-frame boundary.
        // Prefer consecutive slots while still within one frame of the clock.
        let open = if pixels.is_some() {
            let date = self.active_at(at).ok_or("invalid frame time")?;
            let expected = self.picture_slot + 1;
            let slot = nearest(date, self.fps);
            if self.previous.is_some() && slot > expected && date < boundary(expected + 1, self.fps)
            {
                expected
            } else {
                slot
            }
        } else {
            // A timer can precede a late callback. Repeat only closed slots.
            let slot = nearest(active, self.fps);
            slot - i64::from(active < boundary(slot, self.fps))
        };
        let current = self
            .previous
            .as_deref()
            .or(pixels.as_deref())
            .ok_or("missing frame")?;
        while self.next < open {
            let start = boundary(self.next, self.fps);
            self.writer
                .video_for(current, start, boundary(self.next + 1, self.fps) - start)?;
            self.next += 1;
        }
        if pixels.is_some() {
            self.picture_slot = self.next;
            self.previous = pixels;
            self.acquisition = Some((number, at));
        }
        self.poll(lost);
        self.write_to(active - SOUND_LAG)
    }

    pub fn pause(&mut self, at: i64, lost: impl FnMut(Role)) -> Result<(), String> {
        if !self.armed || at < self.last {
            return Err("invalid pause".into());
        }
        if self.clock.running() {
            self.clock.pause(at)?;
            // Join before draining the final packets. A packet delivered
            // while stopping can still contain sound from before the pause.
            for source in self.sources.iter_mut().filter_map(|t| t.source.as_mut()) {
                source.stop();
            }
            self.poll(lost);
        }
        self.last = at;
        self.armed = false;
        self.acquisition = None;
        for track in &mut self.sources {
            track.source = None;
            track.sound.clip_at(self.clock.elapsed);
            track
                .sound
                .pause(nearest(self.clock.elapsed, RATE) - self.written);
        }
        if let Some(frame) = self.previous.take() {
            while boundary(self.next, self.fps) < self.clock.elapsed {
                let start = boundary(self.next, self.fps);
                // The encoder can discard a short final sample, leaving the last
                // gestures outside the movie. Complete the video slot. A resume
                // already starts at the next slot, and audio keeps its exact end.
                let end = boundary(self.next + 1, self.fps);
                self.writer.video_for(&frame, start, end - start)?;
                self.next += 1;
            }
        }
        self.pointer.leave(self.clock.elapsed)?;
        self.write_to(self.clock.elapsed - SOUND_LAG)
    }

    pub fn resume(
        &mut self,
        mut start: impl FnMut(Input, Option<String>) -> Result<Source, String>,
        mut lost: impl FnMut(Role),
    ) -> Result<(), String> {
        if self.armed {
            return Err("recording already armed".into());
        }
        for track in &mut self.sources {
            if let Some(id) = track.endpoint.clone() {
                match start(track.input.clone(), Some(id)) {
                    Ok(source) => track.source = Some(source),
                    Err(_) => {
                        track.endpoint = None;
                        lost(role(&track.input));
                    }
                }
            }
        }
        self.armed = true;
        Ok(())
    }

    pub fn finish(mut self, until: i64, lost: impl FnMut(Role)) -> Result<u128, String> {
        if self.next == 0 && self.previous.is_none() {
            return Err("no valid video frame".into());
        }
        if self.armed {
            // End of film closes the last run without a synthetic exit.
            self.pointer.end();
            self.pause(until, lost)?;
        }
        self.write_to(self.clock.elapsed)?;
        drop(self.sources);
        self.writer.finish()?;
        let gestures = self.pointer.finish()?;
        self.storage.recorded(self.id, &self.roles, gestures)?;
        self.storage.close_manual_take(self.id)?;
        Ok(self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::tests::Feed;
    use crate::media::{tests::tone_strength, Mix, TrackLevel};
    use crate::text;
    use crate::video_project::Slot;
    use std::{fs::File, io::Write};

    #[test]
    fn project_review_pause_clips_source_time_before_and_after_polling() {
        let root = crate::video_project::tests::scratch("pause-order");
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let mut requested = request();
        requested.mic = false;
        for polled in [false, true] {
            let feed = Feed::default();
            let mut take = Take::begin(
                &storage,
                &requested,
                &Settings::default(),
                0,
                |_, _| Ok(feed.timed()),
                |_, e| Err(e),
            )
            .unwrap();
            let latest = Arc::new(Mutex::new((1, vec![1; take.bytes], Some(0))));
            take.frame(&latest, 0, |_| panic!()).unwrap();
            feed.push(0, 0, &[3; 960]);
            let mut second = [5; 960];
            second[384 * CHANNELS..].fill(99);
            feed.push(110_000, 480, &second);
            if polled {
                take.frame(&latest, 180_000, |_| panic!()).unwrap();
            }
            take.pause(190_000, |_| panic!()).unwrap();
            let pcm = take.sources[0].sound.take(912);
            assert!(pcm[..960].iter().all(|&s| s == 3));
            assert!(pcm[960..1728].iter().all(|&s| s == 5));
            let leaks = pcm[1728..].iter().filter(|&&s| s != 0).count() / CHANNELS;
            println!("polled {polled}, leaked frames {leaks}");
            drop(take);
            if polled {
                fs::remove_dir_all(&root).unwrap();
            }
            assert_eq!(leaks, 0);
        }
    }

    #[test]
    fn project_review_static_ticks_keep_the_pixel_buffer() {
        let root = crate::video_project::tests::scratch("static-ticks");
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let mut requested = request();
        requested.mic = false;
        requested.system = false;
        let mut take = Take::begin(
            &storage,
            &requested,
            &Settings::default(),
            0,
            |_, _| panic!(),
            |_, e| Err(e),
        )
        .unwrap();
        let latest = Arc::new(Mutex::new((1, vec![1; take.bytes], Some(0))));
        take.frame(&latest, 0, |_| panic!()).unwrap();
        let original = take.previous.as_ref().unwrap().as_ptr();
        take.frame(&latest, 100_000, |_| panic!()).unwrap();
        let reused = original == take.previous.as_ref().unwrap().as_ptr();
        *latest.lock().unwrap() = (1, vec![2; take.bytes], Some(200_000));
        take.frame(&latest, 200_000, |_| panic!()).unwrap();
        assert_eq!(take.previous.as_ref().unwrap()[0], 2);
        drop(take);
        fs::remove_dir_all(root).unwrap();
        assert!(reused, "static tick replaced the pixel allocation");
    }

    fn request() -> Request {
        Request {
            monitor: 0,
            rect: (0, 0, 320, 180),
            scale: 1.,
            gif: false,
            mic: true,
            system: true,
            delay: 0,
            agent: None,
        }
    }

    fn tone(hz: f64, fps: u8) -> Vec<i16> {
        (0..RATE / u32::from(fps))
            .flat_map(|i| {
                let phase = f64::from(i) * hz * std::f64::consts::TAU / f64::from(RATE);
                [(5000. * phase.sin()) as i16; CHANNELS]
            })
            .collect()
    }

    #[test]
    fn an_unavailable_input_can_cancel_before_creating_a_draft() {
        let root = std::env::temp_dir().join(format!("no-record-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let mut requested = request();
        requested.mic = false;
        let take = Take::begin(
            &storage,
            &requested,
            &Settings::default(),
            0,
            |input, _| {
                assert!(matches!(input, Input::System));
                Err("missing".into())
            },
            |role, error| {
                assert_eq!(role, Role::System);
                Err(error)
            },
        );
        assert_eq!(take.err().as_deref(), Some("missing"));
        assert!(!root.join("video-drafts").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn gesture_immediately_before_stop_survives_a_partial_last_frame() {
        use crate::video_project::gestures::{Event, Motion, Shape, NAME};
        let root = crate::video_project::tests::scratch("last-gesture");
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let request = Request {
            mic: false,
            system: false,
            ..request()
        };
        let settings = Settings {
            video_fps: 30,
            ..Settings::default()
        };
        for paused in [false, true] {
            let mut take = Take::begin(
                &storage,
                &request,
                &settings,
                0,
                |_, _| panic!(),
                |_, _| panic!(),
            )
            .unwrap();
            let latest = Latest::default();
            for n in 0..17 {
                let at = n * 100_000;
                *latest.lock().unwrap() = (n as u64 + 1, vec![64; take.bytes], Some(at));
                take.frame(&latest, at + 99_999, |_| panic!()).unwrap();
            }
            let end = 1_699_999;
            let sample = pointer::Sample::Chart(1, 1, Shape::Arrow, Motion::Move);
            for at in [0, end - 1, end] {
                take.gesture(at, sample).unwrap();
            }
            if paused {
                take.pause(end, |_| panic!()).unwrap();
            }
            let result = take.finish(end, |_| panic!());
            if result.is_err() {
                fs::remove_dir_all(&root).unwrap();
            }
            let draft = storage.draft(result.unwrap());
            let project = Slot::Recovery.open(&draft).unwrap();
            assert!(project.duration >= end);
            assert!(project.duration <= SECOND / 5);
            let events = fs::read_to_string(draft.join(NAME))
                .unwrap()
                .lines()
                .map(|row| serde_json::from_str::<Event>(row).unwrap())
                .collect::<Vec<_>>();
            let point = Some((1, 1, Shape::Arrow, Motion::Move));
            let mut expected = vec![Event(0, point), Event(end - 1, point)];
            if paused {
                expected.push(Event(end, None));
            }
            assert_eq!(events, expected);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_recording_keeps_distinct_frames_across_midpoint_jitter() {
        check_picture_slots("midpoint-jitter", true);
    }

    #[test]
    fn project_recording_waits_for_the_picture_before_repeating_the_previous_slot() {
        check_picture_slots("late-pictures", false);
    }

    fn check_picture_slots(name: &str, jitter: bool) {
        let root = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let mut errors = Vec::new();
        for fps in [30u8, 60] {
            let mut requested = request();
            requested.mic = false;
            requested.system = false;
            let settings = Settings {
                video_fps: fps,
                ..Settings::default()
            };
            let mut take = Take::begin(
                &storage,
                &requested,
                &settings,
                0,
                |_, _| panic!(),
                |_, _| panic!(),
            )
            .unwrap();
            let latest = Latest::default();
            let rate = u32::from(fps);
            for n in 0..i64::from(fps) {
                let at = boundary(n, rate);
                if n > 0 {
                    // A periodic wake-up after the midpoint, before the next
                    // capture arrives. The new image still belongs to slot n.
                    take.frame(&latest, at - SECOND / (4 * i64::from(fps)), |_| panic!())
                        .unwrap();
                    // The callback can also arrive after the nominal date.
                    take.frame(&latest, at, |_| panic!()).unwrap();
                    take.frame(&latest, at + 1, |_| panic!()).unwrap();
                }
                // Distinct acquisitions on opposite sides of the rounding
                // midpoint can both be delivered after the timer.
                let period = SECOND / i64::from(fps);
                let (date, tick) = if jitter && n > 0 {
                    take.frame(&latest, at + period / 2, |_| panic!()).unwrap();
                    let delay = if n % 2 == 1 { 6 } else { 4 };
                    (at + period * delay / 10, at + period * 7 / 10)
                } else {
                    (at, at + period / 8)
                };
                *latest.lock().unwrap() = (
                    n as u64 + 1,
                    vec![if n % 2 == 0 { 48 } else { 200 }; 320 * 180 * 4],
                    Some(date),
                );
                take.frame(&latest, tick, |_| panic!()).unwrap();
            }
            let id = take.finish(SECOND, |_| panic!()).unwrap();
            let path = storage.draft(id).join(SOURCE);
            let mut video = media::Frames::open(&path, None).unwrap();
            let mut missed = 0;
            for n in 0..i64::from(fps) {
                let (time, pixels) = video.next().unwrap().unwrap();
                assert!(time.abs_diff(boundary(n, rate)) < 1000);
                let expected = if n % 2 == 0 { 48 } else { 200 };
                if pixels.get_pixel(160, 90)[0].abs_diff(expected) >= 10 {
                    missed += 1;
                }
            }
            assert!(video.next().unwrap().is_none());
            errors.push((fps, missed));
        }
        fs::remove_dir_all(root).unwrap();
        assert_eq!(errors, [(30, 0), (60, 0)]);
    }

    #[test]
    fn project_recording_releases_sources_requires_fresh_frames_and_keeps_lost_pc_silent() {
        let root = std::env::temp_dir().join(format!("resume-record-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let mut requested = request();
        requested.mic = false;
        let settings = Settings {
            video_fps: 30,
            ..Settings::default()
        };
        let latest = Latest::default();
        let mut take = Take::begin(
            &storage,
            &requested,
            &settings,
            0,
            |_, _| Ok(Feed::default().timed()),
            |_, e| Err(e),
        )
        .unwrap();
        assert!(take.frame(&latest, SECOND, |_| panic!()).is_err());
        assert!(take.sources[0].source.is_none());
        assert!(take.active_at(SECOND).is_none());
        assert!(take.finish(SECOND, |_| panic!()).is_err());
        let feed = Feed::default();
        let mut take = Take::begin(
            &storage,
            &requested,
            &settings,
            0,
            |_, _| Ok(feed.timed()),
            |_, e| Err(e),
        )
        .unwrap();
        let mut lost = vec![];
        for n in 0..60 {
            let at = (if n < 30 { 2 } else { 6 }) * SECOND + boundary(n, 30);
            if n == 30 {
                take.pause(3 * SECOND, |_| panic!()).unwrap();
                assert!(take.sources[0].source.is_none());
                assert!(take.previous.is_none());
                assert_eq!(take.active_at(4 * SECOND), None);
                take.resume(
                    |_, id| {
                        assert_eq!(id.as_deref(), Some("fixture"));
                        Ok(Feed::default().timed())
                    },
                    |_| panic!(),
                )
                .unwrap();
                // A stale frame from the previous grab is no first frame.
                assert!(take.frame(&latest, 5 * SECOND, |_| panic!()).is_err());
                assert!(take.sources[0].source.is_none());
                assert_eq!(take.clock.elapsed, SECOND);
                take.resume(|_, _| Ok(feed.timed()), |_| panic!()).unwrap();
                feed.push(4 * SECOND, 0, &[999; 960]);
                feed.unplug();
            }
            if n < 30 {
                feed.push(at, n as u64 * 1600, &tone(1200., 30));
            }
            if n % 3 == 0 {
                *latest.lock().unwrap() = (
                    1,
                    vec![if n < 30 { 48 } else { 200 }; 320 * 180 * 4],
                    Some(at),
                );
                take.frame(&latest, at, |role| lost.push(role)).unwrap();
                assert_eq!(take.active_at(at), Some(boundary(n, 30)));
            }
        }
        assert_eq!(lost, [Role::System]);
        latest.lock().unwrap().2 = None;
        assert!(take.frame(&latest, 8 * SECOND, |_| panic!()).is_err());
        assert!(take.active_at(8 * SECOND).is_none());
        let id = take.finish(9 * SECOND, |_| panic!()).unwrap();
        let path = storage.draft(id).join(SOURCE);
        let mut video = media::Frames::open(&path, None).unwrap();
        for n in 0..60 {
            let (time, pixels) = video.next().unwrap().unwrap();
            assert!(time.abs_diff(boundary(n, 30)) < 1000);
            assert!(pixels.get_pixel(160, 90)[0].abs_diff(if n < 30 { 48 } else { 200 }) < 10);
        }
        assert!(video.next().unwrap().is_none());
        drop(video);
        let pcm = Mix::open(&path, 0, 2 * SECOND)
            .unwrap()
            .unwrap()
            .take(usize::MAX)
            .unwrap();
        assert!(tone_strength(&pcm[24000..72000], 1200.) > 1e7);
        assert!(pcm[120000..180000].iter().all(|&s| s == 0));
        println!("60 decoded slots, PC lost once, silent after resume");
        requested.system = false;
        let fresh = Take::begin(&storage, &requested, &settings, 0, Source::timed, |_, e| {
            Err(e)
        })
        .unwrap();
        assert!(fresh.sources.is_empty());
        assert!(fresh.active_at(9 * SECOND).is_none());
        assert_eq!((fresh.written, fresh.next), (0, 0));
        drop(fresh);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_recording_decodes_the_last_marker_with_clock_drift() {
        let proof = std::env::var_os("KEENSHOT_TEST_SYNC_ROOT");
        let root = proof.as_ref().map(PathBuf::from).unwrap_or_else(|| {
            std::env::temp_dir().join(format!("sync-record-{}", std::process::id()))
        });
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        for fps in [30u32, 60] {
            let settings = Settings {
                video_fps: fps as u8,
                ..Settings::default()
            };
            let (mic, pc) = (Feed::default(), Feed::default());
            let mut take = Take::begin(
                &storage,
                &request(),
                &settings,
                0,
                |input, _| {
                    Ok(match input {
                        Input::Mic(_) => mic.timed(),
                        Input::System => pc.timed(),
                    })
                },
                |_, e| Err(e),
            )
            .unwrap();
            let latest = Latest::default();
            let mut peak = 0;
            // Only encode the last two seconds. Both device counters still
            // include the whole take, including the PC's injected drift.
            let mut packet = 720_000;
            for frame in 0..2 * i64::from(fps) {
                let wall = 7200 * SECOND + boundary(frame, fps);
                while packet * 100_000 <= wall {
                    let position = packet * 480;
                    let fast = position + position / 10_000;
                    let mut pcm = [0; 960];
                    if packet == 720_100 {
                        pcm[0..2].fill(24000);
                    }
                    mic.push(packet * 100_000, position as u64, &pcm);
                    pc.push(fast * SECOND * 10 / 480_048, fast as u64, &pcm);
                    packet += 1;
                }
                let color = if frame == i64::from(fps) { 240 } else { 40 };
                *latest.lock().unwrap() = (1, vec![color; 320 * 180 * 4], Some(wall));
                take.frame(&latest, wall, |_| panic!()).unwrap();
                for track in &take.sources {
                    peak = peak.max(track.sound.samples.len());
                }
            }
            assert!(peak <= RATE as usize);
            let id = take.finish(7202 * SECOND, |_| panic!()).unwrap();
            let folder = storage.draft(id);
            let path = folder.join(SOURCE);
            let mut frames = media::Frames::open(&path, None).unwrap();
            let mut marker = vec![];
            let mut count = 0;
            while let Some((at, image)) = frames.next().unwrap() {
                if image.get_pixel(160, 90)[0] > 200 {
                    marker.push(at);
                }
                count += 1;
            }
            assert_eq!(count, 2 * fps);
            assert_eq!(marker.len(), 1);
            assert!((marker[0] - SECOND).abs() <= SECOND / i64::from(fps));
            let project = Slot::Recovery.open(&folder).unwrap();
            assert_eq!(project.audio.len(), 2);
            for track in &project.audio {
                let levels: Vec<_> = project
                    .audio
                    .iter()
                    .map(|t| TrackLevel {
                        stream: t.stream,
                        percent: if t.stream == track.stream { 100 } else { 0 },
                    })
                    .collect();
                let pcm = Mix::project(&path, 0, 2 * SECOND, &levels)
                    .unwrap()
                    .unwrap()
                    .take(usize::MAX)
                    .unwrap();
                let (index, loudest) = pcm
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, s)| s.unsigned_abs())
                    .unwrap();
                assert!(loudest.unsigned_abs() > 1000);
                let error = index as i64 / 2 - i64::from(RATE);
                println!("{fps} fps, {id}, {count} slots, video {:?}, {:?} residual {error} samples, queue peak {peak}",marker,track.role);
                assert!(error.abs() <= i64::from(RATE / fps));
                assert!(
                    (boundary(index as i64 / 2, RATE) - marker[0]).abs() <= SECOND / i64::from(fps)
                );
            }
        }
        if proof.is_none() {
            fs::remove_dir_all(root).unwrap();
        }
    }

    fn interrupted_take(storage: &Storage, kill: bool) -> u128 {
        let mic = Feed::default();
        let pc = Feed::default();
        let settings = Settings {
            video_fps: 30,
            ..Settings::default()
        };
        let mut take = Take::begin(
            storage,
            &request(),
            &settings,
            0,
            |input, _| match input {
                Input::Mic(_) if !kill => Err("offline".into()),
                Input::Mic(_) => Ok(mic.timed()),
                Input::System => Ok(pc.timed()),
            },
            |role, _| {
                assert_eq!(role, Role::Microphone);
                Ok(())
            },
        )
        .unwrap();
        let latest = Latest::default();
        let path = storage.draft(take.id).join(SOURCE);
        for n in 0..180 {
            let at = SECOND + boundary(n, 30);
            *latest.lock().unwrap() = (1, vec![48; 320 * 180 * 4], Some(at));
            if kill {
                mic.push(at, n as u64 * 1600, &tone(600., 30));
            }
            pc.push(at, n as u64 * 1600, &tone(1200., 30));
            take.frame(&latest, at, |_| panic!()).unwrap();
        }
        let start = std::time::Instant::now();
        // Include enough audio for the solo checks even on a busy encoder.
        let minimum = if kill { 96 * 1024 } else { 48 * 1024 };
        while fs::metadata(&path).unwrap().len() < minimum {
            assert!(start.elapsed().as_secs() < 30, "no fragments written");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if kill {
            fs::write(storage.data.join("ready"), take.id.to_string()).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(30));
            panic!("test process was not terminated");
        }
        crate::video_project::recovery::full_after(0);
        let reason = take.frame(&latest, 7 * SECOND, |_| panic!()).unwrap_err();
        assert_eq!(
            reason,
            text(std::io::Error::from(std::io::ErrorKind::StorageFull))
        );
        println!("After 180 frames: {reason}");
        take.id
    }

    #[test]
    fn interrupted_recording_preserves_the_original_and_only_opened_roles() {
        use crate::video_project::recovery::Recovery;
        let proof = std::env::var_os("KEENSHOT_TEST_INTERRUPT");
        let root = proof.as_ref().map(PathBuf::from).unwrap_or_else(|| {
            std::env::temp_dir().join(format!("interrupted-{}", std::process::id()))
        });
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        let (id, tracks) = if proof.is_some() {
            let id = fs::read_to_string(root.join("ready"))
                .unwrap()
                .parse()
                .unwrap();
            (id, 2)
        } else {
            fs::create_dir(&root).unwrap();
            fs::create_dir(storage.temp).unwrap();
            let id = interrupted_take(&storage, false);
            let mut last = File::options()
                .append(true)
                .open(storage.draft(id).join(SOURCE))
                .unwrap();
            last.write_all(b"\0\0\0\x08moof\0\0\0\x1amdatab").unwrap();
            (id, 1)
        };
        let source = storage.draft(id).join(SOURCE);
        let before = fs::read(&source).unwrap();
        assert!(!storage.draft(id).join("recovery.json").exists());
        let Recovery::TailLost {
            copy,
            bytes,
            frames,
        } = storage.recover(id).unwrap()
        else {
            panic!("no loss reported")
        };
        assert_ne!(copy, id);
        assert!(bytes <= before.len() as u64);
        if tracks == 1 {
            assert!(bytes <= before.len() as u64 - 18);
        }
        assert!((1..=180).contains(&frames));
        assert_eq!(fs::read(&source).unwrap(), before);
        let folder = storage.draft(copy);
        let recovered = folder.join(SOURCE);
        assert_eq!(fs::metadata(&recovered).unwrap().len(), bytes);
        let project = Slot::Recovery.open(&folder).unwrap();
        assert_eq!(project.audio.len(), tracks);
        assert!(project.audio.iter().any(|t| t.role == Role::System));
        for track in &project.audio {
            let levels: Vec<_> = project
                .audio
                .iter()
                .map(|t| TrackLevel {
                    stream: t.stream,
                    percent: if t.stream == track.stream { 100 } else { 0 },
                })
                .collect();
            let pcm = Mix::project(&recovered, 0, SECOND, &levels)
                .unwrap()
                .unwrap()
                .take(usize::MAX)
                .unwrap();
            let (own, other) = match track.role {
                Role::Microphone => (600., 1200.),
                Role::System => (1200., 600.),
                _ => panic!("missing role"),
            };
            let window = &pcm[24000..72000];
            assert!(tone_strength(window, own) > 1e7 && tone_strength(window, other) < 1e5);
            println!("{:?} {own} Hz, stream {}", track.role, track.stream);
        }
        println!(
            "Tail lost: {frames}/180 frames, {bytes}/{} bytes, draft {id} -> {copy}",
            before.len()
        );
        if proof.is_none() {
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    #[ignore = "terminate this isolated child before closing its sink"]
    fn interrupted_recording_child() {
        let root = PathBuf::from(std::env::var_os("KEENSHOT_TEST_INTERRUPT").unwrap());
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        interrupted_take(&storage, true);
    }

    #[test]
    fn project_recording_keeps_opened_roles_after_mic_failure() {
        let proof = std::env::var_os("KEENSHOT_TEST_TAKE_ROOT");
        let root = proof
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join(format!("record-{}", std::process::id())));
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root.join("profile"),
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.data).unwrap();
        fs::create_dir(storage.temp).unwrap();
        for (fps, absent) in [(30, false), (60, true)] {
            let settings = Settings {
                video_fps: fps,
                rec_mic_device: Some("selected".into()),
                audio_mono: absent,
                ..Settings::default()
            };
            assert!(!settings.audio_separate);
            let (mic, pc) = (Feed::default(), Feed::default());
            let mut missing = Vec::new();
            let mut take = Take::begin(
                &storage,
                &request(),
                &settings,
                1024 * 1024,
                |input, _| match input {
                    Input::Mic(id) => {
                        assert_eq!(id.as_deref(), Some("selected"));
                        if absent {
                            Err("unavailable".into())
                        } else {
                            Ok(mic.timed())
                        }
                    }
                    Input::System => Ok(pc.timed()),
                },
                |role, _| {
                    missing.push(role);
                    Ok(())
                },
            )
            .unwrap();
            let mic_event = [Role::Microphone];
            assert_eq!(missing, mic_event[..usize::from(absent)]);
            let draft = storage.draft(take.id);
            assert!(draft.join(SOURCE).is_file());
            assert!(!draft.join("recovery.json").exists());
            let voice = tone(600., fps);
            let system = tone(1200., fps);
            let mut lost = Vec::new();
            let latest = Latest::default();
            let origin = 123 * SECOND;
            for frame in 0..2 * fps {
                let at = origin + i64::from(frame) * SECOND / i64::from(fps);
                let position = u64::from(frame) * u64::from(RATE) / u64::from(fps);
                if !absent {
                    if frame == fps {
                        mic.unplug();
                    } else if frame < fps {
                        mic.push(at, position, &voice);
                    }
                }
                pc.push(at, position, &system);
                *latest.lock().unwrap() = (1, vec![48; 320 * 180 * 4], Some(at));
                take.frame(&latest, at, |role| lost.push(role)).unwrap();
            }
            let id = take
                .finish(origin + 2 * SECOND, |role| lost.push(role))
                .unwrap();
            assert_eq!(lost, mic_event[..usize::from(!absent)]);
            assert_eq!(storage.draft(id), draft);
            assert_eq!(fs::read_dir(&draft).unwrap().count(), 2);
            let project = Slot::Recovery.open(&draft).unwrap();
            assert_eq!(project.audio.len(), if absent { 1 } else { 2 });
            assert!(project.audio.iter().any(|t| t.role == Role::System));
            let path = draft.join(SOURCE);
            println!("{fps} fps, draft {id}, missing {missing:?}, lost {lost:?}");
            for track in &project.audio {
                let levels: Vec<_> = project
                    .audio
                    .iter()
                    .map(|t| TrackLevel {
                        stream: t.stream,
                        percent: if t.stream == track.stream { 100 } else { 0 },
                    })
                    .collect();
                let pcm = Mix::project(&path, 0, 2 * SECOND, &levels)
                    .unwrap()
                    .unwrap()
                    .take(usize::MAX)
                    .unwrap();
                let tones = [1, 5].map(|quarter| {
                    let start = quarter * RATE as usize / 2;
                    let window = &pcm[start..start + RATE as usize];
                    [600., 1200.].map(|hz| tone_strength(window, hz))
                });
                println!("{track:?} 600/1200 Hz before and after 1 s {tones:?}");
                match track.role {
                    Role::Microphone => {
                        assert!(tones[0][0] > 1e7 && tones[0][1] < 1e5);
                        assert!(tones[1].iter().all(|&value| value == 0.));
                    }
                    Role::System => {
                        assert!(tones.iter().all(|&[mic, pc]| pc > 1e7 && mic < 1e5));
                    }
                    _ => panic!("missing source role"),
                }
            }
            assert!(!settings.audio_separate);
        }
        if proof.is_none() {
            fs::remove_dir_all(root).unwrap();
        }
    }
}
