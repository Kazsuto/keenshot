//! What was drawn over the film. `drawings.bin` holds one record for each version of a drawing, the shape the editor
//! opens again and its transparent picture, one for each picture that was pasted, however many drawings show it, and one
//! for each sound that was added. The descriptor says when each drawing shows. A record never changes, so an undo finds
//! it again. Those nothing needs any more leave when the project is saved or received, or when the file is full.
use super::*;
use admission::member;
use effects::Effect;
use sha2::{Digest, Sha256};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::os::windows::fs::OpenOptionsExt;
use storage::occupied;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};

pub(crate) const NAME: &str = "drawings.bin";
/// In one project. A take that moves its drawings makes several of each.
pub(crate) const MAX: usize = 1000;
/// The file or the disk has no room for another record, even without what nothing needs any more.
pub(crate) const FULL: &str = "no room for this drawing";
const MAX_SHAPE: usize = 2 * 1024 * 1024;
const MAX_FILE: u64 = 1024 * 1024 * 1024;
const MAX_RECORDS: usize = 100_000;
/// The digest, then the length of the body.
const HEAD: usize = 32 + 4;
const KINDS: [&str; 13] = [
    "pencil", "hl", "arrow", "rect", "rectf", "ell", "ellf", "text", "image", "count", "mask",
    "zoom", "spot",
];

/// One drawing on the source clock. `picture` names its record: the SHA-256 of its body.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Drawing {
    pub span: Range<i64>,
    pub picture: String,
    /// How long it takes to appear, and to go away.
    #[serde(default, skip_serializing_if = "crate::timeline::is_zero")]
    pub enter: i64,
    #[serde(default, skip_serializing_if = "crate::timeline::is_zero")]
    pub exit: i64,
}

impl Drawing {
    pub(super) fn valid(&self, duration: i64) -> bool {
        let Range { start, end } = self.span;
        0 <= start
            && start < end
            && end <= duration
            && named(&self.picture)
            && self.enter >= 0
            && self.exit >= 0
            && self
                .enter
                .checked_add(self.exit)
                .is_some_and(|fades| fades <= end - start)
    }

    /// How much of it shows at `at`, of 255.
    pub(crate) fn share(&self, at: i64) -> u8 {
        if !self.span.contains(&at) {
            return 0;
        }
        let ramp = |elapsed: i64, length: i64| {
            if elapsed >= length {
                1.
            } else {
                elapsed as f64 / length as f64
            }
        };
        let shown = ramp(at - self.span.start, self.enter).min(ramp(self.span.end - at, self.exit));
        (shown * 255.).round() as u8
    }

    /// It appears or goes away little by little during `shown`.
    pub(crate) fn fades(&self, shown: &Range<i64>) -> bool {
        let Range { start, end } = self.span;
        let during = |from: i64, to: i64| from < to && shown.start < to && from < shown.end;
        during(start, start + self.enter) || during(end - self.exit, end)
    }
}

