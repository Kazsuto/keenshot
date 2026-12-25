//! Private recording trial. The caller supplies frames and Windows dates,
//! and decides whether to proceed if a requested input failed to open.
#[cfg(test)]
mod chart;
pub(crate) mod live;
pub(crate) mod pointer;
pub(crate) mod sync;
use self::sync::{nearest, ActiveTime, Sound};
use super::*;
use crate::media::boundary;
use crate::video_project::{drawings, pointer::Pointer, storage::Storage, Role, MAX_MARKS, SOURCE};
use std::collections::VecDeque;

fn role(input: &Input) -> Role {
    match input {
        Input::Mic(_) => Role::Microphone,
        // Applications make up the PC's track: the format knows no other role for them.
        Input::System | Input::App(_) => Role::System,
    }
}

/// One source. Those of the same role are written together, in one track.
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
    /// Its files cannot be written any more: nothing resumes, whatever else goes wrong later.
    failed: bool,
    clock: ActiveTime,
    last: i64,
    pointer: pointer::Journal,
    picture: studio::Picture,
    /// The slots of the last second that got a new picture.
    distinct: VecDeque<i64>,
    fresh: bool,
    /// Where the pictures the user marked start, in the film.
    marks: Vec<i64>,
    /// From the back to the front. Those on screen now end at `i64::MAX`.
    drawings: Vec<drawings::Drawing>,
    /// Filmed without the pointer, which is drawn again from its journal.
    rebuilt: Option<Pointer>,
}

/// A refused write is remembered by the take, whoever asked for it and whatever is told next.
fn noted<T>(failed: &mut bool, wrote: Result<T, String>) -> Result<T, String> {
    *failed |= wrote.is_err();
    wrote
}

impl<'a> Take<'a> {
    #[cfg(test)]
    pub fn begin(
        storage: &'a Storage,
        request: &Request,
        settings: &Settings,
        estimate: u64,
        start: impl FnMut(Input, Option<String>) -> Result<Source, String>,
        missing: impl FnMut(Role, String) -> Result<(), String>,
    ) -> Result<Self, String> {
        let inputs = inputs(request.mic, request.system, settings);
        Self::open(storage, request, settings, estimate, inputs, start, missing)
    }

