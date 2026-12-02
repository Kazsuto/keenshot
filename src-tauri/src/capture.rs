//! Screen capture through Windows Graphics Capture. KeenShot's own surfaces are excluded
//! from it (see `surfaces.rs`), so the selection overlay never shows in a shot.

use std::ffi::c_void;
use std::sync::mpsc;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings,
    SecondaryWindowSettings, Settings,
};

/// An image held in memory: `width * height` pixels, four bytes each (blue, green, red, alpha), no row padding.
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// The most recent capture, kept by the core until something consumes it.
#[derive(Default)]
pub struct LastShot(pub Mutex<Option<Shot>>);

type Error = Box<dyn std::error::Error + Send + Sync>;
/// Left, top, right, bottom in physical pixels of the monitor.
type Rect = (u32, u32, u32, u32);
type Job = (Rect, mpsc::Sender<Result<Shot, String>>);

/// Takes the first frame of a capture session, crops it, and stops the session.
struct FirstFrame(Option<Job>);

impl GraphicsCaptureApiHandler for FirstFrame {
    type Flags = Job;
    type Error = Error;

    fn new(context: Context<Job>) -> Result<Self, Error> {
        Ok(Self(Some(context.flags)))
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, control: InternalCaptureControl) -> Result<(), Error> {
        let Some(((left, top, right, bottom), reply)) = self.0.take() else {
            return Ok(());
        };
        let (right, bottom) = (right.min(frame.width()), bottom.min(frame.height()));
        let shot = frame.buffer_crop(left, top, right, bottom).map_err(|error| error.to_string()).map(|buffer| {
            let mut scratch = Vec::new();
            let bgra = buffer.as_nopadding_buffer(&mut scratch).to_vec();
            Shot { width: buffer.width(), height: buffer.height(), bgra }
        });
        let _ = reply.send(shot);
        control.stop();
        Ok(())
    }
}

/// Captures a rectangle of a monitor (`HMONITOR`), given in its physical pixels and clamped to it.
// ponytail: opens a capture session per shot, about 200 ms. Keep one session open per monitor if that delay shows.
pub fn area(monitor: *mut c_void, left: u32, top: u32, width: u32, height: u32) -> Result<Shot, String> {
    let (reply, shot) = mpsc::channel();
    let settings = Settings::new(
        Monitor::from_raw_hmonitor(monitor),
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        ((left, top, left + width, top + height), reply),
    );
    // `start` blocks until the session stops: run it aside and wait for the frame only.
    thread::spawn(move || {
        if let Err(error) = FirstFrame::start(settings) {
            eprintln!("capture session: {error}");
        }
    });
    shot.recv_timeout(Duration::from_secs(3)).map_err(|_| "the screen capture did not answer".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_has_the_requested_size_and_is_not_black() {
        let monitor = Monitor::primary().unwrap().as_raw_hmonitor();
        let start = std::time::Instant::now();
        let shot = area(monitor, 100, 50, 600, 450).unwrap();
        println!("area 600x450: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!((shot.width, shot.height), (600, 450));
        assert_eq!(shot.bgra.len(), 600 * 450 * 4);
        assert!(shot.bgra.chunks(4).any(|pixel| pixel[..3] != [0, 0, 0]), "the shot is all black");
    }
}
