//! What a capture becomes on disk: its pixels (window background and shadow, scale, border), its file
//! name (template of tokens) and its encoding (PNG, JPEG, WebP, AVIF).

use std::path::Path;

use image::codecs::avif::AvifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::{imageops, ExtendedColorType, ImageEncoder, ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::settings::Settings;
use crate::text;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Png,
    Jpeg,
    Webp,
    Avif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
            Format::Avif => "avif",
        }
    }

    /// The format a path's extension names; PNG for any other.
    pub fn of(path: &Path) -> Format {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("");
        match extension.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Format::Jpeg,
            "webp" => Format::Webp,
            "avif" => Format::Avif,
            _ => Format::Png,
        }
    }
}

/// rav1e's fastest speed: a full screen still encodes in a few seconds without its assembly.
const AVIF_SPEED: u8 = 10;
/// The 1 px border: a mid grey, seen on light and on dark pages alike.
const BORDER: Rgba<u8> = Rgba([128, 128, 128, 255]);

/// The image in `format`. `quality` (1 to 100) applies to JPEG, WebP and AVIF.
pub fn encode(image: &RgbaImage, format: Format, quality: u8) -> Result<Vec<u8>, String> {
    let quality = quality.clamp(1, 100);
    let (width, height) = image.dimensions();
    let mut bytes = Vec::new();
    match format {
        Format::Png => image
            .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
            .map_err(text)?,
        Format::Jpeg => {
            // JPEG has no transparency: transparent pixels come out white.
            let rgb: Vec<u8> = image
                .pixels()
                .flat_map(|Rgba([r, g, b, a])| {
                    let over_white = |value: u8| {
                        ((value as u16 * *a as u16 + 255 * (255 - *a as u16)) / 255) as u8
                    };
                    [over_white(*r), over_white(*g), over_white(*b)]
                })
                .collect();
            JpegEncoder::new_with_quality(&mut bytes, quality)
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(text)?
        }
        Format::Webp => {
            let encoded = webp::Encoder::from_rgba(image.as_raw(), width, height)
                .encode_simple(false, quality as f32)
                .map_err(|error| format!("WebP: {error:?}"))?;
            bytes.extend_from_slice(&encoded);
        }
        Format::Avif => AvifEncoder::new_with_speed_quality(&mut bytes, AVIF_SPEED, quality)
            .write_image(image.as_raw(), width, height, ExtendedColorType::Rgba8)
            .map_err(text)?,
    }
    Ok(bytes)
}

/// The capture as the settings want it: brought back to 100 % from a screen of `scale`, then framed.
pub fn finish(mut image: RgbaImage, scale: f64, settings: &Settings) -> RgbaImage {
    if settings.downscale && scale > 1.0 {
        let side = |length: u32| ((length as f64 / scale).round() as u32).max(1);
        image = imageops::resize(
            &image,
            side(image.width()),
            side(image.height()),
            imageops::FilterType::Lanczos3,
        );
    }
    if settings.border {
        let mut framed = RgbaImage::from_pixel(image.width() + 2, image.height() + 2, BORDER);
        imageops::replace(&mut framed, &image, 1, 1);
        image = framed;
    }
    image
}

/// How far a window's shadow reaches, in logical pixels: the margin a window on transparency keeps.
const SHADOW_REACH: f64 = 48.0;

/// A window capture made ready: on the wallpaper, `settings.window_margin` notches of 16 px from its edges,
/// or on transparency; with a shadow under it or not. `scale` is that of the window's screen.
pub fn frame_window(
    window: RgbaImage,
    scale: f64,
    settings: &Settings,
    transparent: bool,
    shadow: bool,
) -> RgbaImage {
    let px = |logical: f64| (logical * scale).round() as u32;
    let margin = match (transparent, shadow) {
        (false, _) => px(16.0 * settings.window_margin as f64),
        (true, true) => px(SHADOW_REACH),
        (true, false) => return window,
    };
    let (width, height) = (window.width() + 2 * margin, window.height() + 2 * margin);
    let mut canvas = match transparent {
        true => RgbaImage::new(width, height),
        false => wallpaper(width, height),
    };
    if shadow {
        let reach = px(SHADOW_REACH);
        let (x, y) = (
            margin as i64 - reach as i64,
            margin as i64 - reach as i64 + px(8.0) as i64,
        );
        imageops::overlay(&mut canvas, &shadow_of(&window, reach, scale), x, y);
    }
    imageops::overlay(&mut canvas, &window, margin as i64, margin as i64);
    canvas
}