pub(crate) fn named(picture: &str) -> bool {
    picture.len() == 64
        && picture
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn name(digest: &[u8]) -> String {
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The most a PNG of this size takes: its pixels, and some room around them. None is refused for being hard to pack.
const fn weight((w, h): (u32, u32)) -> usize {
    w as usize * h as usize * 4 + 1024 * 1024
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shape {
    /// Left, top, width and height of the picture, in pixels of the film.
    at: [u32; 4],
    scale: f64,
    /// The record of the picture that was pasted, for an image alone.
    pasted: Option<String>,
    item: serde_json::Map<String, serde_json::Value>,
    #[serde(skip)]
    effect: Option<Effect>,
}

/// The body of a drawing: the length of its shape, the shape, its picture.
fn parts(body: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = body.split_first_chunk::<4>()?;
    rest.split_at_checked(u32::from_le_bytes(*length) as usize)
}

/// The body of a picture that was pasted is a PNG and nothing else.
fn pasted(body: &[u8]) -> bool {
    body.starts_with(b"\x89PNG")
}

fn png(bytes: &[u8]) -> Result<image::ImageReader<std::io::Cursor<&[u8]>>, String> {
    let input = std::io::Cursor::new(bytes);
    let size = image::ImageReader::with_format(input.clone(), image::ImageFormat::Png)
        .into_dimensions()
        .map_err(text)?;
    if size.0.max(size.1) > 8192 || size.0 * size.1 > 8192 * 4096 || bytes.len() > weight(size) {
        return Err("invalid drawing".into());
    }
    let reader = image::ImageReader::with_format(input, image::ImageFormat::Png);
    Ok(reader)
}

/// The picture a PNG holds, no larger than its record may say.
fn decode(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    Ok(png(bytes)?.decode().map_err(text)?.into_rgba8())
}

fn shape(body: &[u8], (w, h): (u32, u32)) -> Result<Shape, String> {
    let (shape, picture) = parts(body).ok_or("truncated drawing")?;
    if shape.len() > MAX_SHAPE {
        return Err("drawing too large".into());
    }
    let mut shape: Shape = serde_json::from_slice(shape).map_err(text)?;
    let [x, y, width, height] = shape.at;
    let kind = shape.item.get("kind").and_then(|kind| kind.as_str());
    let kind = kind.filter(|kind| KINDS.contains(kind));
    if kind.is_none()
        || !(shape.scale > 0. && shape.scale <= 100.)
        || width == 0
        || height == 0
        || x.checked_add(width).is_none_or(|right| right > w)
        || y.checked_add(height).is_none_or(|bottom| bottom > h)
        || png(picture)?.into_dimensions().map_err(text)? != (width, height)
        || (kind == Some("image")) != shape.pasted.as_deref().is_some_and(named)
        || (kind != Some("image") && shape.pasted.is_some())
    {
        return Err("invalid drawing".into());
    }
    shape.effect = Effect::of(&shape.item, shape.scale)?;
    Ok(shape)
}

/// Another part of the app can hold the file for a moment.
pub(super) fn patiently<T>(mut act: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let mut last = act();
    for _ in 0..40 {
        if last.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        last = act();
    }
    last
}

/// The records of a file, up to the first one a stop left unfinished.
struct Records<'a> {
    file: &'a File,
    found: HashMap<String, Range<u64>>,
    /// How many there are, one written again included.
    count: usize,
    /// Where the next one goes.
    end: u64,
    /// The last one that waits for the edit that needs it: a pasted picture or a sound.
    last_loose: Option<String>,
}

impl<'a> Records<'a> {
    fn of(mut file: &'a File) -> Result<Self, String> {
        // What is past the limits is not there: a received file can hold anything.
        let length = file.metadata().map_err(text)?.len().min(MAX_FILE);
        let mut records = Self {
            file,
            found: HashMap::new(),
            count: 0,
            end: 0,
            last_loose: None,
        };
        for _ in 0..MAX_RECORDS {
            if records.end + HEAD as u64 > length {
                break;
            }
            let mut head = [0; HEAD + 4];
            file.seek(SeekFrom::Start(records.end)).map_err(text)?;
            let whole = records.end + head.len() as u64 <= length;
            let head = if whole {
                &mut head[..]
            } else {
                &mut head[..HEAD]
            };
            file.read_exact(head).map_err(text)?;
            let (digest, rest) = head.split_at(32);
            let (body, start) = rest.split_at(4);
            let body = body.first_chunk().map_or(0, |n| u32::from_le_bytes(*n));
            let at = records.end + HEAD as u64;
            let next = at + u64::from(body);
            if body == 0 || next > length {
                break;
            }
            let digest = name(digest);
            if pasted(start) || sounds::is(start) {
                records.last_loose = Some(digest.clone());
            }
            // Written again, the first one was damaged.
            records.found.insert(digest, at..next);
            records.count += 1;
            records.end = next;
        }
        Ok(records)
    }

    /// The body `name` stands for, or nothing when it is not there as it was written.
    fn get(&self, wanted: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(at) = self.found.get(wanted) else {
            return Ok(None);
        };
        let length = (at.end - at.start) as usize;
        let sound = 4 + 4 * media::sample_at(sounds::LONGEST);
        if length > sound.max(4 + MAX_SHAPE + weight((8192, 4096))) {
            return Ok(None);
        }
        let mut bytes = vec![0; length];
        let mut file = self.file;
        file.seek(SeekFrom::Start(at.start)).map_err(text)?;
        file.read_exact(&mut bytes).map_err(text)?;
        Ok((name(&Sha256::digest(&bytes)) == wanted).then_some(bytes))
    }

    /// Those of `drawings` that show whole and inside the film. `unknown`: their pictures come from another PC, and
    /// each one is read to its end.
    fn whole(
        &self,
        drawings: &[Drawing],
        film: (u32, u32),
        unknown: bool,
    ) -> Result<HashSet<String>, String> {
        let mut good = HashSet::new();
        let mut tried = HashSet::new();
        for Drawing { picture, .. } in drawings {
            if !tried.insert(picture.clone()) {
                continue;
            }
            let Some(body) = self.get(picture)? else {
                continue;
            };
            let Ok(shape) = shape(&body, film) else {
                continue;
            };
            let opens = |png: &[u8]| !unknown || decode(png).is_ok();
            if !parts(&body).is_some_and(|(_, picture)| opens(picture)) {
                continue;
            }
            if let Some(image) = shape.pasted {
                if tried.insert(image.clone()) {
                    let body = self.get(&image)?;
                    if body.is_some_and(|body| pasted(&body) && png(&body).is_ok() && opens(&body))
                    {
                        good.insert(image.clone());
                    }
                }
                if !good.contains(&image) {
                    continue;
                }
            }
            good.insert(picture.clone());
        }
        Ok(good)
    }

    /// How long the sounds of these clips are, those that are there, whole.
    fn heard(&self, clips: &[sounds::Clip]) -> Result<HashMap<String, i64>, String> {
        let mut lengths = HashMap::new();
        let mut tried = HashSet::new();
        for clip in clips.iter().filter(|clip| tried.insert(&clip.sound)) {
            let body = self.get(&clip.sound)?;
            if let Some(length) = body.and_then(|body| sounds::length(&body)) {
                lengths.insert(clip.sound.clone(), length);
            }
        }
        Ok(lengths)
    }

    /// A picture that was pasted, or painted for the background, is there.
    fn paints(&self, name: &str, unknown: bool) -> Result<bool, String> {
        let body = self.get(name)?;
        let opens = |body: &[u8]| pasted(body) && png(body).is_ok();
        Ok(body.is_some_and(|body| opens(&body) && (!unknown || decode(&body).is_ok())))
    }

    /// Writes to `output` those of these names that are there, with the pictures they were pasted from.
    fn copy<'n>(
        &self,
        output: &mut File,
        names: impl IntoIterator<Item = &'n str>,
    ) -> Result<(), String> {
        let mut seen = HashSet::new();
        for picture in names {
            if !seen.insert(picture.to_owned()) {
                continue;
            }
            let Some(body) = self.get(picture)? else {
                continue;
            };
            if let Some(image) = source(&body).filter(|image| seen.insert(image.clone())) {
                if let Some(body) = self.get(&image)? {
                    write(output, &body)?;
                }
            }
            write(output, &body)?;
        }
        output.sync_all().map_err(text)
    }
}

/// The picture a drawing was pasted from.
fn source(body: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Pasted {
        pasted: Option<String>,
    }
    let (shape, _) = parts(body)?;
    serde_json::from_slice::<Pasted>(shape).ok()?.pasted
}

/// Every drawing of `project` is there, unchanged and inside the film, and every sound.
pub(super) fn checked(folder: &Path, project: &Project) -> Result<Option<File>, String> {
    if project.records().next().is_none() {
        return Ok(None);
    }
    let file = member(folder, NAME)?;
    let records = Records::of(&file)?;
    let good = records.whole(&project.drawings, project.size, false)?;
    if !project.drawings.iter().all(|d| good.contains(&d.picture)) {
        return Err("missing drawing".into());
    }
    if let Some(name) = project.background() {
        if !records.paints(name, false)? {
            return Err("missing background".into());
        }
    }
    let heard = records.heard(&project.sounds)?;
    if !project
        .sounds
        .iter()
        .all(|clip| heard.get(&clip.sound) == Some(&clip.total))
    {
        return Err("missing sound".into());
    }
    Ok(Some(file))
}

/// Takes out of `project` the drawings and the sounds that are not in `folder` any more, whole, and says whether there
/// were any. A damaged one never costs the film.
pub(super) fn salvage(folder: &Path, project: &mut Project, unknown: bool) -> Result<bool, String> {
    let before = project.records().count();
    if before == 0 {
        return Ok(false);
    }
    let (good, heard, painted) = if occupied(&folder.join(NAME))? {
        let file = member(folder, NAME)?;
        let records = Records::of(&file)?;
        let good = records.whole(&project.drawings, project.size, unknown)?;
        let name = project.background();
        let painted = name.map(|name| records.paints(name, unknown)).transpose()?;
        (good, records.heard(&project.sounds)?, painted)
    } else {
        Default::default()
    };
    project.drawings.retain(|d| good.contains(&d.picture));
    project
        .sounds
        .retain(|clip| heard.get(&clip.sound) == Some(&clip.total));
    // The film takes its place: what the format leaves out must not come back.
    if painted != Some(true) {
        if let Some(backdrop) = &mut project.backdrop {
            backdrop.picture = None;
        }
    }
    Ok(project.records().count() < before)
}

/// Writes to a new file of `work` what these names of `folder` need, and no more.
pub(super) fn copy<'n>(
    folder: &Path,
    work: &Path,
    names: impl Iterator<Item = &'n str>,
) -> Result<(), String> {
    let mut names = names.peekable();
    if names.peek().is_none() || !occupied(&folder.join(NAME))? {
        return Ok(());
    }
    let mut output = File::create_new(work.join(NAME)).map_err(text)?;
    copy_to(&member(folder, NAME)?, &mut output, names)
}

