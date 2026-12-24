//! Samples arrive only after filtering by the recording adapter.
use super::{noted, Rect, Take};
use crate::text;
use crate::video_project::gestures::{Event, Motion, Shape, NAME};
use std::fs::File;

// Monitor-local physical pixels, just like Request::rect.
#[derive(Clone, Copy)]
pub enum Sample {
    Chart(u32, u32, Shape, Motion),
    Outside,
    Control,
}

pub(super) struct Journal {
    origin: (u32, u32),
    source: (u32, u32),
    encoded: (u32, u32),
    enabled: bool,
    visible: bool,
    last: i64,
    file: Option<File>,
}

impl Journal {
    pub fn new(rect: Rect, source: (u32, u32), encoded: (u32, u32)) -> Self {
        Self {
            origin: (rect.0, rect.1),
            source,
            encoded,
            enabled: true,
            visible: false,
            last: -1,
            file: None,
        }
    }

    fn location(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        let fit = |value: u32, start: u32, length: u32, out: u32| {
            let local = value.checked_sub(start)?;
            (local < length).then(|| (u64::from(local) * u64::from(out) / u64::from(length)) as u32)
        };
        Some((
            fit(x, self.origin.0, self.source.0, self.encoded.0)?,
            fit(y, self.origin.1, self.source.1, self.encoded.1)?,
        ))
    }

    pub fn leave(&mut self, time: i64) -> Result<(), String> {
        if self.visible {
            self.visible = false;
            self.last = time;
            Event(time, None).append(self.file.as_mut().ok_or("missing gesture file")?)?;
        }
        Ok(())
    }

    pub fn end(&mut self) {
        self.visible = false;
    }

    pub fn finish(self) -> Result<Option<[u8; 32]>, String> {
        let Some(file) = self.file else {
            return Ok(None);
        };
        file.sync_all().map_err(text)?;
        Ok(Some(crate::video_project::digest(&file)?))
    }
}

