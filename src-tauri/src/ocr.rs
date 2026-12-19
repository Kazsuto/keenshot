// Reading the text of an image with the OCR engine built into Windows: offline, in the OCR languages the user
// installed in Windows, no model to ship.
use image::imageops::{self, FilterType};
use image::RgbaImage;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

use crate::text;

/// The error when Windows has no OCR for the language asked, or for any language of the user's profile.
pub const NO_LANGUAGE: &str = "no OCR language";

/// The engine for a language tag (`fr-FR`), or for the user's profile languages with `None`.
fn engine(language: Option<&str>) -> Result<OcrEngine, String> {
    match language {
        Some(tag) => OcrEngine::TryCreateFromLanguage(
            &Language::CreateLanguage(&HSTRING::from(tag)).map_err(text)?,
        ),
        None => OcrEngine::TryCreateFromUserProfileLanguages(),
    }
    .map_err(|_| NO_LANGUAGE.to_string())
}

/// A line of text read: the box of each word, `[x, y, width, height]` in pixels of the image read, and its text.
pub(crate) struct Line {
    pub(crate) text: String,
    pub(crate) words: Vec<[f32; 4]>,
    pub(crate) texts: Vec<String>,
}

/// The lines of text of `image`, top to bottom.
pub fn lines(image: &RgbaImage, language: Option<&str>) -> Result<Vec<String>, String> {
    Ok(read(image, language)?
        .into_iter()
        .map(|line| line.text)
        .collect())
}

/// The box of each word of an image, line by line, top to bottom: `[x, y, width, height]` in its pixels; and the
/// text of each word, line by line.
pub type Words = (Vec<Vec<[f32; 4]>>, Vec<Vec<String>>);

/// The words of `image`: see `Words`.
pub fn words(image: &RgbaImage, language: Option<&str>) -> Result<Words, String> {
    Ok(read(image, language)?
        .into_iter()
        .map(|line| (line.words, line.texts))
        .unzip())
}

/// The lines of `image`. It is read twice as large, which screen text needs: Segoe UI at 7 pt reads as nothing
/// at its size, at 8 or 9 pt with wrong digits. Taller than the engine takes, it is read in bands, cut on a blank
/// row when there is one so no line is cut in two.
pub(crate) fn read(image: &RgbaImage, language: Option<&str>) -> Result<Vec<Line>, String> {
    let engine = engine(language)?;
    let max = OcrEngine::MaxImageDimension().map_err(text)? as f64;
    let scale = (max / image.width() as f64).min(2.0);
    let band = (max / scale) as u32;
    let mut lines = Vec::new();
    let mut top = 0;
    while top < image.height() {
        let mut bottom = (top + band).min(image.height());
        if bottom < image.height() {
            bottom = (top + band / 2..bottom)
                .rev()
                .find(|&y| blank(image, y))
                .unwrap_or(bottom);
        }
        let part = imageops::crop_imm(image, 0, top, image.width(), bottom - top).to_image();
        let (width, height) = (
            (part.width() as f64 * scale) as u32,
            (part.height() as f64 * scale) as u32,
        );
        let (width, height) = (width.max(1), height.max(1));
        // Boxes come back in pixels of the enlarged band: back to the image's.
        let (fx, fy) = (
            part.width() as f32 / width as f32,
            part.height() as f32 / height as f32,
        );
        let read = recognize(
            &engine,
            &imageops::resize(&part, width, height, FilterType::CatmullRom),
        )?;
        lines.extend(read.into_iter().map(|line| {
            mended(Line {
                words: line
                    .words
                    .iter()
                    .map(|[x, y, w, h]| [x * fx, y * fy + top as f32, w * fx, h * fy])
                    .collect(),
                ..line
            })
        }));
        top = bottom;
    }
    Ok(lines)
}

/// `line` without the letters Windows reads in a box too flat to hold one: a dash drawn as a list bullet comes back
/// as the word "o-", 3 pixels high in a line of 17.
fn mended(mut line: Line) -> Line {
    let mut heights: Vec<f32> = line.words.iter().map(|word| word[3]).collect();
    heights.sort_by(f32::total_cmp);
    let Some(&usual) = heights.get(heights.len() / 2) else {
        return line;
    };
    let mut changed = false;
    for (word, text) in line.words.iter().zip(line.texts.iter_mut()) {
        let kept: String = text.chars().filter(|c| !c.is_alphanumeric()).collect();
        if word[3] * 3.0 < usual && !kept.is_empty() && kept != *text {
            *text = kept;
            changed = true;
        }
    }
    if changed {
        line.text = line.texts.join(" ");
    }
    line
}

/// The text of the first QR code found in `image`.
pub fn qr(image: &RgbaImage) -> Option<String> {
    let gray = imageops::grayscale(image);
    let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(
        gray.width() as usize,
        gray.height() as usize,
        |x, y| gray.get_pixel(x as u32, y as u32)[0],
    );
    prepared
        .detect_grids()
        .into_iter()
        .find_map(|grid| grid.decode().ok())
        .map(|(_, text)| text)
}

/// The web address `text` holds, when it holds exactly one (`www.` ones get `https://`).
pub fn link(text: &str) -> Option<String> {
    let mut links = text
        .split_whitespace()
        .map(|word| {
            word.trim_start_matches(['(', '[', '{', '<', '"', '\''])
                .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\''])
        })
        // The link goes to File Explorer (`shell::plain_url`).
        .filter(|word| crate::shell::plain_url(word))
        .filter_map(|word| match word.to_ascii_lowercase() {
            lower if lower.starts_with("https://") || lower.starts_with("http://") => {
                Some(word.to_string())
            }
            lower if lower.starts_with("www.") && lower.len() > 4 => {
                Some(format!("https://{word}"))
            }
            _ => None,
        });
    let first = links.next()?;
    links.all(|other| other == first).then_some(first)
}