/// A soft dark shape of the window, `reach` pixels larger on every side.
fn shadow_of(window: &RgbaImage, reach: u32, scale: f64) -> RgbaImage {
    // Blurred at a quarter of the size: the same look for a sixteenth of the work.
    const SHRINK: u32 = 4;
    let (width, height) = (window.width() + 2 * reach, window.height() + 2 * reach);
    let mut mask = RgbaImage::new((width / SHRINK).max(1), (height / SHRINK).max(1));
    let small = imageops::thumbnail(
        window,
        (window.width() / SHRINK).max(1),
        (window.height() / SHRINK).max(1),
    );
    imageops::replace(
        &mut mask,
        &small,
        (reach / SHRINK) as i64,
        (reach / SHRINK) as i64,
    );
    for pixel in mask.pixels_mut() {
        *pixel = Rgba([0, 0, 0, (pixel[3] as u16 * 115 / 255) as u8]); // 45 % black where the window is
    }
    let blurred = imageops::fast_blur(&mask, (16.0 * scale) as f32 / SHRINK as f32);
    imageops::resize(&blurred, width, height, imageops::FilterType::Triangle)
}

/// The wallpaper, or the desktop's plain colour, cut to cover `width` by `height`, centered.
fn wallpaper(width: u32, height: u32) -> RgbaImage {
    let image = crate::shell::wallpaper();
    let cover = (width as f64 / image.width() as f64).max(height as f64 / image.height() as f64);
    let side = |length: u32| ((length as f64 * cover).ceil() as u32).max(1);
    let (w, h) = (
        side(image.width()).max(width),
        side(image.height()).max(height),
    );
    let resized = imageops::resize(&*image, w, h, imageops::FilterType::Triangle);
    imageops::crop_imm(&resized, (w - width) / 2, (h - height) / 2, width, height).to_image()
}

/// What the tokens of a name are made of, read at the moment of the capture.
pub struct Moment {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    /// In the language of Windows.
    pub month_name: String,
    pub weekday: String,
    /// The application in front when the capture started, and the title of its window.
    pub app: String,
    pub title: String,
}

/// The file name the settings give a capture taken from `source` (application and window title).
pub fn name_for(settings: &Settings, source: (String, String)) -> String {
    name(
        &settings.template,
        &crate::shell::moment(source.0, source.1),
        settings.counter,
        settings.format,
    )
}

