//! Ignored, single-take trial. The native chart owns the only start button,
//! clock ticks and pointer events. Never fall back to a desktop capture.
use super::*;
use crate::video_project::gestures::{Button, Motion, Shape};
use pointer::Sample;
use std::io::{BufRead, Write};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
};
use windows_capture::window::Window;

fn verify(hwnd: HWND, expected: u32, bounds: [i32; 4]) {
    let mut owner = 0;
    let mut class = [0; 64];
    let mut rect = RECT::default();
    // SAFETY: all query buffers are local; a stale handle fails validation.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        assert_eq!(owner, expected);
        assert!(IsWindowVisible(hwnd).as_bool());
        assert_ne!(GetForegroundWindow(), hwnd);
        let len = GetClassNameW(hwnd, &mut class);
        assert_eq!(
            String::from_utf16_lossy(&class[..len as usize]),
            "KeenShotTrialChart"
        );
        GetWindowRect(hwnd, &mut rect).unwrap();
    }
    assert_eq!([rect.left, rect.top, rect.right, rect.bottom], bounds);
    assert_eq!(
        (rect.right - rect.left, rect.bottom - rect.top),
        (1920, 1080)
    );
}

fn snapshot(latest: &Latest, current: &Latest, tick: i64, limit: i64) -> i64 {
    let mut incoming = latest.lock().unwrap();
    let mut current = current.lock().unwrap();
    // Both dates use the same clock. A delayed tick may already have been
    // overtaken by a capture that will be overwritten before the next tick.
    if incoming.2.unwrap() <= limit && (incoming.0, incoming.2) != (current.0, current.2) {
        // This is the only consumer. Give the capture callback the spare
        // allocation instead of copying a full image under its lock.
        std::mem::swap(&mut current.1, &mut incoming.1);
        current.0 = incoming.0;
        current.2 = incoming.2;
    }
    tick.max(current.2.unwrap())
}

