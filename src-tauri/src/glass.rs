//! Shot of the screen behind a surface, for the computed glass.

use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, SetStretchBltMode,
    StretchBlt, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
};

/// The shot only ever shows under a 16 px blur or more: a quarter of the size is enough
/// and keeps the image sent to the UI small.
const SCALE: i32 = 4;

/// BMP file of a screen rectangle (physical pixels, virtual-screen coordinates), shrunk by `SCALE`.
/// A plain GDI copy: no capture session to open, and windows excluded from capture
/// (every KeenShot surface) are left out of it.
pub fn backdrop(x: i32, y: i32, width: i32, height: i32) -> Result<Vec<u8>, String> {
    let (w, h) = ((width / SCALE).max(1), (height / SCALE).max(1));
    let stride = (w * 3 + 3) & !3; // 24-bit rows are padded to 4 bytes, in memory and in the file alike
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: 40,
            biWidth: w,
            biHeight: -h, // negative: rows run top-down
            biPlanes: 1,
            biBitCount: 24,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        let result = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|error| error.to_string())
            .and_then(|bitmap| {
                let previous = SelectObject(memory, bitmap.into());
                SetStretchBltMode(memory, HALFTONE);
                let copied = StretchBlt(memory, 0, 0, w, h, Some(screen), x, y, width, height, SRCCOPY).as_bool();
                let pixels = std::slice::from_raw_parts(bits as *const u8, (stride * h) as usize);
                let file = copied.then(|| bmp(w, h, 24, pixels));
                SelectObject(memory, previous);
                let _ = DeleteObject(bitmap.into());
                file.ok_or_else(|| "the screen copy failed".to_string())
            });
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        result
    }
}

/// BMP file from top-down rows of `bits` per pixel (24 or 32), each row padded to 4 bytes.
pub fn bmp(width: i32, height: i32, bits: u16, pixels: &[u8]) -> Vec<u8> {
    let mut file = Vec::with_capacity(54 + pixels.len());
    file.extend(b"BM");
    file.extend((54 + pixels.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(54u32.to_le_bytes());
    file.extend(40u32.to_le_bytes());
    file.extend(width.to_le_bytes());
    file.extend((-height).to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(bits.to_le_bytes());
    file.extend([0; 24]);
    file.extend(pixels);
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