    // Pass Source::timed for live audio. A request never enables an input
    // just because it was used in a previous recording.
    pub fn open(
        storage: &'a Storage,
        request: &Request,
        settings: &Settings,
        estimate: u64,
        inputs: Vec<Input>,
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
            inputs,
            |input| start(input, None),
            |input, error| missing(role(input), error),
        )?;
        let channels = if settings.audio_mono { 1 } else { 2 };
        let mut written: Vec<_> = sources.iter().map(|pending| role(&pending.input)).collect();
        written.dedup();
        let tracks = track_layout(written.len(), true, channels);
        let (id, folder) = storage.begin(estimate)?;
        let create = || {
            let writer = Writer::recording(
                &folder.join(SOURCE),
                source,
                size,
                settings.video_fps.into(),
                &tracks,
            )?;
            let roles = writer
                .audio_ids()?
                .into_iter()
                .zip(written)
                .collect::<Vec<_>>();
            storage.note_manual_take(id, &roles)?;
            Ok((writer, roles))
        };
        let (writer, roles) = create().inspect_err(|_: &String| {
            // Nothing was recorded: no empty draft stays beside the others.
            let _ = storage.abandon(id);
        })?;
        let picture = studio::Picture {
            requested: settings.video_fps.into(),
            obtained: None,
            source,
            encoded: size,
            encoder: writer.encoder(),
        };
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
            failed: false,
            clock: ActiveTime::default(),
            last: -1,
            pointer: pointer::Journal::new(request.rect, source, size),
            picture,
            distinct: Default::default(),
            fresh: false,
            marks: Vec::new(),
            drawings: Vec::new(),
            rebuilt: None,
        })
    }

    /// The pictures have no pointer: the film draws it again, at the standard size on a screen at `scale`.
    pub fn rebuild_pointer(&mut self, scale: f64) {
        let (source, encoded) = (self.picture.source.0, self.picture.encoded.0);
        let reduced = f64::from(encoded) / f64::from(source);
        self.rebuilt = Some(Pointer::new(scale * reduced));
    }

    /// What each source has queued, and whether it is lost.
    fn queued(&self) -> Vec<(VecDeque<crate::audio::Packet>, bool)> {
        let sources = self.sources.iter().map(|track| track.source.as_ref());
        sources
            .map(|source| {
                source.map_or_else(Default::default, |source| {
                    // In this order: nothing comes after a loss.
                    let lost = source.lost();
                    (source.packets(), lost)
                })
            })
            .collect()
    }

    /// Places what was `queued` at `active`.
    fn place(
        &mut self,
        active: i64,
        queued: Vec<(VecDeque<crate::audio::Packet>, bool)>,
        mut lost: impl FnMut(Role),
    ) -> Result<(), String> {
        // After a stall, the second the queues kept is far past the last sample written. Nothing older can still come:
        // close it first, or that second is refused too.
        let caught = self.write_to(active - SECOND - SOUND_LAG);
        for (track, (packets, gone)) in self.sources.iter_mut().zip(queued) {
            for packet in packets {
                track.sound.put(&self.clock, self.written, packet);
            }
            if gone {
                lost(role(&track.input));
                track.source = None;
                track.endpoint = None;
            }
        }
        caught
    }

    fn write_to(&mut self, until: i64) -> Result<(), String> {
        let target = nearest(until.max(0), RATE);
        while self.written < target && !self.sources.is_empty() {
            let next = target.min(self.written + i64::from(RATE / 10));
            let at = boundary(self.written, RATE);
            for (index, (_, shared)) in self.roles.iter().enumerate() {
                let sources = self.sources.iter_mut();
                let samples: Vec<_> = sources
                    .filter(|track| role(&track.input) == *shared)
                    .map(|track| track.sound.take((next - self.written) as usize))
                    .collect();
                let pcm = mix(&samples, self.channels);
                let wrote = self
                    .writer
                    .audio_for(index, &pcm, at, boundary(next, RATE) - at);
                noted(&mut self.failed, wrote)?;
            }
            self.written = next;
        }
        self.clock.prune(target);
        Ok(())
    }

    pub fn since(&self) -> Option<i64> {
        self.clock.since()
    }

    pub fn active_at(&self, at: i64) -> Option<i64> {
        self.clock.active_at(at)
    }

    /// The drawings on screen are now `shown`, from the back to the front. One that left ends here, a new one starts
    /// here, and one that changed is another picture: it does both.
    pub fn draw(&mut self, shown: &[String]) {
        let on = |d: &&drawings::Drawing| d.span.end == i64::MAX;
        let open: Vec<_> = self
            .drawings
            .iter()
            .filter(on)
            .map(|d| &d.picture)
            .collect();
        let new = shown.iter().filter(|picture| !open.contains(picture));
        if self.drawings.len() + new.count() > drawings::MAX {
            // The whole change, or one that moved would leave the film.
            return eprintln!("drawing: {}", drawings::FULL);
        }
        let at = self.active_at(self.last).unwrap_or(self.clock.elapsed);
        let mut changes = Vec::new();
        for drawing in &mut self.drawings {
            if drawing.span.end == i64::MAX && !shown.contains(&drawing.picture) {
                drawing.span.end = at;
                changes.push((drawing.picture.clone(), None));
            }
        }
        // Each new one goes just under the next one that stays, whatever ended between them.
        let mut above = self.drawings.len();
        for picture in shown.iter().rev() {
            let open = |d: &drawings::Drawing| d.span.end == i64::MAX && d.picture == *picture;
            if let Some(place) = self.drawings.iter().position(open) {
                above = place;
            } else {
                let span = at..i64::MAX;
                let picture = picture.clone();
                let next = self.drawings.get(above).map(|d| d.picture.clone());
                changes.push((picture.clone(), Some(next.unwrap_or_default())));
                self.drawings.insert(
                    above,
                    drawings::Drawing {
                        span,
                        picture,
                        ..Default::default()
                    },
                );
            }
        }
        for (picture, shows) in changes {
            // For a take that is killed. This one keeps its drawings either way.
            if let Err(error) = self
                .storage
                .note_drawing(self.id, at, &picture, shows.as_deref())
            {
                eprintln!("drawing: {error}");
            }
        }
        // What came and went at the same instant shows on no picture.
        self.drawings.retain(|d| !d.span.is_empty());
    }

    /// Marks the picture on screen: the last one of the film while the take is paused.
    pub fn mark(&mut self) {
        let at = self.active_at(self.last).unwrap_or(self.clock.elapsed);
        let mut slot = nearest(at, self.fps);
        if !self.armed {
            slot = slot.min(self.next - 1);
        }
        let at = boundary(slot.max(0), self.fps);
        if self.marks.contains(&at) || self.marks.len() >= MAX_MARKS {
            return;
        }
        self.marks.push(at);
        // For a take that is killed. This one keeps its marks either way.
        if let Err(error) = self.storage.note_mark(self.id, at) {
            eprintln!("mark: {error}");
        }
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
        // Before the pictures: a write that blocks would let newer sound in, too far from `active`.
        let queued = self.queued();
        while self.next < open {
            let start = boundary(self.next, self.fps);
            let length = boundary(self.next + 1, self.fps) - start;
            noted(
                &mut self.failed,
                self.writer.video_for(current, start, length),
            )?;
            if std::mem::take(&mut self.fresh) {
                self.distinct.push_back(self.next);
            }
            self.next += 1;
        }
        let second = self.next - i64::from(self.fps);
        while self.distinct.front().is_some_and(|slot| *slot < second) {
            self.distinct.pop_front();
        }
        self.picture.obtained = (second >= 0).then_some(self.distinct.len() as u32);
        if pixels.is_some() {
            self.picture_slot = self.next;
            self.previous = pixels;
            self.fresh = true;
            self.acquisition = Some((number, at));
        }
        self.place(active, queued, lost)?;
        self.write_to(active - SOUND_LAG)
    }

    pub fn pause(&mut self, at: i64, lost: impl FnMut(Role)) -> Result<(), String> {
        if !self.armed || at < self.last {
            return Err("invalid pause".into());
        }
        let mut caught = Ok(());
        if self.clock.running() {
            self.clock.pause(at)?;
            // Join before draining the final packets. A packet delivered
            // while stopping can still contain sound from before the pause.
            for source in self.sources.iter_mut().filter_map(|t| t.source.as_mut()) {
                source.stop();
            }
            let queued = self.queued();
            caught = self.place(self.clock.elapsed, queued, lost);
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
                let wrote = self.writer.video_for(&frame, start, end - start);
                noted(&mut self.failed, wrote)?;
                self.next += 1;
            }
        }
        let left = noted(&mut self.failed, self.pointer.leave(self.clock.elapsed));
        caught
            .and(left)
            .and(self.write_to(self.clock.elapsed - SOUND_LAG))
    }

    pub fn resume(
        &mut self,
        mut start: impl FnMut(Input, Option<String>) -> Result<Source, String>,
        mut lost: impl FnMut(Role),
    ) -> Result<(), String> {
        if self.armed {
            return Err("recording already armed".into());
        }
        if self.failed {
            return Err("recording cannot be written".into());
        }
        for track in &mut self.sources {
            if let Some(id) = track.endpoint.clone() {
                match start(track.input.clone(), Some(id)) {
                    Ok(source) => track.source = Some(source),
                    // The same device again at the next resume, never another one.
                    Err(_) => lost(role(&track.input)),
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
        // The last mark may have been for a picture that was still to come.
        let end = boundary((self.next - 1).max(0), self.fps);
        let marks = self.marks.iter().map(|at| (*at).min(end)).collect();
        self.storage.recorded(
            self.id,
            &self.roles,
            gestures,
            self.rebuilt,
            marks,
            self.drawings,
        )?;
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
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_review_pause_clips_source_time_before_and_after_polling() {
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
            assert!(pcm[1728..].iter().all(|&s| s == 0), "polled {polled}");
            drop(take);
            if polled {
                fs::remove_dir_all(&root).unwrap();
            }
        }
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_the_second_of_sound_kept_during_a_stall_is_in_the_film() {
        let root = crate::video_project::tests::scratch("stall");
        let storage = Storage {
            data: &root.join("profile"),
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.data).unwrap();
        fs::create_dir(storage.temp).unwrap();
        let settings = Settings {
            video_fps: 30,
            ..Settings::default()
        };
        let pc = Feed::default();
        let request = Request {
            mic: false,
            ..request()
        };
        let start = |_, _| Ok(pc.timed());
        let mut take = Take::begin(&storage, &request, &settings, 0, start, |_, e| Err(e)).unwrap();
        let latest = Latest::default();
        for n in 0..=150 {
            let at = SECOND + boundary(n, 30);
            pc.push(at, n as u64 * 1600, &tone(1200., 30));
            // Nothing is written from one second to four.
            if (30..120).contains(&n) {
                continue;
            }
            *latest.lock().unwrap() = (n as u64 + 1, vec![48; 320 * 180 * 4], Some(at));
            take.frame(&latest, at, |_| panic!()).unwrap();
        }
        let id = take.finish(6 * SECOND, |_| panic!()).unwrap();
        let film = storage.draft(id).join(SOURCE);
        let levels = crate::retouch::project_levels(&film).unwrap();
        let heard = |from: i64, to: i64| {
            let span = (from * SECOND / 10, to * SECOND / 10);
            let mut mix = Mix::project(&film, span.0, span.1, &levels)
                .unwrap()
                .unwrap();
            tone_strength(&mix.take(usize::MAX).unwrap(), 1200.) / (to - from) as f64
        };
        let usual = heard(2, 9);
        assert!(heard(13, 27) < usual / 100.);
        assert!(heard(32, 39) > usual / 2., "{} {usual}", heard(32, 39));
        assert!(heard(41, 48) > usual / 2.);
        fs::remove_dir_all(root).unwrap();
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
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_gesture_immediately_before_stop_survives_a_partial_last_frame() {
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

    /// Two applications share the PC's track. One closes: its sound stops, the other goes on, and nothing ever
    /// asks for the sound of the whole PC, not even after a pause.
    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_closed_application_leaves_silence_never_the_pc_sound() {
        use crate::audio::apps::App;
        let root = crate::video_project::tests::scratch("applications");
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let settings = Settings {
            video_fps: 30,
            ..Settings::default()
        };
        let feeds = [Feed::default(), Feed::default(), Feed::default()];
        let mut asked = Vec::new();
        let mut start = |input: Input, id: Option<String>| {
            let index = match &input {
                Input::Mic(_) => 0,
                Input::App(app) if app.name == "music" => 1,
                Input::App(_) => 2,
                Input::System => panic!("the sound of the whole PC"),
            };
            asked.push((index, id.is_some()));
            Ok(feeds[index].timed())
        };
        let inputs = vec![
            Input::Mic(None),
            Input::App(App::fixture("music")),
            Input::App(App::fixture("game")),
        ];
        let mut take = Take::open(
            &storage,
            &request(),
            &settings,
            0,
            inputs,
            &mut start,
            |_, e| Err(e),
        )
        .unwrap();
        let latest = Latest::default();
        let mut lost = Vec::new();
        for n in 0..90 {
            let at = SECOND + boundary(n, 30);
            *latest.lock().unwrap() = (n as u64 + 1, vec![48; 320 * 180 * 4], Some(at));
            for (feed, hz) in feeds.iter().zip([600., 1200., 2400.]) {
                // The system would still give what it holds: once closed, nothing of it is read.
                feed.push(at, n as u64 * 1600, &tone(hz, 30));
            }
            if n == 30 {
                feeds[1].unplug();
            }
            take.frame(&latest, at, |role| lost.push(role)).unwrap();
            if n == 60 {
                take.pause(at, |_| panic!()).unwrap();
                take.resume(&mut start, |_| panic!()).unwrap();
            }
        }
        assert_eq!(lost, [Role::System]);
        let id = take.finish(4 * SECOND, |_| panic!()).unwrap();
        assert_eq!(
            asked,
            [(0, false), (1, false), (2, false), (0, true), (2, true)]
        );
        let folder = storage.draft(id);
        let project = Slot::Recovery.open(&folder).unwrap();
        let roles: Vec<_> = project.audio.iter().map(|track| track.role).collect();
        assert_eq!(roles.len(), 2);
        assert!(roles.contains(&Role::Microphone) && roles.contains(&Role::System));
        let levels: Vec<_> = project
            .audio
            .iter()
            .map(|track| TrackLevel {
                stream: track.stream,
                percent: if track.role == Role::System { 100 } else { 0 },
            })
            .collect();
        let pcm = Mix::project(&folder.join(SOURCE), 0, 2 * SECOND, &levels)
            .unwrap()
            .unwrap()
            .take(usize::MAX)
            .unwrap();
        let heard = |second: f64, hz| {
            let from = (second * f64::from(RATE)) as usize * CHANNELS;
            tone_strength(&pcm[from..from + 24000], hz) > 1e6
        };
        assert_eq!(
            [600., 1200., 2400.].map(|hz| heard(0.4, hz)),
            [false, true, true]
        );
        assert_eq!(
            [600., 1200., 2400.].map(|hz| heard(1.4, hz)),
            [false, false, true]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_a_take_tells_the_pictures_it_really_got_and_both_sizes() {
        let root = crate::video_project::tests::scratch("real-rate");
        let storage = Storage {
            data: &root,
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.temp).unwrap();
        let requested = Request {
            mic: false,
            system: false,
            scale: 2.,
            ..request()
        };
        let settings = Settings {
            video_fps: 30,
            video_downscale: true,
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
        // A second at full rate, then a source that only gives a third of the pictures.
        for n in 0..90 {
            let at = boundary(n, 30);
            if n <= 40 || n % 3 == 0 {
                *latest.lock().unwrap() = (n as u64 + 1, vec![64; take.bytes], Some(at));
            }
            take.frame(&latest, at, |_| panic!()).unwrap();
            match n {
                0..=28 => assert_eq!(take.picture.obtained, None),
                40 => assert_eq!(take.picture.obtained, Some(30)),
                _ => {}
            }
        }
        assert_eq!(take.picture.requested, 30);
        assert_eq!(take.picture.obtained, Some(10));
        assert_eq!(take.picture.source, (320, 180));
        assert_eq!(take.picture.encoded, (160, 90));
        drop(take);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_recording_keeps_distinct_frames_across_midpoint_jitter() {
        check_picture_slots("midpoint-jitter", true);
    }

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_recording_waits_for_the_picture_before_repeating_the_previous_slot() {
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
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_recording_releases_sources_requires_fresh_frames_and_keeps_lost_pc_silent()
    {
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
                take.mark();
                take.mark();
                // During the pause one goes, and another comes and goes.
                take.draw(&["a".into(), "c".into()]);
                take.draw(&["a".into()]);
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
                if matches!(n, 0 | 27 | 30) {
                    take.mark();
                }
                match n {
                    0 => take.draw(&["a".into()]),
                    27 => take.draw(&["b".into(), "a".into()]),
                    30 => take.draw(&["a".into(), "d".into()]),
                    _ => {}
                }
            }
        }
        assert_eq!(lost, [Role::System]);
        latest.lock().unwrap().2 = None;
        assert!(take.frame(&latest, 8 * SECOND, |_| panic!()).is_err());
        assert!(take.active_at(8 * SECOND).is_none());
        let slots = |a, b| boundary(a, 30)..boundary(b, 30);
        let drawn: Vec<_> = std::mem::take(&mut take.drawings)
            .into_iter()
            .map(|d| (d.picture, d.span))
            .collect();
        // In the order they overlap, each on the pictures it was seen on.
        let open = |name: &str, n| (name.into(), boundary(n, 30)..i64::MAX);
        let expected = [("b".into(), slots(27, 30)), open("a", 0), open("d", 30)];
        assert_eq!(drawn, expected);
        // Full, a change is refused whole: what was drawn before stays in the film.
        let old = |n: usize| drawings::Drawing {
            span: 0..if n == 0 { i64::MAX } else { 1 },
            picture: n.to_string(),
            ..Default::default()
        };
        take.drawings = (0..drawings::MAX).map(old).collect();
        take.draw(&["changed".into()]);
        assert!(take
            .drawings
            .iter()
            .cloned()
            .eq((0..drawings::MAX).map(old)));
        take.drawings.clear();
        let id = take.finish(9 * SECOND, |_| panic!()).unwrap();
        // The picture seen at each press: the last one before the pause, the first one after it.
        assert_eq!(
            Slot::Recovery.open(&storage.draft(id)).unwrap().marks,
            [0, 27, 29, 30].map(|slot| boundary(slot, 30))
        );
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
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_recording_decodes_the_last_marker_with_clock_drift() {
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
                        _ => pc.timed(),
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
                _ => Ok(pc.timed()),
            },
            |role, _| {
                assert_eq!(role, Role::Microphone);
                Ok(())
            },
        )
        .unwrap();
        let latest = Latest::default();
        let path = storage.draft(take.id).join(SOURCE);
        let shapes = ["rect", "text"].map(|kind| {
            let record = drawings::tests::sample(kind, [0, 0, 20, 20], [255, 0, 0, 255]);
            drawings::add(&storage.draft(take.id), &record, (320, 180)).unwrap()
        });
        for n in 0..180 {
            let at = SECOND + boundary(n, 30);
            *latest.lock().unwrap() = (1, vec![48; 320 * 180 * 4], Some(at));
            if kill {
                mic.push(at, n as u64 * 1600, &tone(600., 30));
            }
            pc.push(at, n as u64 * 1600, &tone(1200., 30));
            take.frame(&latest, at, |_| panic!()).unwrap();
            if n == 10 {
                take.mark();
            }
            // One comes under the first, then goes.
            match n {
                10 => take.draw(&shapes[..1]),
                12 => take.draw(&[shapes[1].clone(), shapes[0].clone()]),
                14 => take.draw(&shapes[..1]),
                _ => {}
            }
        }
        // Its record was never written whole.
        storage
            .note_drawing(take.id, SECOND, &"0".repeat(64), Some(""))
            .unwrap();
        // Past what a stop leaves readable, then a write it cut short.
        storage.note_mark(take.id, 60 * SECOND).unwrap();
        let note = storage.draft(take.id).join("manual-take.json");
        let mut note = File::options().append(true).open(note).unwrap();
        // Changed again and again during a pause: each came and left at the same instant.
        let (at, name) = (boundary(20, 30), "1".repeat(64));
        let paused = format!("+{at} {name} \n-{at} {name} \n").repeat(3000);
        note.write_all(paused.as_bytes()).unwrap();
        note.write_all(b"12").unwrap();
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
            // The encoder may have stopped between a moof and its mdat: the torn pair replaces the last one, since two
            // moofs in a row are never written.
            let path = storage.draft(id).join(SOURCE);
            let mut data = fs::read(&path).unwrap();
            let last = data.windows(4).rposition(|tag| tag == b"moof").unwrap();
            data.truncate(last - 4);
            data.extend(b"\0\0\0\x08moof\0\0\0\x1amdatab");
            fs::write(&path, data).unwrap();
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
        // Repacked, it only gains room between its fragments.
        assert!(fs::metadata(&recovered).unwrap().len() >= bytes);
        let project = Slot::Recovery.open(&folder).unwrap();
        assert_eq!(project.marks, [boundary(10, 30)]);
        let drawn: Vec<_> = project.drawings.iter().map(|d| d.span.clone()).collect();
        let short = boundary(12, 30)..boundary(14, 30);
        assert_eq!(drawn, [short, boundary(10, 30)..project.duration]);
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
        // Asked again, it goes on with that copy, until the copy is discarded.
        let drafts = || fs::read_dir(root.join("video-drafts")).unwrap().count();
        let reopened = storage.resume(id).unwrap();
        assert_eq!(reopened.id, copy);
        assert!(reopened.recovered && storage.resume(copy).unwrap().recovered);
        drop(reopened);
        assert_eq!(drafts(), 2);
        storage.abandon(copy).unwrap();
        let again = storage.resume(id).unwrap().id;
        assert!(again != copy && again != id);
        assert_eq!(drafts(), 2);
        assert!(storage.delete_take(again).is_err());
        storage.delete_take(id).unwrap();
        assert!(!storage.draft(id).exists());
        assert!(!storage.resume(again).unwrap().recovered);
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
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_project_recording_keeps_opened_roles_after_mic_failure() {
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
                    _ => Ok(pc.timed()),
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
