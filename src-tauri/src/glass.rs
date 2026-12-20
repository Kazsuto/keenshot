//! Shot of the screen behind a surface, for the computed glass.

use image::{DynamicImage, ImageFormat};
use std::io::Cursor;
use windows::Win32::Graphics::Gdi::{
    GetDC, ReleaseDC, SetStretchBltMode, StretchBlt, HALFTONE, SRCCOPY,
};

/// The shot only ever shows under a 16 px blur or more: a quarter of the size is enough
/// and keeps the image sent to the UI small.
const SCALE: i32 = 4;

/// BMP file of a screen rectangle (physical pixels, virtual-screen coordinates), shrunk by `SCALE`.
/// A plain GDI copy: no capture session to open, and windows excluded from capture
/// (every KeenShot surface) are left out of it.
pub fn backdrop(x: i32, y: i32, width: i32, height: i32) -> Result<Vec<u8>, String> {
    let (w, h) = ((width / SCALE).max(1), (height / SCALE).max(1));
    // SAFETY: `memory` is the live DC that `gdi` lends, `w` by `h`; the screen DC is released once, after the copy.
    let image = crate::capture::gdi(w, h, |memory| unsafe {
        let screen = GetDC(None);
        SetStretchBltMode(memory, HALFTONE);
        let copied = StretchBlt(
            memory,
            0,
            0,
            w,
            h,
            Some(screen),
            x,
            y,
            width,
            height,
            SRCCOPY,
        )
        .as_bool();
        ReleaseDC(None, screen);
        copied
    })?;
    let mut file = Vec::new();
    DynamicImage::ImageRgba8(image)
        .to_rgb8()
        .write_to(&mut Cursor::new(&mut file), ImageFormat::Bmp)
        .map_err(crate::text)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_is_a_quarter_size_bmp() {
        let (_, screen) = crate::capture::tests::test_monitor();
        let start = std::time::Instant::now();
        let file = backdrop(screen.left, screen.top, 1470, 1170).unwrap();
        println!(
            "backdrop 1470x1170: {:.1} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
        let (w, h) = (1470 / 4, 1170 / 4);
        assert_eq!(&file[..2], b"BM");
        assert_eq!(file.len(), 54 + (((w * 3 + 3) & !3) * h) as usize);
        assert!(
            file[54..].iter().any(|&byte| byte != 0),
            "the shot is all black"
        );
    }
}
