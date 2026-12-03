//! Shot of the screen behind a surface, for the computed glass.

use image::{Rgba, RgbaImage};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC, SetStretchBltMode, StretchBlt, HALFTONE, SRCCOPY};

/// The shot only ever shows under a 16 px blur or more: a quarter of the size is enough
/// and keeps the image sent to the UI small.
const SCALE: i32 = 4;

/// BMP file of a screen rectangle (physical pixels, virtual-screen coordinates), shrunk by `SCALE`.
/// A plain GDI copy: no capture session to open, and windows excluded from capture
/// (every KeenShot surface) are left out of it.
pub fn backdrop(x: i32, y: i32, width: i32, height: i32) -> Result<Vec<u8>, String> {
    let (w, h) = ((width / SCALE).max(1), (height / SCALE).max(1));
    let image = crate::capture::gdi(w, h, |memory| unsafe {
        let screen = GetDC(None);
        SetStretchBltMode(memory, HALFTONE);
        let copied = StretchBlt(memory, 0, 0, w, h, Some(screen), x, y, width, height, SRCCOPY).as_bool();
        ReleaseDC(None, screen);
        copied
    })?;
    Ok(bmp(&image))
}

/// 24-bit BMP file of an image: top-down rows of blue, green, red, each row padded to 4 bytes.
fn bmp(image: &RgbaImage) -> Vec<u8> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let padding = (4 - width * 3 % 4) % 4;
    let size = (width * 3 + padding) * height;
    let mut file = Vec::with_capacity(54 + size);
    file.extend(b"BM");
    file.extend((54 + size as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(54u32.to_le_bytes());
    file.extend(40u32.to_le_bytes());
    file.extend((width as i32).to_le_bytes());
    file.extend((-(height as i32)).to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(24u16.to_le_bytes());
    file.extend([0; 24]);
    for row in image.rows() {
        file.extend(row.flat_map(|Rgba([r, g, b, _])| [*b, *g, *r]));
        file.extend(&[0; 3][..padding]);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_is_a_quarter_size_bmp() {
        let start = std::time::Instant::now();
        let file = backdrop(0, 0, 1470, 1170).unwrap();
        println!("backdrop 1470x1170: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        let (w, h) = (1470 / 4, 1170 / 4);
        assert_eq!(&file[..2], b"BM");
        assert_eq!(file.len(), 54 + (((w * 3 + 3) & !3) * h) as usize);
        assert!(file[54..].iter().any(|&byte| byte != 0), "the shot is all black");
    }
}
