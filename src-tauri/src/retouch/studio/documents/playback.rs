use super::*;
use std::ops::Range;

use crate::retouch::studio::Portions;

/// What is listened to, for a while: the film stays the same.
#[derive(Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    /// One track alone.
    pub solo: Option<u32>,
    /// The voices as they were recorded.
    #[serde(default)]
    pub raw: bool,
}

#[derive(Clone, PartialEq)]
struct Key {
    range: Range<i64>,
    listen: Listen,
}

#[derive(Default)]
pub(super) struct Playback {
    pub(super) encoding: Mutex<()>,
    video: Mutex<Portions<Key>>,
    wave: Mutex<()>,
    pub(super) seek: AtomicU64,
    scroll: AtomicU64,
    aim: AtomicU64,
}

impl Playback {
    pub(super) fn cached(&self, range: Range<i64>, listen: Listen) -> Result<Arc<Vec<u8>>, String> {
        self.video
            .lock()
            .map_err(text)?
            .cached(&Key { range, listen })
            .ok_or_else(|| "missing portion".into())
    }

    fn render(
        source: &Path,
        project: &Project,
        key: &Key,
        limit: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let raw = key.listen.raw.then(|| project.raw());
        let (options, levels) = raw
            .as_ref()
            .unwrap_or(project)
            .render_settings(key.listen.solo);
        let options = media::ProjectTrial {
            preview: true,
            prime_audio: true,
            preview_width: Some(project.preview_size().0),
            portion: Some(key.range.clone()),
            ..options
        };
        media::preview_bytes(
            source,
            &project.timeline()?,
            &levels,
            0,
            &options,
            limit,
            cancelled,
        )
    }
}

pub(super) fn session(label: &str, grant: Option<&str>, id: u64) -> Result<Session, String> {
    with_session(label, |s| {
        if s.screen.blocked.load(Ordering::SeqCst) {
            return Err("suspended preview".into());
        }
        if !(1..(1 << 53)).contains(&id)
            || s.view.read_only
            || grant.is_some_and(|grant| s.view.preview.as_deref() != Some(grant))
        {
            return Err("invalid preview".into());
        }
        Ok(s.clone())
    })?
}

// The shape of a drawing this revision shows, to change it.
fn drawing(label: &str, picture: &str) -> Result<Vec<u8>, String> {
    let session = with_session(label, |s| s.clone())?;
    if !session
        .project
        .drawings
        .iter()
        .any(|d| d.picture == picture)
    {
        return Err("unknown drawing".into());
    }
    let locked = session.source.read().map_err(text)?;
    let copy = locked.as_ref().ok_or("missing source")?;
    drawings::read(copy.source.parent().ok_or("missing project")?, picture)
}

// The highest number this revision shows anywhere, for the next one to follow it.
fn highest(label: &str) -> Result<Vec<u8>, String> {
    let session = with_session(label, |s| s.clone())?;
    let locked = session.source.read().map_err(text)?;
    let copy = locked.as_ref().ok_or("missing source")?;
    let folder = copy.source.parent().ok_or("missing project")?;
    drawings::highest(folder, &session.project.drawings).map(|n| n.to_string().into_bytes())
}

