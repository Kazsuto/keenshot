//! A voice recorded while the film plays. The microphone opens before the film starts, and the page then says when it
//! did, on the clock Windows dates the packets with: the voice is cut there, whatever the time everything took.
use super::*;
use crate::audio::{Input, Packet, Source};
use crate::media::{boundary, sample_at, RATE};
use std::sync::atomic::AtomicBool;
use std::thread::{self, JoinHandle};

/// The microphone is open for a moment before the film starts.
const MOST: i64 = sounds::LONGEST + 60 * SECOND;
/// Windows dates its packets to a few milliseconds: the voice can be that late before a hole is filled.
const HOLE: i64 = SECOND / 20;

struct Voice {
    label: String,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Heard>,
}

/// The one microphone, for all the windows.
static VOICE: Mutex<Option<Voice>> = Mutex::new(None);

/// What the microphone gave, without holes.
#[derive(Default)]
struct Heard {
    from: i64,
    stereo: Vec<i16>,
}

impl Heard {
    fn add(&mut self, packet: &Packet) {
        if self.stereo.is_empty() {
            self.from = packet.at;
        }
        let room = 2 * sample_at(MOST);
        // From the start, not from the packet before: short holes add up.
        let late = packet.at - self.from - boundary(self.stereo.len() as i64 / 2, RATE);
        if late > HOLE {
            let hole = 2 * sample_at(late.min(MOST));
            self.stereo.resize((self.stereo.len() + hole).min(room), 0);
        }
        let left = room - self.stereo.len();
        self.stereo
            .extend(&packet.stereo[..packet.stereo.len().min(left)]);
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
            heard.add(&packet);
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
    let stop = Arc::new(AtomicBool::new(false));
    let halt = stop.clone();
    place(label, stop, move || listen(&source, &halt, tell))
}

/// Puts back what could not be kept, for another try.
pub(super) fn put_back(label: &str, start: i64, stereo: Vec<i16>) -> Result<(), String> {
    let from = start;
    place(label, Arc::default(), move || Heard { from, stereo })
}

fn place(
    label: &str,
    stop: Arc<AtomicBool>,
    run: impl FnOnce() -> Heard + Send + 'static,
) -> Result<(), String> {
    let mut voice = VOICE.lock().map_err(text)?;
    if voice.is_some() {
        return Err("recording".into());
    }
    *voice = Some(Voice {
        label: label.into(),
        stop,
        thread: thread::spawn(run),
    });
    drop(voice);
    // The window can close while the microphone opens, and nothing would ever end the recording.
    with_session(label, |_| ()).inspect_err(|_| forget(label))
}

/// Takes the recording of this window back, without waiting for the microphone.
fn end(label: &str) -> Option<Voice> {
    let mut voice = VOICE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let voice = voice.take_if(|voice| voice.label == label)?;
    voice.stop.store(true, Ordering::SeqCst);
    Some(voice)
}

/// Ends the recording of this window, if there is one, and keeps nothing of it.
pub(super) fn forget(label: &str) {
    drop(end(label));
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

/// Ends the recording of this window, and gives what was said since the film started.
pub(super) fn keep(label: &str, start: i64) -> Result<Vec<i16>, String> {
    let voice = end(label).ok_or("no voice")?;
    voice
        .thread
        .join()
        .map_err(|_| "the microphone failed")?
        .since(start)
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
            feed.push(day + n * PART + n % 3 * 700, 0, &part(value));
        }
        feed.unplug();
        let told = Mutex::new(Vec::new());
        let heard = listen(&source, &AtomicBool::new(false), |level| {
            told.lock().unwrap().push(level)
        });
        assert_eq!(*told.lock().unwrap(), [-1.]);
        let since = |start| {
            let heard = Heard {
                stereo: heard.stereo.clone(),
                ..heard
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
        // Holes too short to be filled one by one end up filled all the same.
        let mut late = Heard::default();
        for n in 0..100 {
            late.add(&Packet {
                at: n * 3 * PART,
                position: 0,
                discontinuity: false,
                stereo: part(7),
            });
        }
        assert!(late.stereo.len() as i64 / 960 > 298 - HOLE / PART);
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
        assert_eq!(keep("other", 0).unwrap_err(), "no voice");
        forget("other");
        assert!(VOICE.lock().unwrap().is_some());
        assert_eq!(keep("speaking", 0).unwrap_err(), "no voice");
        assert!(silent(), "kept");
        put_back("speaking", 5, vec![1, 2]).unwrap();
        assert_eq!(keep("speaking", 5).unwrap(), [1, 2], "another try");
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