/// The file name `template` gives, extension included: each `{token}` replaced, the rest kept as written,
/// then made valid for Windows.
pub fn name(template: &str, moment: &Moment, counter: u64, format: Format) -> String {
    let value = |token: &str| -> Option<String> {
        Some(match token {
            "year" => format!("{:04}", moment.year),
            "month" => format!("{:02}", moment.month),
            "monthName" => moment.month_name.clone(),
            "day" => format!("{:02}", moment.day),
            "weekday" => moment.weekday.clone(),
            "hour" => format!("{:02}", moment.hour),
            "minute" => format!("{:02}", moment.minute),
            "second" => format!("{:02}", moment.second),
            "app" => moment.app.clone(),
            "title" => moment.title.clone(),
            "counter" => counter.to_string(),
            "random" => random(),
            _ => return None,
        })
    };
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let token = rest
            .find('}')
            .and_then(|end| value(&rest[1..end]).map(|value| (value, end)));
        match token {
            Some((value, end)) => {
                out.push_str(&value);
                rest = &rest[end + 1..];
            }
            // Not a token: the brace stays, it is valid in a file name.
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    format!("{}.{}", valid(&out), format.extension())
}

/// Six random letters and digits.
fn random() -> String {
    use std::hash::{BuildHasher, RandomState};
    let mut seed = RandomState::new().hash_one(std::time::SystemTime::now());
    (0..6)
        .map(|_| {
            let digit = (seed % 36) as u32;
            seed /= 36;
            char::from_digit(digit, 36).unwrap()
        })
        .collect()
}

/// A stem Windows accepts: forbidden characters become dashes, no trailing dot or space,
/// no reserved device name, at most 200 characters, never empty.
fn valid(stem: &str) -> String {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let replaced: String = stem
        .chars()
        .map(|c| {
            if c < ' ' || r#"<>:"/\|?*"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .take(200)
        .collect();
    let stem = replaced.trim_start().trim_end_matches(['.', ' ']);
    let device = stem.split('.').next().unwrap_or("").trim_end();
    if stem.is_empty() {
        "KeenShot".into()
    } else if RESERVED
        .iter()
        .any(|reserved| device.eq_ignore_ascii_case(reserved))
    {
        format!("_{stem}")
    } else {
        stem.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(title: &str) -> Moment {
        Moment {
            year: 2026,
            month: 3,
            day: 4,
            hour: 9,
            minute: 5,
            second: 7,
            month_name: "mars".into(),
            weekday: "mercredi".into(),
            app: "explorer".into(),
            title: title.into(),
        }
    }

    #[test]
    fn tokens_are_replaced_and_the_name_is_always_valid() {
        let now = moment("Docs: a/b?");
        let name = |template| name(template, &now, 7, Format::Jpeg);
        assert_eq!(
            name("{year}-{month}-{day} {hour}.{minute}.{second} {monthName}"),
            "2026-03-04 09.05.07 mars.jpg"
        );
        assert_eq!(
            name("{app} {title} n{counter} {nope} {"),
            "explorer Docs- a-b- n7 {nope} {.jpg"
        );
        assert_eq!(name("{title}"), "Docs- a-b-.jpg");
        assert_eq!(name(""), "KeenShot.jpg");
        assert_eq!(name(" ... "), "KeenShot.jpg");
        assert_eq!(name("con"), "_con.jpg");
        assert_eq!(name("lpt1.notes"), "_lpt1.notes.jpg");
        assert_eq!(name("end. "), "end.jpg");
        assert_eq!(name("{random}").len(), 10);
        assert_eq!(name(&"x".repeat(300)).len(), 204);
    }

    #[test]
    fn png_jpeg_and_webp_decode_at_source_size_and_avif_has_an_image_header() {
        use image::GenericImageView;
        let image = RgbaImage::from_fn(64, 48, |x, y| Rgba([x as u8 * 4, y as u8 * 5, 90, 255]));
        let png = encode(&image, Format::Png, 85).unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().to_rgba8(), image);
        let jpeg = encode(&image, Format::Jpeg, 85).unwrap();
        assert_eq!(
            image::load_from_memory(&jpeg).unwrap().dimensions(),
            (64, 48)
        );
        let small = encode(&image, Format::Jpeg, 10).unwrap();
        assert!(small.len() < jpeg.len(), "quality changes the JPEG size");
        let webp = encode(&image, Format::Webp, 85).unwrap();
        assert_eq!(&webp[8..12], b"WEBP");
        let decoded = webp::Decoder::new(&webp).decode().unwrap();
        assert_eq!((decoded.width(), decoded.height()), (64, 48));
        // The build has an AVIF encoder only. Check the image spatial extents box.
        let avif = encode(&image, Format::Avif, 85).unwrap();
        assert_eq!(&avif[4..12], b"ftypavif");
        let extents = avif.windows(16).find(|b| b.starts_with(b"ispe")).unwrap();
        assert_eq!(&extents[8..12], &64u32.to_be_bytes());
        assert_eq!(&extents[12..16], &48u32.to_be_bytes());
    }

    #[test]
    fn finish_scales_back_to_100_percent_then_frames() {
        let settings = Settings {
            downscale: true,
            border: true,
            ..Settings::default()
        };
        let framed = finish(RgbaImage::new(600, 450), 1.5, &settings);
        assert_eq!(framed.dimensions(), (402, 302));
        assert_eq!(*framed.get_pixel(0, 0), BORDER);
        assert_eq!(*framed.get_pixel(1, 1), Rgba([0, 0, 0, 0]));
        assert_eq!(
            finish(RgbaImage::new(600, 450), 1.5, &Settings::default()).dimensions(),
            (600, 450)
        );
    }

    #[test]
    fn a_window_gets_its_margin_its_background_and_its_shadow() {
        let window = RgbaImage::from_pixel(200, 100, Rgba([250, 250, 250, 255]));
        let settings = Settings {
            window_margin: 3,
            ..Settings::default()
        };
        assert_eq!(
            frame_window(window.clone(), 1.5, &settings, true, false),
            window,
            "nothing to add"
        );

        // On transparency, the margin is the reach of the shadow; under the window, the shadow shows.
        let shadowed = frame_window(window.clone(), 1.0, &settings, true, true);
        assert_eq!(shadowed.dimensions(), (200 + 96, 100 + 96));
        assert_eq!(
            shadowed.get_pixel(0, 0)[3],
            0,
            "the corner stays transparent"
        );
        assert!(
            shadowed.get_pixel(148, 48 + 100 + 6)[3] > 40,
            "a shadow under the window"
        );
        assert_eq!(
            *shadowed.get_pixel(100, 60),
            Rgba([250, 250, 250, 255]),
            "the window is on top"
        );

        // On the wallpaper, 3 notches of 16 px at 150 %, every pixel opaque.
        let framed = frame_window(window, 1.5, &settings, false, false);
        assert_eq!(framed.dimensions(), (200 + 144, 100 + 144));
        assert!(framed.pixels().all(|pixel| pixel[3] == 255));
    }
}