pub(super) fn copy_to<'n>(
    file: &File,
    output: &mut File,
    names: impl Iterator<Item = &'n str>,
) -> Result<(), String> {
    Records::of(file)?.copy(output, names)
}

/// The sound of `clip` is there, whole and as long as it says.
pub(crate) fn holds(folder: &Path, clip: &sounds::Clip) -> Result<bool, String> {
    let file = patiently(|| member(folder, NAME))?;
    let heard = Records::of(&file)?.heard(std::slice::from_ref(clip))?;
    Ok(heard.get(&clip.sound) == Some(&clip.total))
}

/// Where the body of each of these records is.
pub(super) fn places<'n>(
    file: &File,
    names: impl Iterator<Item = &'n str>,
) -> Result<Vec<Range<u64>>, String> {
    let records = Records::of(file)?;
    names
        .map(|name| {
            records
                .found
                .get(name)
                .cloned()
                .ok_or("missing sound".into())
        })
        .collect()
}

fn write(output: &mut File, body: &[u8]) -> Result<(), String> {
    let mut head = Sha256::digest(body).to_vec();
    head.extend_from_slice(&(body.len() as u32).to_le_bytes());
    let written = output
        .write_all(&head)
        .and_then(|()| output.write_all(body));
    written.map_err(|error| match error.kind() {
        std::io::ErrorKind::StorageFull => FULL.into(),
        _ => text(error),
    })
}

