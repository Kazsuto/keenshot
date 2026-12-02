//! Screen capture through Windows Graphics Capture. KeenShot's own surfaces are excluded
//! from it (see `surfaces.rs`), so the selection overlay never shows in a shot.

use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use image::RgbaImage;
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings, MinimumUpdateIntervalSettings,
    SecondaryWindowSettings, Settings,
};

type Error = Box<dyn std::error::Error + Send + Sync>;
/// Left, top, right, bottom in physical pixels of the monitor.
type Rect = (u32, u32, u32, u32);
type Job = (Rect, mpsc::Sender<Result<RgbaImage, String>>);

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
        let shot = frame.buffer_crop(left, top, right, bottom).map_err(|error| error.to_string()).and_then(|buffer| {
            let mut scratch = Vec::new();
            let rgba = buffer.as_nopadding_buffer(&mut scratch).to_vec();
            RgbaImage::from_raw(buffer.width(), buffer.height(), rgba).ok_or("the frame is truncated".to_string())
        });
        let _ = reply.send(shot);
        control.stop();
        Ok(())
    }
}

/// Captures a rectangle of a monitor (`HMONITOR`), given in its physical pixels and clamped to it.
// ponytail: opens a capture session per shot, about 200 ms. Keep one session open per monitor if that delay shows.
pub fn area(monitor: *mut c_void, left: u32, top: u32, width: u32, height: u32) -> Result<RgbaImage, String> {
    let (reply, shot) = mpsc::channel();
    let settings = Settings::new(
        Monitor::from_raw_hmonitor(monitor),
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Rgba8,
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
        assert_eq!(shot.dimensions(), (600, 450));
        assert!(shot.pixels().any(|pixel| pixel.0[..3] != [0, 0, 0]), "the shot is all black");
    }
}