// The grant belongs to one window and one revision. A newer seek cancels
// rendering without waiting for the encoder.
pub fn portion(label: &str, address: &str) -> Result<(Vec<u8>, &'static str), String> {
    let parts: Vec<_> = address.splitn(7, '/').collect();
    let [grant, kind, id, start, end, track] = parts.as_slice() else {
        return Err("invalid request".into());
    };
    let (wave, still) = match *kind {
        "wave" => (true, false),
        "play" => (false, false),
        // One protected picture: whole, without its zoom, to aim at, with only the drawings that change it, to draw on, or as
        // in the film while the ruler moves. "part": without its zoom either, but cropped, to aim one at. "step": the
        // very picture of a step of the guide, by its number instead of a time.
        "still" | "part" | "bare" | "frame" | "step" => (false, true),
        "drawing" => {
            session(label, Some(grant), id.parse().map_err(text)?)?;
            return drawing(label, track).map(|bytes| (bytes, "application/octet-stream"));
        }
        "note" => {
            session(label, Some(grant), id.parse().map_err(text)?)?;
            return note::paper(label, track, start.parse().map_err(text)?);
        }
        "number" => {
            session(label, Some(grant), id.parse().map_err(text)?)?;
            return highest(label).map(|bytes| (bytes, "text/plain"));
        }
        _ => return Err("unknown request".into()),
    };
    let id = id.parse::<u64>().map_err(text)?;
    let range = start.parse::<i64>().map_err(text)?..end.parse::<i64>().map_err(text)?;
    let (track, raw) = match track.strip_suffix("-raw") {
        Some(track) => (track, true),
        None => (*track, false),
    };
    let solo = (wave || track != "mix")
        .then(|| track.parse::<u32>().map_err(text))
        .transpose()?;
    let session = session(label, Some(grant), id)?;
    if range.is_empty()
        || range.start < 0
        || range.end > session.project.timeline()?.duration()
        || range.end - range.start > SECOND * if wave { 30 } else { 2 }
        || (still && (range.end - range.start != 1 || solo.is_some()))
        || solo.is_some_and(|stream| !session.project.audio.iter().any(|t| t.stream == stream))
    {
        return Err("invalid preview".into());
    }
    let playback = &session.playback;
    let counter = if wave {
        &playback.scroll
    } else if still {
        &playback.aim
    } else {
        &playback.seek
    };
    if counter.fetch_max(id, Ordering::SeqCst) > id {
        return Err("expired seek".into());
    }
    let stale = || {
        counter.load(Ordering::SeqCst) != id
            || !with_session(label, |s| {
                Arc::ptr_eq(&s.playback, playback) && s.view.preview.as_deref() == Some(*grant)
            })
            .unwrap_or(false)
    };
    let locked = session.source.read().map_err(text)?;
    let copy = locked.as_ref().ok_or("missing source")?;
    let bytes = if still {
        // Shared with the player: two full-size decodes at once can pass 1 GiB.
        let _guard = playback.encoding.lock().map_err(text)?;
        if stale() {
            return Err("expired seek".into());
        }
        if *kind == "step" {
            let mut steps = session.project.guide.iter().flat_map(|guide| &guide.steps);
            let step = steps.nth(range.start as usize).ok_or("invalid preview")?;
            let moments = session.editor.moments();
            let bytes = guide::picture(&copy.source, &session.project, moments, step, stale)?;
            if stale() {
                return Err("expired seek".into());
            }
            return Ok((bytes, "image/jpeg"));
        }
        let aim = *kind != "frame";
        let mut options = session.project.render_settings(None).0;
        if aim {
            options.zooms.clear();
            // As recorded: what is aimed at is in source pixels.
            options.backdrop = None;
            let [x, y, w, h] = session.project.kept().map(|n| n as u32);
            let crop = (*kind == "part").then_some([x, y, x + w, y + h]);
            options.reframe = Reframe {
                crop,
                ..Default::default()
            };
        }
        if *kind == "bare" {
            // The page draws the others itself, over what these do to the picture.
            let project = &session.project;
            let at = project.timeline()?.source_at(range.start);
            let folder = copy.source.parent().ok_or("missing project")?;
            let at = at.ok_or("invalid preview")?;
            options.drawings = drawings::acting(folder, &project.drawings, at, project.size)?;
        }
        let side = if aim { 1920. } else { 960. };
        picture(copy, &session.project, options, range.start, side, stale)?.0
    } else if wave {
        let _guard = playback.wave.lock().map_err(text)?;
        if stale() {
            return Err("expired seek".into());
        }
        let stream = solo.ok_or("missing track")?;
        let (options, levels) = session.project.render_settings(Some(stream));
        options.peaks(
            &copy.source,
            &session.project.timeline()?,
            &levels,
            range,
            stale,
        )?
    } else {
        // Only one writer reserves space. The decoder can still read a
        // completed portion while the next one is being encoded.
        let _writer = playback.encoding.lock().map_err(text)?;
        if stale() {
            return Err("expired seek".into());
        }
        let key = Key {
            range,
            listen: Listen { solo, raw },
        };
        let mut files = playback.video.lock().map_err(text)?;
        let bytes = if let Some(bytes) = files.cached(&key) {
            bytes
        } else {
            let limit = files.reserve();
            drop(files);
            let bytes = Playback::render(&copy.source, &session.project, &key, limit, stale)?;
            let mut files = playback.video.lock().map_err(text)?;
            files.insert(key, bytes, stale)?
        };
        bytes.to_vec()
    };
    if stale() {
        return Err("expired seek".into());
    }
    let mime = if wave {
        "application/octet-stream"
    } else if still {
        "image/png"
    } else {
        "video/mp4"
    };
    Ok((bytes, mime))
}