/// Adds a record to a draft of ours, a drawing, a picture that was pasted or a sound, and returns its name. Once it has,
/// no stop can take the record away: a document may name it.
pub(crate) fn add(folder: &Path, body: &[u8], film: (u32, u32)) -> Result<String, String> {
    let from = if pasted(body) {
        png(body).map(|_| None)?
    } else if sounds::is(body) {
        sounds::length(body).map(|_| None).ok_or("invalid sound")?
    } else {
        shape(body, film)?.pasted
    };
    let path = folder.join(NAME);
    if occupied(&path)? {
        drop(patiently(|| member(folder, NAME))?);
    }
    let mut file = patiently(|| {
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(FILE_SHARE_READ.0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&path)
            .map_err(text)
    })?;
    let records = Records::of(&file)?;
    // Being there is not enough: it can be damaged.
    let whole = |picture: &str| Ok::<_, String>(records.get(picture)?.is_some());
    if let Some(from) = from {
        if !whole(&from)? {
            return Err("missing picture".into());
        }
    }
    let picture = name(&Sha256::digest(body));
    if whole(&picture)? {
        return Ok(picture);
    }
    let (end, count) = (records.end, records.count);
    if end + (HEAD + body.len()) as u64 > MAX_FILE || count >= MAX_RECORDS {
        return Err(FULL.into());
    }
    // What a stop left unfinished would hide the next ones.
    file.set_len(end).map_err(text)?;
    file.seek(SeekFrom::Start(end)).map_err(text)?;
    write(&mut file, body)?;
    file.sync_all().map_err(text)?;
    Ok(picture)
}

// ponytail: one lock for every project, one for each if two ever wait for each other.
static KEEPING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Adds a record and, when there is no room for it, first takes away those that `used` does not name. One at a time: a
/// drawing and a pasted picture can come together.
pub(crate) fn keep(
    folder: &Path,
    body: &[u8],
    film: (u32, u32),
    used: impl FnOnce() -> Result<Vec<String>, String>,
) -> Result<String, String> {
    let _alone = KEEPING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match add(folder, body, film) {
        Err(error) if error == FULL => {}
        other => return other,
    }
    let mut used = used()?;
    let part = part(folder);
    let room = (|| {
        let file = patiently(|| member(folder, NAME))?;
        let records = Records::of(&file)?;
        used.extend(source(body));
        // Pasted a moment ago, its drawing may be on its way.
        used.extend(records.last_loose.clone());
        records.copy(
            &mut File::create_new(&part).map_err(text)?,
            used.iter().map(String::as_str),
        )?;
        drop(file);
        patiently(|| fs::rename(&part, folder.join(NAME)).map_err(text))
    })();
    if let Err(error) = room {
        eprintln!("drawings: {error}");
        let _ = fs::remove_file(part);
        return Err(FULL.into());
    }
    add(folder, body, film)
}

/// Whether `keep` would find room for `more` bytes. The pictures that were pasted for those `used` names are not counted.
pub(crate) fn fits(folder: &Path, more: u64, used: &[String]) -> Result<bool, String> {
    let (mut size, mut write) = (more + HEAD as u64, more);
    if occupied(&folder.join(NAME))? {
        let file = patiently(|| member(folder, NAME))?;
        let records = Records::of(&file)?;
        let used: HashSet<_> = used
            .iter()
            .chain(&records.last_loose)
            .filter_map(|name| records.found.get(name))
            .collect();
        size += used
            .iter()
            .map(|at| at.end - at.start + HEAD as u64)
            .sum::<u64>();
        // The file is written again beside itself.
        if records.end + more + HEAD as u64 > MAX_FILE || records.count >= MAX_RECORDS {
            write = size;
        }
    }
    Ok(size <= MAX_FILE && storage::check_space(folder, write).is_ok())
}

