//! A voice recorded while the film plays. The microphone opens before the film starts, and the page then says when it
//! did, on the clock Windows dates the packets with: the voice is cut there, whatever the time everything took.
use super::*;
use crate::audio::{Input, Packet, Source};
use crate::media::{sample_at, RATE};
use crate::record::project::sync::{nearest, ActiveTime, Sound};
use std::sync::atomic::AtomicBool;
use std::thread::{self, JoinHandle};

/// The microphone is open for a moment before the film starts.
const MOST: i64 = sounds::LONGEST + 60 * SECOND;

struct Voice {
    label: String,
    stop: Arc<AtomicBool>,
    /// Gone while what it heard joins the project: the place stays taken, for another try.
    thread: Option<JoinHandle<Heard>>,
}

/// The one microphone, for all the windows.
static VOICE: Mutex<Option<Voice>> = Mutex::new(None);

/// What the microphone gave, placed on the clock of the PC like the sounds of a recorded project.
#[derive(Default)]
struct Heard {
    from: i64,
    stereo: Vec<i16>,
    clock: ActiveTime,
    sound: Sound,
}

impl Heard {
    fn add(&mut self, packet: Packet) {
        if !self.clock.running() {
            if self.clock.start(packet.at).is_err() {
                return;
            }
            self.from = packet.at;
        }
        let at = nearest((packet.at - self.from).min(MOST), RATE);
        let mut written = self.stereo.len() as i64 / 2;
        // A long hole is filled first: a packet that far ahead would be refused.
        if at - written > i64::from(RATE) {
            self.stereo.resize(2 * at as usize, 0);
            written = at;
        }
        self.sound.put(&self.clock, written, packet);
        let ready = self.sound.take(self.sound.samples.len());
        if self.stereo.len() < 2 * sample_at(MOST) {
            self.stereo.extend(ready);
        }
    }

    /// What was said since `start`, on the same clock.
    fn since(mut self, start: i64) -> Result<Vec<i16>, String> {
        let early = start.saturating_sub(self.from).clamp(-MOST, MOST);
        let samples = 2 * sample_at(early.abs());
        if early < 0 {
            self.stereo.splice(..0, std::iter::repeat_n(0, samples));
        } else {
            self.stereo.drain(..samples.min(self.stereo.len()));
        }
        self.stereo.truncate(2 * sample_at(sounds::LONGEST));
        if self.stereo.iter().all(|sample| *sample == 0) {
            return Err("no voice".into());
        }
        Ok(self.stereo)
    }
}

