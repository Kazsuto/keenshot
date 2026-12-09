//! Feedback for an agent: the numbered notes of an editor (`USAGE.md`), sent with the image they point at.
//! Each sending writes `<app_data>/feedback/<id>/`: `annotated.png`, `original.png` (the image, its added pictures
//! and its masks, nothing else), `feedback.json` and `feedback.md`, and copies the Markdown for the agent. The text
//! under each note is read on the masked image, so nothing blurred, pixelated or blacked out leaves. The editor's
//! project goes apart, in `feedback-projects/<id>.keenshot`: its image is not masked, and the agent never sees it.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::{editor, history, marks, ocr, settings, shell, text, thumbs};

const FOLDER: &str = "feedback";
const PROJECTS: &str = "feedback-projects";
const ANNOTATED: &str = "annotated.png";
const ORIGINAL: &str = "original.png";
const JSON: &str = "feedback.json";
const MARKDOWN: &str = "feedback.md";
/// A note on a point gives the line read under it, or the nearest one within this many pixels.
const NEAR: f32 = 40.0;
/// Feedback is kept as long as the history, and at least this many days.
const KEPT_DAYS: u16 = 7;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Open,
    Done,
}

/// A note as the editor sends it, in pixels of the image: an area, or a point when `width` and `height` are 0.
#[derive(Deserialize)]
pub struct Note {
    id: u64,
    x: i64,
    y: i64,
    width: u32,
    height: u32,
    text: String,
    state: State,
    reply: String,
    after: u64,
}

/// A note as `feedback.json` keeps it: numbered, with the text read under it.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Sent {
    n: usize,
    id: u64,
    x: i64,
    y: i64,
    width: u32,
    height: u32,
    text: String,
    read: String,
    state: State,
    reply: String,
    after: Option<u64>,
}

/// `feedback.json`, the source of truth for an agent; `rev` counts the sendings of this feedback.
#[derive(Serialize, Deserialize, PartialEq, Debug)]
struct Feedback {
    feedback: u64,
    rev: u32,
    created: String,
    app: String,
    title: String,
    annotated: String,
    original: String,
    width: u32,
    height: u32,
    notes: Vec<Sent>,
}

/// What the editor keeps of a sending: the feedback its next sending goes to again.
#[derive(Serialize)]
pub struct Sending {
    feedback: u64,
    rev: u32,
}

fn data(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(text)
}

/// Sends editor `label`'s notes: writes the feedback folder `feedback` (a new one when 0), keeps the project apart,
/// and copies the Markdown for the agent. `original` is the image with its pictures and masks only.
pub fn send(
    app: &AppHandle,
    label: &str,
    annotated: RgbaImage,
    original: RgbaImage,
    notes: Vec<Note>,
    project: &[u8],
    feedback: u64,
) -> Result<Sending, String> {
    if notes.is_empty() {
        return Err("there is no note to send".into());
    }
    if annotated.dimensions() != original.dimensions() {
        return Err("the two images differ in size".into());
    }
    let (app_name, title) = editor::source(label)?;
    let settings = settings::get(app);
    let id = match feedback {
        0 => history::now_id(),
        id => id,
    };
    let folder = data(app)?.join(FOLDER).join(id.to_string());
    let rev = fs::read(folder.join(JSON))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Feedback>(&bytes).ok())
        .map_or(1, |previous| previous.rev + 1);
    thumbs::write(app, &annotated, &folder.join(ANNOTATED))?;
    thumbs::write(app, &original, &folder.join(ORIGINAL))?;
    let read = under(&original, &notes, settings.text_language.as_deref());
    let sent = Feedback {
        feedback: id,
        rev,
        created: now(),
        app: app_name,
        title,
        annotated: ANNOTATED.into(),
        original: ORIGINAL.into(),
        width: original.width(),
        height: original.height(),
        notes: notes
            .into_iter()
            .zip(read)
            .enumerate()
            .map(|(index, (note, read))| Sent {
                n: index + 1,
                id: note.id,
                x: note.x,
                y: note.y,
                width: note.width,
                height: note.height,
                text: note.text,
                read,
                state: note.state,
                reply: note.reply,
                after: (note.after != 0).then_some(note.after),
            })
            .collect(),
    };
    crate::write_whole(
        &folder.join(JSON),
        &serde_json::to_vec_pretty(&sent).map_err(text)?,
    )?;
    let markdown = markdown(&sent, &folder, settings.french());
    crate::write_whole(&folder.join(MARKDOWN), markdown.as_bytes())?;
    keep_project(app, id, project)?;
    shell::copy_text(&markdown)?;
    crate::commands::trace(format_args!(
        "editor_feedback {label} {id} rev {rev}, {} notes",
        sent.notes.len()
    ));
    Ok(Sending { feedback: id, rev })
}