fn part(folder: &Path) -> std::path::PathBuf {
    folder
        .join(NAME)
        .with_extension(format!("{}.part", std::process::id()))
}

/// A drawing for the page that opens it again: the length of its record, the record, then the picture it was pasted
/// from.
pub(crate) fn read(folder: &Path, picture: &str) -> Result<Vec<u8>, String> {
    let file = patiently(|| member(folder, NAME))?;
    let records = Records::of(&file)?;
    let body = records.get(picture)?.ok_or("missing drawing")?;
    let image = match source(&body) {
        Some(image) => records.get(&image)?.ok_or("missing picture")?,
        None => Vec::new(),
    };
    Ok([&(body.len() as u32).to_le_bytes()[..], &body, &image].concat())
}

/// The picture behind the film.
pub(super) fn background(folder: &Path, name: &str) -> Result<image::RgbaImage, String> {
    let file = patiently(|| member(folder, NAME))?;
    let body = Records::of(&file)?.get(name)?.filter(|body| pasted(body));
    decode(&body.ok_or("missing background")?)
}

/// A drawing as a rendering needs it: its place in the film, its pixels, and what it does to the picture under it.
pub(crate) type Flat = ([u32; 4], image::RgbaImage, Option<Effect>);

/// Gives `show` the name of each of these drawings, one at a time, and what reads it. The file is only opened for one
/// that is read, and never held during a rendering: the page can add a drawing meanwhile.
pub(crate) fn each<'n>(
    folder: &Path,
    names: impl IntoIterator<Item = &'n str>,
    film: (u32, u32),
    mut show: impl FnMut(&'n str, &dyn Fn() -> Result<Flat, String>) -> Result<(), String>,
) -> Result<(), String> {
    let (file, records) = (OnceCell::new(), OnceCell::new());
    let index = || {
        if file.get().is_none() {
            let _ = file.set(patiently(|| member(folder, NAME))?);
        }
        if let (None, Some(file)) = (records.get(), file.get()) {
            let _ = records.set(Records::of(file)?);
        }
        records.get().ok_or_else(|| String::from("missing drawing"))
    };
    for picture in names {
        show(picture, &|| {
            let records = index()?;
            let body = records.get(picture)?.ok_or("missing drawing")?;
            let shape = shape(&body, film)?;
            let (_, png) = parts(&body).ok_or("truncated drawing")?;
            Ok((shape.at, decode(png)?, shape.effect))
        })?;
    }
    Ok(())
}

/// The highest number among the counters of `drawings`, 0 without any.
pub(crate) fn highest(folder: &Path, drawings: &[Drawing]) -> Result<u32, String> {
    if drawings.is_empty() {
        return Ok(0);
    }
    let file = patiently(|| member(folder, NAME))?;
    let records = Records::of(&file)?;
    let names: HashSet<_> = drawings.iter().map(|d| d.picture.as_str()).collect();
    let mut highest = 0;
    for name in names {
        let body = records.get(name)?.ok_or("missing drawing")?;
        let (shape, _) = parts(&body).ok_or("truncated drawing")?;
        let shape: Shape = serde_json::from_slice(shape).map_err(text)?;
        if shape.item.get("kind").is_some_and(|kind| kind == "count") {
            let value = shape.item.get("value").and_then(serde_json::Value::as_f64);
            highest = highest.max(value.unwrap_or(0.) as u32);
        }
    }
    Ok(highest)
}

/// Those of `drawings` on screen at `at` that change the picture under them, whole: the page draws the others itself.
pub(crate) fn acting(
    folder: &Path,
    drawings: &[Drawing],
    at: i64,
    film: (u32, u32),
) -> Result<Vec<Drawing>, String> {
    let mut acting: Vec<_> = drawings.iter().filter(|d| d.span.contains(&at)).collect();
    if acting.is_empty() {
        return Ok(Vec::new());
    }
    let file = patiently(|| member(folder, NAME))?;
    let records = Records::of(&file)?;
    let mut known = HashMap::new();
    for one in &acting {
        if !known.contains_key(&one.picture) {
            let body = records.get(&one.picture)?.ok_or("missing drawing")?;
            let acts = shape(&body, film)?.effect.is_some();
            known.insert(one.picture.clone(), acts);
        }
    }
    acting.retain(|d| known.get(&d.picture) == Some(&true));
    let whole = |d: &Drawing| Drawing {
        enter: 0,
        exit: 0,
        ..d.clone()
    };
    Ok(acting.into_iter().map(whole).collect())
}