/// Listens until asked to stop, or until the microphone goes: `tell` then gets -1, otherwise how loud it is, up to 1.
fn listen(source: &Source, stop: &AtomicBool, tell: impl Fn(f32)) -> Heard {
    let mut heard = Heard::default();
    let mut told = Instant::now();
    loop {
        // Asked before the last packets are read, so none of them is left behind.
        let (lost, stopped) = (source.lost(), stop.load(Ordering::SeqCst));
        for packet in source.packets() {
            heard.add(packet);
        }
        if lost {
            tell(-1.);
        }
        if lost || stopped {
            return heard;
        }
        if told.elapsed() >= Duration::from_millis(100) {
            tell(source.level());
            told = Instant::now();
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn begin(label: &str, source: Source, tell: impl Fn(f32) + Send + 'static) -> Result<(), String> {
    let mut voice = VOICE.lock().map_err(text)?;
    if voice.is_some() {
        return Err("recording".into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    *voice = Some(Voice {
        label: label.into(),
        stop: stop.clone(),
        thread: Some(thread::spawn(move || listen(&source, &stop, tell))),
    });
    drop(voice);
    // The window can close while the microphone opens, and nothing would ever end the recording.
    with_session(label, |_| ()).inspect_err(|_| forget(label))
}

fn slot() -> std::sync::MutexGuard<'static, Option<Voice>> {
    VOICE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends the recording of this window, if there is one, and keeps nothing of it. It does not wait for the microphone.
pub(super) fn forget(label: &str) {
    if let Some(voice) = slot().take_if(|voice| voice.label == label) {
        voice.stop.store(true, Ordering::SeqCst);
    }
}

pub(super) fn record(window: &WebviewWindow, preview: &str) -> Result<(), String> {
    let (app, label) = (window.app_handle().clone(), window.label().to_owned());
    if !with_session(&label, |s| s.view.preview.as_deref() == Some(preview))? {
        return Err("expired project".into());
    }
    if crate::record::busy() || VOICE.lock().map_err(text)?.is_some() {
        return Err("recording".into());
    }
    let input = Input::Mic(settings::get(&app).rec_mic_device);
    let source = Source::timed(input, None)?;
    let page = label.clone();
    begin(&label, source, move |level| {
        // A window that closes has no page any more.
        let _ = app.emit_to(page.as_str(), "project:voice", level);
    })
}

/// Ends the recording of this window, and gives `hold` what was said since the film started. What `hold` refuses stays
/// here, for another try.
pub(super) fn keep<T>(
    label: &str,
    start: i64,
    hold: impl FnOnce(&[i16]) -> Result<T, String>,
) -> Result<T, String> {
    let thread = {
        let mut slot = slot();
        let voice = slot.as_mut().filter(|voice| voice.label == label);
        let voice = voice.ok_or("no voice")?;
        voice.stop.store(true, Ordering::SeqCst);
        voice.thread.take().ok_or("recording")?
    };
    let said = thread
        .join()
        .map_err(|_| "the microphone failed".into())
        .and_then(|heard| heard.since(start));
    let (held, left) = match said {
        Ok(stereo) => match hold(&stereo) {
            Ok(held) => (Ok(held), None),
            Err(error) => (Err(error), Some(stereo)),
        },
        Err(error) => (Err(error), None),
    };
    // Nothing to end when the window closed meanwhile.
    let mut slot = slot();
    let voice = slot.take_if(|voice| voice.label == label && voice.thread.is_none());
    if let (Some(voice), Some(stereo)) = (voice, left) {
        let heard = Heard {
            from: start,
            stereo,
            ..Default::default()
        };
        *slot = Some(Voice {
            thread: Some(thread::spawn(move || heard)),
            ..voice
        });
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::tests::Feed;

    /// Ten milliseconds of one value.
    const PART: i64 = SECOND / 100;
    fn part(value: i16) -> Vec<i16> {
        vec![value; 960]
    }

    #[test]
    fn a_voice_starts_with_the_film_and_keeps_its_holes() {
        let feed = Feed::default();
        let source = feed.timed();
        // A date like the ones of a PC on for days.
        let day = 7 * 86_400 * SECOND;
        for (n, value) in [(0, 1), (1, 2), (2, 3), (3, 4), (23, 5), (24, 6)] {
            // Windows is never exact to the tick.
            feed.push(day + n * PART + n % 3 * 700, 480 * n as u64, &part(value));
        }
        feed.unplug();
        let told = Mutex::new(Vec::new());
        let heard = listen(&source, &AtomicBool::new(false), |level| {
            told.lock().unwrap().push(level)
        });
        assert_eq!(*told.lock().unwrap(), [-1.]);
        let since = |start| {
            let heard = Heard {
                from: heard.from,
                stereo: heard.stereo.clone(),
                ..Default::default()
            };
            heard.since(start).map(|said| {
                let said = said.as_chunks::<960>().0.iter().map(|part| part[480]);
                said.collect::<Vec<_>>()
            })
        };
        // The film started two parts later.
        let said = since(day + 2 * PART).unwrap();
        assert_eq!(said[..2], [3, 4]);
        assert!(said[2..21].iter().all(|value| *value == 0));
        assert_eq!(said[21..], [5, 6]);
        // The microphone came after the film.
        assert_eq!(since(day - 2 * PART).unwrap()[..4], [0, 0, 1, 2]);
        for never in [day + SECOND, i64::MAX] {
            assert_eq!(since(never).unwrap_err(), "no voice", "{never}");
        }
        let voice = |count: u64, ticks: i64, step: u64| {
            let mut heard = Heard::default();
            for n in 0..count {
                heard.add(Packet {
                    at: day + n as i64 * ticks,
                    position: n * step,
                    discontinuity: false,
                    stereo: part(7),
                });
            }
            let ends = (count as i64 - 1) * ticks + PART;
            let off = heard.stereo.len() as i64 / 2 - nearest(ends, RATE);
            assert!(off.abs() <= 48, "{off} samples from the film");
            heard.stereo
        };
        // Holes that are short keep their place too, and add nothing up.
        assert_eq!(voice(100, 3 * PART, 3 * 480)[960..2880], [0; 1920]);
        // A microphone a little slower or faster than the PC follows the film, and no word is torn.
        for drift in [-20, 20] {
            let said = voice(6000, PART + drift, 480);
            assert!(said.iter().all(|value| *value == 7), "{drift}");
        }
        // A muted microphone gives zeros.
        let muted = Heard {
            stereo: part(0),
            ..Default::default()
        };
        assert_eq!(muted.since(0).unwrap_err(), "no voice");
    }

    #[test]
    fn a_microphone_belongs_to_one_window_and_stops_with_it() {
        let root = crate::video_project::tests::scratch("voice-owner");
        let session = super::super::tests::owner(&root, "speaking", 731);
        WINDOWS.lock().unwrap().push(session);
        // The thread holds `open` as long as it listens.
        let open = Arc::new(());
        let start = |label| {
            let open = open.clone();
            begin(label, Feed::default().timed(), move |_| drop(open.clone()))
        };
        let silent = || {
            let end = Instant::now() + Duration::from_secs(5);
            while Arc::strong_count(&open) > 1 && Instant::now() < end {
                thread::sleep(Duration::from_millis(5));
            }
            Arc::strong_count(&open) == 1
        };
        start("speaking").unwrap();
        assert_eq!(start("speaking").unwrap_err(), "recording");
        let keep =
            |label, hold: fn(&[i16]) -> Result<Vec<i16>, String>| super::keep(label, 5, hold);
        assert_eq!(keep("other", |_| unreachable!()).unwrap_err(), "no voice");
        forget("other");
        assert!(VOICE.lock().unwrap().is_some());
        assert_eq!(
            keep("speaking", |_| unreachable!()).unwrap_err(),
            "no voice"
        );
        assert!(silent() && VOICE.lock().unwrap().is_none(), "kept");
        let feed = Feed::default();
        let source = feed.timed();
        feed.push(5, 0, &[1, 2]);
        begin("speaking", source, |_| ()).unwrap();
        // The place is taken until the project holds the voice, and after a refusal.
        let refused = keep("speaking", |_| {
            let source = Feed::default().timed();
            assert_eq!(begin("other", source, |_| ()).unwrap_err(), "recording");
            assert_eq!(
                super::keep("speaking", 5, |_| Ok(())).unwrap_err(),
                "recording"
            );
            Err("full".into())
        });
        assert_eq!(refused.unwrap_err(), "full");
        assert_eq!(start("other").unwrap_err(), "recording");
        assert_eq!(keep("speaking", |said| Ok(said.to_vec())).unwrap(), [1, 2]);
        start("speaking").unwrap();
        WINDOWS.lock().unwrap().retain(|s| s.draft != 731);
        forget("speaking");
        assert!(silent(), "closed");
        // Closed while the microphone opened.
        assert_eq!(start("speaking").unwrap_err(), "closed project");
        assert!(silent() && VOICE.lock().unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