/// The editor's project, out of the folder the agent reads, naming its feedback: what reopens this feedback later.
fn keep_project(app: &AppHandle, id: u64, project: &[u8]) -> Result<(), String> {
    let mut project: serde_json::Value = serde_json::from_slice(project).map_err(text)?;
    let fields = project
        .as_object_mut()
        .ok_or("the project is not a KeenShot project")?;
    fields.insert("feedback".into(), id.into());
    let file = data(app)?
        .join(PROJECTS)
        .join(format!("{id}.{}", editor::PROJECT));
    crate::write_whole(&file, &serde_json::to_vec(&project).map_err(text)?)
}

/// The text under each note, read on `image`: an area's lines, or the line at a point. Empty where nothing reads,
/// or when Windows has no OCR language.
fn under(image: &RgbaImage, notes: &[Note], language: Option<&str>) -> Vec<String> {
    fn failed<T: Default>(error: String) -> T {
        eprintln!("feedback text: {error}");
        T::default()
    }
    // Read once, for every note on a point.
    let mut whole: Option<Vec<ocr::Line>> = None;
    notes
        .iter()
        .map(|note| {
            if note.width == 0 && note.height == 0 {
                let lines =
                    whole.get_or_insert_with(|| ocr::read(image, language).unwrap_or_else(failed));
                return line_at(lines, note.x as f32, note.y as f32)
                    .unwrap_or_default()
                    .to_string();
            }
            let clip = |at: i64, length: u32, most: u32| {
                (
                    at.clamp(0, most as i64) as u32,
                    at.saturating_add(length as i64).clamp(0, most as i64) as u32,
                )
            };
            let (left, right) = clip(note.x, note.width, image.width());
            let (top, bottom) = clip(note.y, note.height, image.height());
            if right <= left || bottom <= top {
                return String::new();
            }
            let area = imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
            ocr::lines(&area, language)
                .map(|lines| lines.join(" "))
                .unwrap_or_else(failed)
        })
        .collect()
}

/// The line one of whose words holds the point, or else the nearest one within `NEAR` pixels.
fn line_at(lines: &[ocr::Line], x: f32, y: f32) -> Option<&str> {
    let distance = |&[left, top, width, height]: &[f32; 4]| {
        let dx = (left - x).max(x - left - width).max(0.0);
        let dy = (top - y).max(y - top - height).max(0.0);
        dx.hypot(dy)
    };
    lines
        .iter()
        .filter_map(|line| {
            let nearest = line.words.iter().map(distance).min_by(f32::total_cmp)?;
            (nearest <= NEAR).then_some((nearest, line.text.as_str()))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, text)| text)
}

/// The time now in UTC, as `2026-12-09T10:12:00Z`.
fn now() -> String {
    // SAFETY: no argument, no pointer: returns the system time by value.
    let time = unsafe { windows::Win32::System::SystemInformation::GetSystemTime() };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond
    )
}

/// The feedback as the agent reads it, in the interface's language: where the images are, where they come from,
/// one entry per note, and what to answer. `feedback.md`, and what is copied.
fn markdown(sent: &Feedback, folder: &Path, french: bool) -> String {
    let say = |key: &str| {
        let key = format!("feedback.{key}");
        marks::interface(&key, french).unwrap_or(key)
    };
    let fill = |key: &str, values: &[(&str, &dyn std::fmt::Display)]| {
        values.iter().fold(say(key), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), &value.to_string())
        })
    };
    let (id, rev) = (&sent.feedback, &sent.rev);
    let mut out = format!("# {}\n\n", fill("heading", &[("id", id), ("rev", rev)]));
    for (key, name) in [("annotated", &sent.annotated), ("original", &sent.original)] {
        out += &format!("- {} {}\n", say(key), folder.join(name).display());
    }
    let source: Vec<&str> = [sent.app.as_str(), sent.title.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    if !source.is_empty() {
        out += &format!("- {} {}\n", say("source"), source.join(", "));
    }
    out += &format!(
        "- {}\n\n## {}\n\n",
        fill("size", &[("width", &sent.width), ("height", &sent.height)]),
        say("notes")
    );
    for note in &sent.notes {
        let place = match (note.width, note.height) {
            (0, 0) => fill("point", &[("x", &note.x), ("y", &note.y)]),
            _ => fill(
                "area",
                &[
                    ("x", &note.x),
                    ("y", &note.y),
                    ("width", &note.width),
                    ("height", &note.height),
                ],
            ),
        };
        let text = note.text.replace('\n', "\n   ");
        out += &format!("{}. {place} {text}\n", note.n);
        if !note.read.is_empty() {
            out += &format!("   {} {}\n", say("read"), note.read);
        }
    }
    out + &format!("\n{}\n", fill("ask", &[("id", id), ("rev", rev)]))
}

/// Drops the feedback older than the history keeps, and than `KEPT_DAYS`: at launch.
pub fn prune(app: &AppHandle) {
    let Ok(data) = data(app) else {
        return;
    };
    let days = settings::get(app).history_days.max(KEPT_DAYS) as u64;
    let Some(oldest) = SystemTime::now().checked_sub(Duration::from_secs(days * 24 * 60 * 60))
    else {
        return;
    };
    for folder in [FOLDER, PROJECTS] {
        for entry in fs::read_dir(data.join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            // A feedback folder is as old as its last sending.
            let changed = fs::metadata(path.join(JSON))
                .or_else(|_| entry.metadata())
                .and_then(|meta| meta.modified());
            if changed.is_ok_and(|time| time < oldest) {
                remove(&path);
            }
        }
    }
}