/// At launch: what a stop left of a file being written again.
pub(super) fn tidy(folder: &Path) -> Result<(), String> {
    for item in fs::read_dir(folder).map_err(text)? {
        let name = item.map_err(text)?.file_name();
        let name = name.to_str().unwrap_or_default();
        if name.starts_with("drawings.") && recovery::unfinished(name) {
            recovery::remove_note(folder, name)?;
        }
    }
    Ok(())
}

/// What a saved folder keeps of its drawings: a drawing taken away must not follow it. The folder has only those left
/// before it is published, and its whole file comes back if it is not, so that a save that fails takes nothing from an
/// undo. The notes of the draft wait with that file.
pub(super) enum Trim {
    None,
    Remove,
    Replace,
}

impl Trim {
    pub fn prepare(folder: &Path, projects: &[&Project]) -> Result<Self, String> {
        if !occupied(&folder.join(NAME))? {
            return Ok(Self::None);
        }
        let mut names = projects
            .iter()
            .flat_map(|project| project.records())
            .peekable();
        if names.peek().is_none() {
            return Ok(Self::Remove);
        }
        let file = member(folder, NAME)?;
        let mut output = File::create_new(part(folder)).map_err(text)?;
        copy_to(&file, &mut output, names).inspect_err(|_| Self::Replace.cancel(folder))?;
        Ok(Self::Replace)
    }

    /// Just before the folder is published.
    pub fn apply(&self, folder: &Path) -> Result<(), String> {
        for name in recovery::NOTES {
            recovery::set_aside(folder, name)?;
        }
        if !matches!(self, Self::None) {
            recovery::set_aside(folder, NAME)?;
        }
        if matches!(self, Self::Replace) {
            patiently(|| fs::rename(part(folder), folder.join(NAME)).map_err(text))?;
        }
        Ok(())
    }