impl Take<'_> {
    // Feed the chart after each successful frame tick. Only accept times
    // already covered by this run, before the next possible pause boundary.
    pub fn gesture(&mut self, at: i64, sample: Sample) -> Result<(), String> {
        if !self.pointer.enabled || at >= self.last {
            return Ok(());
        }
        let wrote = self.follow(at, sample);
        noted(&mut self.failed, wrote)
    }

    fn follow(&mut self, at: i64, sample: Sample) -> Result<(), String> {
        let Some(time) = self.active_at(at) else {
            return Ok(());
        };
        let journal = &mut self.pointer;
        if time < journal.last {
            return Ok(());
        }
        let Sample::Chart(x, y, shape, motion) = sample else {
            return journal.leave(time);
        };
        let Some((x, y)) = journal.location(x, y) else {
            return journal.leave(time);
        };
        if journal.file.is_none() {
            journal.file =
                Some(File::create_new(self.storage.draft(self.id).join(NAME)).map_err(text)?);
        }
        let file = journal.file.as_mut().ok_or("missing gesture file")?;
        Event(time, Some((x, y, shape, motion))).append(file)?;
        journal.visible = true;
        journal.last = time;
        Ok(())
    }

    // Can also be called before the first frame. Stopping is final for
    // this take but preserves previously committed events.
    pub fn stop_gestures(&mut self) -> Result<(), String> {
        self.pointer.enabled = false;
        if let Some(time) = self.active_at(self.last) {
            noted(&mut self.failed, self.pointer.leave(time))?;
        }
        Ok(())
    }

    pub fn erase_gestures(&mut self) -> Result<(), String> {
        self.pointer.enabled = false;
        self.pointer.end();
        drop(self.pointer.file.take());
        self.storage.erase_gestures(self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::{Frames, SECOND};
    use crate::record::{Latest, Request};
    use crate::settings::Settings;
    use crate::video_project::{
        gestures::{Button::Left, Motion::*, Shape::*},
        storage::Storage,
        Slot, SOURCE,
    };
    use std::{fs, path::PathBuf};
    use Sample::*;

    #[test]
    #[ignore = "run with pnpm check:media"]
    fn media_e2e_gesture_trial() {
        let proof = std::env::var_os("KEENSHOT_TEST_GESTURES");
        let root = proof.as_ref().map(PathBuf::from).unwrap_or_else(|| {
            std::env::temp_dir().join(format!("pointer-{}", std::process::id()))
        });
        fs::create_dir(&root).unwrap();
        let storage = Storage {
            data: &root.join("profile"),
            temp: &root.join("temp"),
        };
        fs::create_dir(storage.data).unwrap();
        fs::create_dir(storage.temp).unwrap();
        let mut settings = Settings {
            video_fps: 30,
            video_downscale: true,
            rec_keys: true,
            keys_all: true,
            rec_clicks: true,
            agents: true,
            ..Settings::default()
        };
        let request = Request {
            monitor: 0,
            rect: (100, 50, 581, 321),
            scale: 1.5,
            gif: false,
            mic: false,
            system: false,
            delay: 3,
            agent: None,
        };
        let begin = |request: Request, settings: &Settings| {
            Take::begin(
                &storage,
                &request,
                settings,
                0,
                |_, _| panic!(),
                |_, e| Err(e),
            )
        };
        assert!(begin(
            Request {
                agent: Some(5),
                ..request
            },
            &settings
        )
        .is_err());
        assert!(!storage.data.join("video-drafts").exists());
        settings.agents = false;
        let click = Chart(340, 185, Hand, Click(Left));
        let tick = |take: &mut Take, at, size| {
            let frame = Latest::default();
            *frame.lock().unwrap() = (1, vec![48; size], Some(at));
            take.frame(&frame, at + SECOND / 2, |_| panic!()).unwrap();
        };
        let mut take = begin(request, &settings).unwrap();
        take.rebuild_pointer(1.75);
        let start = 3 * SECOND;
        take.gesture(start - 1, click).unwrap();
        tick(&mut take, start, 480 * 270 * 4);
        for (dt, sample) in [
            (-1, click),
            (0, Chart(100, 50, Arrow, Move)),
            (1, Chart(340, 185, Hand, Down(Left))),
            (2, Chart(340, 185, Hand, Up(Left))),
            (3, click),
            (4, Control),
            (5, Control),
            (6, Chart(579, 319, Text, Move)),
            (7, Chart(580, 319, Hand, Click(Left))),
            (8, Chart(99, 50, Arrow, Down(Left))),
            (9, Outside),
            (10, click),
        ] {
            take.gesture(start + dt, sample).unwrap();
        }
        take.pause(4 * SECOND, |_| panic!()).unwrap();
        take.gesture(5 * SECOND, click).unwrap();
        take.resume(|_, _| panic!(), |_| panic!()).unwrap();
        take.gesture(6 * SECOND, click).unwrap();
        tick(&mut take, 7 * SECOND, 480 * 270 * 4);
        take.gesture(6 * SECOND, click).unwrap();
        take.gesture(7 * SECOND, click).unwrap();
        take.stop_gestures().unwrap();
        take.gesture(7 * SECOND + 1, click).unwrap();
        let id = take.finish(8 * SECOND, |_| panic!()).unwrap();
        let draft = storage.draft(id);
        let document = Slot::Recovery.open(&draft).unwrap();
        assert_eq!(document.size, (320, 180));
        assert!(document.gestures.is_some());
        // Shown at 175 % and reduced by a third: a size the project file reads back as it is.
        assert_eq!(document.pointer.as_ref().unwrap().scale, 1.167);
        let events: Vec<Event> = fs::read_to_string(draft.join(NAME))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let mark = Some((160, 90, Hand, Click(Left)));
        assert_eq!(
            events,
            [
                Event(0, Some((0, 0, Arrow, Move))),
                Event(1, Some((160, 90, Hand, Down(Left)))),
                Event(2, Some((160, 90, Hand, Up(Left)))),
                Event(3, mark),
                Event(4, None),
                Event(6, Some((319, 179, Text, Move))),
                Event(7, None),
                Event(10, mark),
                Event(SECOND, None),
                Event(SECOND, mark),
                Event(SECOND * 3 / 2, None),
            ]
        );
        storage.save_as(id, &root, "saved", |_| panic!()).unwrap();
        let saved = root.join("saved");
        assert_eq!(Slot::Saved.open(&saved).unwrap(), document);
        let mut frames = Frames::open(&saved.join(SOURCE), None).unwrap();
        let mut count = 0;
        while let Some((_, pixels)) = frames.next().unwrap() {
            assert!(pixels
                .pixels()
                .all(|p| p.0[..3].iter().all(|v| v.abs_diff(48) < 10)));
            count += 1;
        }
        assert_eq!(count, 60);
        drop(frames);
        let (copy, working) = storage.receive(&saved).unwrap();
        assert_eq!(working.project, document);
        drop(working);
        let folder = storage.draft(copy);
        Slot::Recovery.save(&folder, &document).unwrap();
        storage.erase_gestures(copy).unwrap();
        for slot in [Slot::Recovery, Slot::Saved] {
            let erased = slot.open(&folder).unwrap();
            assert!(erased.gestures.is_none() && erased.pointer.is_none());
            let mut stale = document.clone();
            stale.revision += 3;
            assert!(slot.save(&folder, &stale).is_err());
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        assert_eq!(Slot::Saved.open(&saved).unwrap(), document);
        println!(
            "60 uniform decoded frames, 11 rows, saved and received, both private slots purged"
        );

        let request = Request {
            scale: 1.,
            rect: (0, 0, 320, 180),
            ..request
        };
        for erase in [true, false] {
            let mut fresh = begin(request, &settings).unwrap();
            fresh.rebuild_pointer(request.scale);
            let folder = storage.draft(fresh.id);
            if !erase {
                fresh.stop_gestures().unwrap();
            }
            tick(&mut fresh, 10 * SECOND, 320 * 180 * 4);
            let mark = Chart(319, 179, Cross, Click(Left));
            fresh.gesture(10 * SECOND, mark).unwrap();
            if erase {
                let row = fs::read_to_string(folder.join(NAME)).unwrap();
                assert_eq!(row, "[0,[319,179,\"Cross\",{\"Click\":\"Left\"}]]\n");
                fresh.erase_gestures().unwrap();
            }
            fresh.gesture(10 * SECOND + 1, mark).unwrap();
            fresh.finish(11 * SECOND, |_| panic!()).unwrap();
            let document = Slot::Recovery.open(&folder).unwrap();
            assert!(document.gestures.is_none() && document.pointer.is_none());
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
        }
        println!(
            "Fresh time zero, erased during recording and disabled before start, no residual track"
        );
        if proof.is_none() {
            fs::remove_dir_all(root).unwrap();
        }
    }
}