/// Removes every feedback, with the history.
pub fn clear(app: &AppHandle) {
    if let Ok(data) = data(app) {
        for folder in [FOLDER, PROJECTS] {
            remove(&data.join(folder));
        }
    }
}

fn remove(path: &Path) {
    let removed = match path.is_dir() {
        true => fs::remove_dir_all(path),
        false => fs::remove_file(path),
    };
    if let Err(error) = removed.or_else(|error| match error.kind() {
        ErrorKind::NotFound => Ok(()),
        _ => Err(error),
    }) {
        eprintln!("feedback {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, words: &[[f32; 4]]) -> ocr::Line {
        ocr::Line {
            text: text.into(),
            words: words.to_vec(),
        }
    }

    #[test]
    fn a_point_gives_the_line_of_its_word_or_the_nearest_one() {
        let lines = [
            line(
                "Save the order",
                &[[10.0, 10.0, 40.0, 12.0], [60.0, 10.0, 30.0, 12.0]],
            ),
            line("Cancel", &[[10.0, 60.0, 50.0, 12.0]]),
        ];
        assert_eq!(line_at(&lines, 70.0, 15.0), Some("Save the order"));
        assert_eq!(line_at(&lines, 30.0, 45.0), Some("Cancel"), "nearer below");
        assert_eq!(
            line_at(&lines, 30.0, 35.0),
            Some("Save the order"),
            "nearer above"
        );
        assert_eq!(line_at(&lines, 300.0, 15.0), None, "too far");
        assert_eq!(line_at(&[], 0.0, 0.0), None);
    }

    fn sent() -> Feedback {
        let note = |n, width, height, text: &str, read: &str| Sent {
            n,
            id: n as u64 + 6,
            x: 412,
            y: 230,
            width,
            height,
            text: text.into(),
            read: read.into(),
            state: State::Open,
            reply: String::new(),
            after: None,
        };
        Feedback {
            feedback: 1765290000456,
            rev: 2,
            created: "2026-12-09T10:12:00Z".into(),
            app: "chrome.exe".into(),
            title: "Order - Shop".into(),
            annotated: ANNOTATED.into(),
            original: ORIGINAL.into(),
            width: 1920,
            height: 1080,
            notes: vec![
                note(1, 180, 40, "The button\nspills over", "Confirm the order"),
                note(2, 0, 0, "Wrong colour", ""),
            ],
        }
    }

    #[test]
    fn the_markdown_numbers_each_note_and_says_where_it_is() {
        let folder = Path::new(r"C:\data\feedback\1765290000456");
        let text = markdown(&sent(), folder, false);
        for expected in [
            "1765290000456",
            "rev 2",
            &folder.join(ANNOTATED).display().to_string(),
            &folder.join(ORIGINAL).display().to_string(),
            "chrome.exe, Order - Shop",
            "1920 × 1080",
            "1. ",
            "412, 230",
            "180 × 40",
            "The button\n   spills over",
            "Confirm the order",
            "2. ",
            "Wrong colour",
            "reply_feedback",
        ] {
            assert!(
                text.contains(expected),
                "{expected:?} missing from:\n{text}"
            );
        }
        assert_eq!(text.matches("Confirm the order").count(), 1);
        for french in [false, true] {
            let text = markdown(&sent(), folder, french);
            assert!(!text.contains("feedback."), "a text is missing:\n{text}");
            assert!(!text.contains('{'), "a value is not filled in:\n{text}");
        }
    }

    #[test]
    fn feedback_json_reads_back() {
        let json = serde_json::to_string(&sent()).unwrap();
        assert!(json.contains(r#""state":"open""#) && json.contains(r#""after":null"#));
        assert_eq!(serde_json::from_str::<Feedback>(&json).unwrap(), sent());
    }

    #[test]
    fn reads_the_text_of_an_area_and_at_a_point_and_nothing_under_black() {
        let mut image = image::load_from_memory(include_bytes!("../fixtures/ocr.png"))
            .unwrap()
            .to_rgba8();
        let (width, height) = image.dimensions();
        let [x, y, w, h] = ocr::read(&image, None).unwrap()[1].words[1];
        let note = |x, y, width, height| Note {
            id: 1,
            x,
            y,
            width,
            height,
            text: String::new(),
            state: State::Open,
            reply: String::new(),
            after: 0,
        };
        let notes = [
            note(0, 0, width, height),
            note((x + w / 2.0) as i64, (y + h / 2.0) as i64, 0, 0),
            note(-50, -50, 20, 20),
        ];
        assert_eq!(
            under(&image, &notes, None),
            [
                "Capture the text of any screen 2026",
                "of any screen 2026",
                ""
            ]
        );
        // Blacked out, as a mask leaves it: nothing is read back.
        imageops::replace(
            &mut image,
            &RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255])),
            0,
            0,
        );
        assert_eq!(under(&image, &notes, None), ["", "", ""]);
    }
}