/// The tags of the OCR languages installed in Windows (`fr-FR`, `en-US`).
pub fn languages() -> Result<Vec<String>, String> {
    OcrEngine::AvailableRecognizerLanguages()
        .map_err(text)?
        .into_iter()
        .map(|language| {
            language
                .LanguageTag()
                .map(|tag| tag.to_string())
                .map_err(text)
        })
        .collect()
}

/// A row of one color, where a band may end.
fn blank(image: &RgbaImage, y: u32) -> bool {
    let first = image.get_pixel(0, y);
    (1..image.width()).all(|x| image.get_pixel(x, y) == first)
}

fn recognize(engine: &OcrEngine, image: &RgbaImage) -> Result<Vec<Line>, String> {
    let mut bgra = image.as_raw().clone();
    bgra.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|pixel| pixel.swap(0, 2));
    let writer = DataWriter::new().map_err(text)?;
    writer.WriteBytes(&bgra).map_err(text)?;
    let buffer = writer.DetachBuffer().map_err(text)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        image.width() as i32,
        image.height() as i32,
    )
    .map_err(text)?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(text)?
        .join()
        .map_err(text)?;
    result
        .Lines()
        .map_err(text)?
        .into_iter()
        .map(|line| {
            let (mut words, mut texts) = (Vec::new(), Vec::new());
            for word in line.Words().map_err(text)? {
                let r = word.BoundingRect().map_err(text)?;
                words.push([r.X, r.Y, r.Width, r.Height]);
                texts.push(word.Text().map_err(text)?.to_string());
            }
            Ok(Line {
                text: line.Text().map_err(text)?.to_string(),
                words,
                texts,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_dash_read_with_a_letter_keeps_the_dash_only() {
        // As Windows read a Notepad list in Cascadia Mono.
        let line = |words: &[(&str, f32)]| Line {
            text: words
                .iter()
                .map(|(text, _)| *text)
                .collect::<Vec<_>>()
                .join(" "),
            words: words
                .iter()
                .map(|&(_, height)| [0.0, 0.0, 8.0, height])
                .collect(),
            texts: words.iter().map(|(text, _)| text.to_string()).collect(),
        };
        assert_eq!(mended(line(&[("o-", 3.0), ("Pian", 17.0)])).text, "- Pian");
        assert_eq!(mended(line(&[("a", 11.0), ("Pian", 17.0)])).text, "a Pian");
        assert_eq!(mended(line(&[("—", 2.0), ("Pian", 17.0)])).text, "— Pian");
        assert_eq!(
            mended(line(&[("o-", 3.0)])).text,
            "o-",
            "alone, nothing to compare"
        );
    }

    fn fixture() -> RgbaImage {
        image::load_from_memory(include_bytes!("../fixtures/ocr.png"))
            .unwrap()
            .to_rgba8()
    }

    #[test]
    fn reads_the_lines_of_a_capture() {
        assert_eq!(
            lines(&fixture(), None).unwrap(),
            ["Capture the text", "of any screen 2026"]
        );
    }

    #[test]
    fn finds_each_word_in_the_image() {
        let image = fixture();
        let (read, texts) = words(&image, None).unwrap();
        assert_eq!(read.iter().map(Vec::len).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(
            texts,
            [
                vec!["Capture", "the", "text"],
                vec!["of", "any", "screen", "2026"]
            ]
        );
        for line in &read {
            for &[x, y, w, h] in line {
                assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0, "{line:?}");
                assert!(x + w <= image.width() as f32 && y + h <= image.height() as f32);
            }
            assert!(
                line.windows(2).all(|pair| pair[0][0] < pair[1][0]),
                "left to right: {line:?}"
            );
        }
        assert!(
            read[1][0][1] > read[0][0][1] + read[0][0][3] / 2.0,
            "the second line is below: {read:?}"
        );
    }

    #[test]
    fn reads_a_qr_code() {
        let code = image::load_from_memory(include_bytes!("../fixtures/qr.png"))
            .unwrap()
            .to_rgba8();
        assert_eq!(qr(&code).as_deref(), Some("https://keenshot.app"));
        assert_eq!(qr(&fixture()), None);
    }

    #[test]
    fn finds_a_single_link() {
        assert_eq!(
            link("See https://keenshot.app/help.").as_deref(),
            Some("https://keenshot.app/help")
        );
        assert_eq!(
            link("(www.example.org)").as_deref(),
            Some("https://www.example.org")
        );
        assert_eq!(
            link("https://a.org and again https://a.org").as_deref(),
            Some("https://a.org")
        );
        assert_eq!(link("https://a.org or https://b.org"), None);
        assert_eq!(link("no address, nor www. alone"), None);
        assert_eq!(link("file:///C:/Windows"), None);
        assert_eq!(
            link(r"https://a.org,/root,\\host\share"),
            None,
            "no switch for File Explorer"
        );
        assert_eq!(link(r#"https://a.org/"x"#), None);
    }

    #[test]
    fn reads_a_capture_taller_than_the_engine_in_bands() {
        let text = fixture();
        let mut tall =
            RgbaImage::from_pixel(text.width(), 12_000, image::Rgba([255, 255, 255, 255]));
        imageops::replace(&mut tall, &text, 0, 0);
        imageops::replace(&mut tall, &text, 0, 4_980); // across the first band's end
        imageops::replace(&mut tall, &text, 0, 11_800);
        let read = lines(&tall, None).unwrap();
        assert_eq!(
            read.iter()
                .filter(|line| *line == "Capture the text")
                .count(),
            3,
            "{read:?}"
        );
    }
}
