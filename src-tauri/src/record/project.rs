//! Private recording trial. The caller supplies frames and active times,
//! and decides whether to proceed if a requested input failed to open.
use super::*;
use crate::video_project::{storage::Storage, Role, SOURCE};

fn role(input: &Input) -> Role {
    match input {
        Input::Mic(_) => Role::Microphone,
        Input::System => Role::System,
    }
}

pub(crate) struct Take<'a> {
    storage: &'a Storage<'a>,
    id: u128,
    writer: Writer,
    sources: Vec<Pending>,
    roles: Vec<(u32, Role)>,
    channels: u32,
    written: i64,
}

impl<'a> Take<'a> {
    // Pass Source::start for live audio. A request never enables an input
    // just because it was used in a previous recording.
    pub fn begin(
        storage: &'a Storage,
        request: &Request,
        settings: &Settings,
        estimate: u64,
        start: impl FnMut(Input) -> Result<Source, String>,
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
        let sources = open_sources(
            request.mic,
            request.system,
            settings,
            start,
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
            .collect();
        Ok(Self {
            storage,
            id,
            writer,
            sources,
            roles,
            channels,
            written: 0,
        })
    }

    fn sound(&mut self, until: i64, mut lost: impl FnMut(Role)) -> Result<(), String> {
        poll_sources(&mut self.sources, false, |input| lost(role(input)));
        self.written = write_sound(
            &mut self.writer,
            &mut self.sources,
            true,
            self.channels,
            self.written,
            until,
        )?;
        Ok(())
    }

    pub fn frame(&mut self, pixels: &[u8], at: i64, lost: impl FnMut(Role)) -> Result<(), String> {
        self.writer.video(pixels, at)?;
        self.sound(at - SOUND_LAG, lost)
    }

    pub fn finish(mut self, until: i64, lost: impl FnMut(Role)) -> Result<u128, String> {
        self.sound(until, lost)?;
        drop(self.sources);
        self.writer.finish()?;
        self.storage.recorded(self.id, &self.roles)?;
        Ok(self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::tests::Feed;
    use crate::media::{tests::tone_strength, Mix, TrackLevel};
    use crate::video_project::Slot;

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
            |input| {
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
                |input| match input {
                    Input::Mic(id) => {
                        assert_eq!(id.as_deref(), Some("selected"));
                        if absent {
                            Err("unavailable".into())
                        } else {
                            Ok(mic.source())
                        }
                    }
                    Input::System => Ok(pc.source()),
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
            let pixels = vec![48; 320 * 180 * 4];
            for frame in 0..2 * fps {
                if !absent {
                    if frame == fps {
                        mic.unplug();
                    } else if frame < fps {
                        mic.push(&voice);
                    }
                }
                pc.push(&system);
                let at = i64::from(frame) * SECOND / i64::from(fps);
                take.frame(&pixels, at, |role| lost.push(role)).unwrap();
            }
            let id = take.finish(2 * SECOND, |role| lost.push(role)).unwrap();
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