    /// The folder is not published after all.
    pub fn cancel(&self, folder: &Path) {
        if matches!(self, Self::Replace) {
            let _ = fs::remove_file(part(folder));
        }
        // If it cannot go back now, it does before the draft is opened again.
        if let Err(error) = recovery::restore(folder) {
            eprintln!("video draft: {error}");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::video_project::tests::{fixture, scratch};

    fn flat(size: (u32, u32), colour: [u8; 4]) -> Vec<u8> {
        let image = image::RgbaImage::from_pixel(size.0, size.1, image::Rgba(colour));
        crate::output::encode(&image, crate::output::Format::Png, 100).unwrap()
    }

    /// A plain rectangle of one colour, as the page sends it.
    pub(crate) fn sample(kind: &str, at: [u32; 4], colour: [u8; 4]) -> Vec<u8> {
        let mut shape = serde_json::json!({"at":at,"scale":1,"item":{"kind":kind}});
        if kind == "image" {
            shape["pasted"] = name(&Sha256::digest(flat((2, 1), colour))).into();
        }
        let shape = shape.to_string().into_bytes();
        let length = (shape.len() as u32).to_le_bytes();
        [&length[..], &shape, &flat((at[2], at[3]), colour)].concat()
    }

    /// One that changes the picture under it, with nothing to lay over it.
    pub(crate) fn act(folder: &Path, item: serde_json::Value) -> String {
        let shape = serde_json::json!({"at": [0, 0, 1, 1], "scale": 1, "item": item}).to_string();
        let length = (shape.len() as u32).to_le_bytes();
        let body = [&length[..], shape.as_bytes(), &flat((1, 1), [0; 4])].concat();
        add(folder, &body, (320, 180)).unwrap()
    }

    /// The same, in a draft: the picture it was pasted from goes first.
    pub(crate) fn lay(folder: &Path, kind: &str, at: [u32; 4], colour: [u8; 4]) -> String {
        let film = (320, 180);
        if kind == "image" {
            add(folder, &flat((2, 1), colour), film).unwrap();
        }
        add(folder, &sample(kind, at, colour), film).unwrap()
    }

    #[test]
    fn the_highest_number_counts_the_whole_film() {
        let dir = scratch("numbers");
        let count = |value: u32| Drawing {
            span: i64::from(value)..i64::from(value) + 1,
            picture: act(&dir, serde_json::json!({"kind": "count", "value": value})),
            ..Default::default()
        };
        let mut all = vec![count(3), count(12), count(7)];
        // Its value is a strength, not a number.
        all.push(Drawing {
            picture: act(
                &dir,
                serde_json::json!({"kind": "spot", "value": 90, "x1": 0, "y1": 0, "x2": 9, "y2": 9}),
            ),
            ..count(1)
        });
        assert_eq!(highest(&dir, &all), Ok(12));
        all.remove(1);
        assert_eq!(highest(&dir, &all), Ok(7));
        assert_eq!(highest(&dir, &[]), Ok(0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_drawing_is_checked_before_it_is_kept_and_when_it_is_read() {
        let dir = scratch("drawings");
        let mut project = fixture(&dir);
        let size = project.size;
        assert_eq!(size, (320, 180));
        let good = sample("rect", [10, 20, 30, 40], [255, 0, 0, 255]);
        for (why, bad) in [
            ("kind", sample("bubble", [10, 20, 30, 40], [0; 4])),
            ("effect", sample("zoom", [10, 20, 30, 40], [0; 4])),
            ("outside", sample("rect", [300, 20, 30, 40], [0; 4])),
            ("pasted from nothing", sample("image", [0, 0, 8, 8], [0; 4])),
            ("empty", good[..20].to_vec()),
            ("lengths", vec![255; 12]),
        ] {
            assert!(add(&dir, &bad, size).is_err(), "{why}");
        }
        let _ = fs::remove_file(dir.join(NAME));
        let first = add(&dir, &good, size).unwrap();
        // A stop in the middle of the next one hides neither the first nor what comes after.
        let mut file = File::options().append(true).open(dir.join(NAME)).unwrap();
        file.write_all(&[7; 50]).unwrap();
        drop(file);
        let last = lay(&dir, "image", [0, 0, 8, 8], [0, 0, 255, 255]);
        assert_eq!(add(&dir, &good, size).unwrap(), first);
        // Moved, a pasted picture is not kept again.
        let length = || fs::metadata(dir.join(NAME)).unwrap().len();
        let before = length();
        let moved = sample("image", [9, 9, 8, 8], [0, 0, 255, 255]);
        add(&dir, &moved, size).unwrap();
        assert_eq!(length() - before, (HEAD + moved.len()) as u64);
        let show = |picture: &str| Drawing {
            span: 0..10,
            picture: picture.into(),
            ..Default::default()
        };
        project.drawings = vec![show(&last), show(&first), show(&last)];
        project.timeline().unwrap();
        assert!(checked(&dir, &project).unwrap().is_some());
        let mut places = Vec::new();
        let names = project.drawings.iter().map(|d| d.picture.as_str());
        each(&dir, names, size, |_, open| {
            let (at, picture, _) = open()?;
            places.push((at, picture.dimensions()));
            Ok(())
        })
        .unwrap();
        let [image, rect] = [([0, 0, 8, 8], (8, 8)), ([10, 20, 30, 40], (30, 40))];
        assert_eq!(places, [image, rect, image]);

        // One taken away leaves the folder, and the others stay readable.
        project.drawings.remove(1);
        let trim = Trim::prepare(&dir, &[&project]).unwrap();
        assert!(read(&dir, &first).is_ok(), "nothing yet");
        trim.apply(&dir).unwrap();
        fs::remove_file(recovery::aside(&dir, NAME)).unwrap();
        assert!(checked(&dir, &project).unwrap().is_some());
        assert_eq!(read(&dir, &first).unwrap_err(), "missing drawing");
        let whole = fs::read(dir.join(NAME)).unwrap();
        // Damaged, cut short, or without the picture it was pasted from, a drawing is lost, and the film is not.
        let image = whole.len() - HEAD - sample("image", [0, 0, 8, 8], [0, 0, 255, 255]).len();
        for (why, bytes) in [
            ("damaged", [&whole[..whole.len() - 1], b"x"].concat()),
            ("cut", whole[..whole.len() - 1].to_vec()),
            ("no picture", whole[image..].to_vec()),
            ("nothing", Vec::new()),
        ] {
            fs::write(dir.join(NAME), bytes).unwrap();
            assert_eq!(checked(&dir, &project).unwrap_err(), "missing drawing");
            let mut film = project.clone();
            assert!(salvage(&dir, &mut film, false).unwrap(), "{why}");
            assert!(film.drawings.is_empty() && film.timeline().is_ok());
        }
        // Pasted again, a picture that was damaged is whole again.
        let image = flat((2, 1), [0, 0, 255, 255]);
        let mut bytes = whole.clone();
        bytes[HEAD + image.len() - 1] ^= 1;
        fs::write(dir.join(NAME), bytes).unwrap();
        assert!(checked(&dir, &project).is_err());
        add(&dir, &image, size).unwrap();
        assert!(checked(&dir, &project).is_ok(), "pasted again");
        fs::write(dir.join(NAME), &whole).unwrap();
        assert!(!salvage(&dir, &mut project.clone(), true).unwrap());
        project.drawings.clear();
        let trim = Trim::prepare(&dir, &[&project]).unwrap();
        trim.apply(&dir).unwrap();
        fs::remove_file(recovery::aside(&dir, NAME)).unwrap();
        assert!(!dir.join(NAME).exists());
        for bad in ["", "../project.json", &"A".repeat(64)] {
            project.drawings = vec![show(bad)];
            assert!(project.timeline().is_err(), "{bad}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_background_that_is_lost_leaves_the_film_and_its_format() {
        let dir = scratch("background");
        let mut project = fixture(&dir);
        let body = flat((40, 30), [0, 0, 255, 255]);
        let picture = add(&dir, &body, project.size).unwrap();
        project.backdrop = Some(backdrop::Backdrop {
            format: backdrop::Format::Tall,
            cover: true,
            opacity: 100,
            blur: 5,
            picture: Some(picture.clone()),
            ..Default::default()
        });
        assert!(checked(&dir, &project).unwrap().is_some());
        // Saved, and tidied, the project keeps it.
        let saved = dir.join("saved");
        fs::create_dir(&saved).unwrap();
        copy(&dir, &saved, project.records()).unwrap();
        assert_eq!(read(&saved, &picture).unwrap()[4..], body);
        lay(&dir, "rect", [0, 0, 8, 8], [255, 0, 0, 255]);
        Trim::prepare(&dir, &[&project])
            .unwrap()
            .apply(&dir)
            .unwrap();
        let whole = fs::read(dir.join(NAME)).unwrap();
        assert_eq!(whole.len(), HEAD + body.len());
        assert!(!salvage(&dir, &mut project.clone(), false).unwrap());
        for bytes in [[&whole[..whole.len() - 1], b"x"].concat(), Vec::new()] {
            fs::write(dir.join(NAME), bytes).unwrap();
            assert_eq!(checked(&dir, &project).unwrap_err(), "missing background");
            let mut film = project.clone();
            assert!(salvage(&dir, &mut film, false).unwrap());
            assert!(film.timeline().is_ok());
            let mut left = project.backdrop.clone().unwrap();
            left.picture = None;
            assert_eq!(film.backdrop, Some(left));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn two_drawings_made_at_once_are_both_kept() {
        let dir = scratch("at-once");
        let film = (320, 180);
        // The file is full: each one makes room first.
        let mut head = [1; HEAD];
        let rest = (MAX_FILE - HEAD as u64) as u32;
        head[32..].copy_from_slice(&rest.to_le_bytes());
        for _ in 0..5 {
            let mut file = File::create(dir.join(NAME)).unwrap();
            file.write_all(&head).unwrap();
            file.set_len(MAX_FILE).unwrap();
            drop(file);
            let start = std::sync::Barrier::new(4);
            let one = |n| {
                let record = sample("rect", [n, 0, 8, 8], [0, 0, 255, 255]);
                start.wait();
                keep(&dir, &record, film, || Ok(vec![]))
            };
            let one = &one;
            let made: Vec<_> = std::thread::scope(|scope| {
                let all: Vec<_> = (0..4).map(|n| scope.spawn(move || one(n))).collect();
                all.into_iter().map(|one| one.join().unwrap()).collect()
            });
            for one in made {
                assert!(read(&dir, &one.unwrap()).is_ok());
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_file_makes_room_and_says_when_it_cannot() {
        let dir = scratch("full");
        let film = (320, 180);
        let colour = [0, 0, 255, 255];
        let used = lay(&dir, "image", [0, 0, 8, 8], colour);
        lay(&dir, "rect", [1, 1, 8, 8], colour);
        // One large record nothing needs, up to the end of what the file may hold.
        let mut file = File::options().write(true).open(dir.join(NAME)).unwrap();
        let start = file.seek(SeekFrom::End(0)).unwrap();
        let rest = (MAX_FILE - start - HEAD as u64) as u32;
        file.write_all(&[&[1; 32][..], &rest.to_le_bytes()].concat())
            .unwrap();
        file.set_len(MAX_FILE).unwrap();
        drop(file);
        let next = sample("rect", [2, 2, 8, 8], colour);
        assert_eq!(add(&dir, &next, film).unwrap_err(), FULL);
        let everything = || Ok(vec![used.clone(), "01".repeat(32)]);
        assert!(!fits(&dir, 4096, &everything().unwrap()).unwrap());
        assert!(fits(&dir, 4096, std::slice::from_ref(&used)).unwrap());
        assert!(!fits(&dir, MAX_FILE, &[]).unwrap());
        // The picture that was pasted last stays as well, its drawing may be on its way.
        assert!(!fits(&dir, MAX_FILE - HEAD as u64, &[]).unwrap());
        assert_eq!(
            Records::of(&File::open(dir.join(NAME)).unwrap())
                .unwrap()
                .found
                .len(),
            4
        );
        let next = keep(&dir, &next, film, everything).unwrap();
        assert!(fs::metadata(dir.join(NAME)).unwrap().len() < start + 1000);
        // The drawing in use came through with the picture it was pasted from.
        assert!(read(&dir, &used).is_ok() && read(&dir, &next).is_ok());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