#[test]
#[ignore = "requires the local chart and a manual start for one recording"]
fn manual_chart() {
    let (_, bounds, id): (isize, [i32; 4], isize) =
        serde_json::from_str(&std::env::var("KEENSHOT_TEST_MONITOR").unwrap()).unwrap();
    let hwnd = HWND(id as *mut c_void);
    let owner = std::env::var("KEENSHOT_CHART_PID")
        .unwrap()
        .parse()
        .unwrap();
    let fps: u8 = std::env::var("KEENSHOT_VIDEO_FPS")
        .unwrap()
        .parse()
        .unwrap();
    assert!(matches!(fps, 30 | 60));
    let root = PathBuf::from(std::env::var_os("KEENSHOT_VIDEO_OUTPUT").unwrap());
    crate::capture::tests::test_monitor();
    verify(hwnd, owner, bounds);
    let mut lines = std::io::stdin().lock().lines();
    match lines.next().unwrap().unwrap().as_str() {
        "verify" => return,
        "manual-start" => (),
        _ => panic!("missing manual confirmation"),
    }
    let store = Storage {
        data: &root.join("profile"),
        temp: &root.join("temp"),
    };
    fs::create_dir(store.data).unwrap();
    fs::create_dir(store.temp).unwrap();
    let request = Request {
        monitor: 0,
        rect: (0, 0, 1920, 1080),
        scale: 1.,
        gif: false,
        mic: true,
        system: true,
        delay: 0,
        agent: None,
    };
    let settings = Settings {
        video_fps: fps,
        video_max: VideoMax::Origin,
        audio_mono: false,
        ..Settings::default()
    };
    verify(hwnd, owner, bounds);
    let mut take = Take::begin(
        &store,
        &request,
        &settings,
        256 << 20,
        Source::timed,
        |_, e| Err(e),
    )
    .unwrap();
    verify(hwnd, owner, bounds);
    let latest = Latest::default();
    let capture = CaptureSettings::new(
        Window::from_raw_hwnd(hwnd.0),
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Exclude,
        // Leave headroom for two chart changes arriving less than one
        // nominal frame apart. The writer still owns the output cadence.
        MinimumUpdateIntervalSettings::Custom(Duration::from_secs_f64(0.5 / f64::from(fps))),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        (request.rect, latest.clone()),
    );
    let grab = Grabbing(Some(Grab::start_free_threaded(capture).unwrap()));
    let _ = first_frame(&latest);
    let current = Arc::new(Mutex::new(latest.lock().unwrap().clone()));
    let start = current.lock().unwrap().2.unwrap();
    let mut lost = false;
    take.frame(&current, start, |_| lost = true).unwrap();
    assert!(!lost && take.active_at(start) == Some(0));
    println!("chart-start {start}");
    std::io::stdout().flush().unwrap();
    let end = start + 30 * SECOND;
    let mut peak = 0;
    let mut last = start;
    let mut last_tick = start;
    let limit = end - SECOND / (2 * i64::from(fps)) - 1;
    let mut high = 0;
    let mut complete = false;
    for line in lines {
        verify(hwnd, owner, bounds);
        let (now, events): (i64, Vec<(i64, u32, u32, u32)>) =
            serde_json::from_str(&line.unwrap()).unwrap();
        assert!(events.len() <= 256 && now >= last_tick);
        last_tick = now;
        // The last half frame still belongs to the audio and gesture clock.
        let until = snapshot(&latest, &current, now.min(end), limit);
        take.frame(&current, until, |_| lost = true).unwrap();
        last = until;
        assert!(!lost && now - last < SECOND);
        high = high.max(events.len());
        for (at, x, y, action) in events {
            let sample = match action {
                0 => Sample::Outside,
                1 => Sample::Control,
                _ => {
                    assert!(x < 1920 && y < 875);
                    let motion = match action {
                        2 => Motion::Move,
                        3 => Motion::Down(Button::Left),
                        4 => Motion::Up(Button::Left),
                        5 => Motion::Click(Button::Left),
                        _ => panic!("invalid chart action"),
                    };
                    Sample::Chart(x, y, Shape::Arrow, motion)
                }
            };
            take.gesture(at, sample).unwrap();
        }
        for track in &take.sources {
            peak = peak.max(track.sound.samples.len());
        }
        if now >= end {
            complete = true;
            break;
        }
    }
    drop(grab);
    let frames = current.lock().unwrap().0;
    assert!(complete && last >= end - SECOND / 2);
    let finish = Instant::now();
    let id = take.finish(end, |_| lost = true).unwrap();
    assert!(!lost);
    println!(
        "chart-end frames={frames} samples={peak} events={high} finish_ms={}",
        finish.elapsed().as_millis()
    );
    store.save_as(id, &root, "prise", |_| {}).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_review_last_half_frame_keeps_clicks_until_the_exclusive_end() {
        let end = 30 * SECOND;
        for fps in [30, 60] {
            let limit = end - SECOND / (2 * fps) - 1;
            let current = Arc::new(Mutex::new((1, vec![1], Some(limit))));
            let latest = Arc::new(Mutex::new((2, vec![2], Some(end - 1))));
            let until = snapshot(&latest, &current, end, limit);
            assert_eq!(current.lock().unwrap().0, 1);
            let clicks = [end - SECOND / 1000, end];
            assert_eq!(
                clicks
                    .into_iter()
                    .filter(|&at| at < until)
                    .collect::<Vec<_>>(),
                [clicks[0]]
            );
        }
    }

    #[test]
    fn chart_consumes_the_capture_buffer_without_copying_its_pixels() {
        let current = Arc::new(Mutex::new((1, vec![1], Some(0))));
        let latest = Arc::new(Mutex::new((2, vec![2], Some(101))));
        let buffer = latest.lock().unwrap().1.as_ptr();
        assert_eq!(snapshot(&latest, &current, 100, 150), 101);
        assert_eq!(snapshot(&latest, &current, 110, 150), 110);
        assert_eq!(dated_frame(&current, 1, 110), Some((101, vec![2])));
        assert_eq!(
            current.lock().unwrap().1.as_ptr(),
            buffer,
            "extra frame copy"
        );
    }

    #[test]
    fn project_recording_keeps_the_picture_that_overtook_the_tick() {
        let current = Arc::new(Mutex::new((1, vec![1], Some(0))));
        let latest = Arc::new(Mutex::new((2, vec![2], Some(101))));
        let until = snapshot(&latest, &current, 100, 150);
        // The next callback overwrites the single capture buffer.
        *latest.lock().unwrap() = (3, vec![3], Some(151));
        assert_eq!(dated_frame(&current, 1, until), Some((101, vec![2])));
        assert_eq!(snapshot(&latest, &current, 150, 150), 150);
        assert_eq!(dated_frame(&current, 1, 150), Some((101, vec![2])));
    }
}
