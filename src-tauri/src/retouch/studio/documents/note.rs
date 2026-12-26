//! A note the user gives by hand to an agent, or to anyone: their words, a few pictures of the film and a short passage.
//! Its files are made once, in memory. The page shows these very bytes and the export writes them, so nothing leaves that
//! was not seen, and any edit of the film drops them. No command of an agent reads them.
use super::*;
use crate::output::{encode, Format};
use std::ops::Range;

const MAX: usize = 6;
/// The longest words, in characters.
const WORDS: usize = 2000;
const LONGEST: i64 = 30 * SECOND;
/// The longest side of a picture.
const SIDE: f64 = 1920.;
const QUALITY: u8 = 90;
/// Left out at both ends of a passage. A file can date its pictures a little early: the one that follows would show for an
/// instant, and stay on the screen of a player at the end.
const EDGE: i64 = SECOND / 500;
/// Of the passage, in bytes. It never takes a quarter of that at the size and the rate it has.
const HEAVIEST: usize = 64 << 20;

/// What the user chose, on the clock and in the pixels of the film they see.
#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Note {
    words: String,
    pictures: Vec<Picture>,
    clip: Option<Clip>,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Picture {
    at: i64,
    /// Its left, top, right and bottom, for a part of the picture alone.
    area: Option<[u32; 4]>,
}

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Clip {
    span: Range<i64>,
    sound: bool,
}

struct Paper {
    name: String,
    mime: &'static str,
    bytes: Vec<u8>,
}

/// The files of a note, the words first, as they would leave.
pub(super) struct Packed {
    token: String,
    papers: Vec<Paper>,
}

/// What the page shows of them. It reads the others one by one.
#[derive(Serialize, Clone)]
pub(super) struct Packing {
    token: String,
    words: String,
    /// The name and the weight of each one.
    files: Vec<(String, usize)>,
}

impl Note {
    fn valid(&self, (w, h): (u32, u32), duration: i64) -> bool {
        let inside = |[l, t, r, b]: [u32; 4]| l < r && r <= w && t < b && b <= h;
        let clip = |Clip { span, .. }: &Clip| {
            !span.is_empty()
                && span.start >= 0
                && span.end <= duration
                && span.end - span.start <= LONGEST
        };
        self.words.chars().count() <= WORDS
            && self.pictures.len() <= MAX
            && !(self.pictures.is_empty() && self.clip.is_none())
            && self.clip.as_ref().is_none_or(clip)
            && self.pictures.iter().all(|picture| {
                (0..duration).contains(&picture.at) && picture.area.is_none_or(inside)
            })
    }

    /// Says what is the user's, and what each file is. Neither the project, a folder nor a window has its name in it.
    /// `heard`: the passage has a sound track.
    fn write(&self, (w, h): (u32, u32), heard: bool, french: bool) -> String {
        let say = |key: &str, values: &[(&str, String)]| {
            let key = format!("note.{key}");
            let text = crate::marks::interface(&key, french).unwrap_or(key);
            values.iter().fold(text, |text, (name, value)| {
                text.replace(&format!("{{{name}}}"), value)
            })
        };
        let mut out = format!("# {}\n\n", say("heading", &[]));
        let typed = self
            .words
            .replace(|c: char| c.is_control() && c != '\n' && c != '\t', "");
        if !typed.trim().is_empty() {
            out += &format!("{}\n\n", typed.trim());
        }
        out += &format!("## {}\n\n", say("files", &[]));
        for (index, Picture { at, area }) in self.pictures.iter().enumerate() {
            let at = ("at", clock(*at));
            let told = match area {
                None => say("picture", &[at]),
                Some([l, t, r, b]) => {
                    let sizes = [
                        ("x", l),
                        ("y", t),
                        ("width", &(r - l)),
                        ("height", &(b - t)),
                    ];
                    let mut values = vec![at, ("w", w.to_string()), ("h", h.to_string())];
                    values.extend(sizes.map(|(name, n)| (name, n.to_string())));
                    say("area", &values)
                }
            };
            out += &format!("- `{}`: {told}\n", guide::file(index));
        }
        if let Some(Clip { span, .. }) = &self.clip {
            let values = [("from", clock(span.start)), ("to", clock(span.end))];
            let told = say(if heard { "clipSound" } else { "clip" }, &values);
            out += &format!("- `{CLIP}`: {told}\n");
        }
        out
    }
}

const CLIP: &str = "clip.mp4";

fn clock(ticks: i64) -> String {
    let thousandths = ticks * 1000 / SECOND;
    let (seconds, rest) = (thousandths / 1000, thousandths % 1000);
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    format!("{hours:02}:{minutes:02}:{:02}.{rest:03}", seconds % 60)
}

/// Makes the files of a note from the film shown under `preview`, protected like its exports. An edit or `CancelSearch`
/// ends it.
pub(super) fn pack(
    label: &str,
    preview: &str,
    note: &Note,
    french: bool,
) -> Result<Packing, String> {
    let session = with_session(label, |s| {
        s.note = None;
        s.clone()
    })?;
    let papers = search(label, preview, |source, project, stale| {
        let (film, timeline) = (project.film(), project.timeline()?);
        if !note.valid(film, timeline.duration()) {
            return Err("invalid note".into());
        }
        let clip = note.clip.as_ref().map(|clip| clip.settings(project));
        let heard = clip.as_ref().is_some_and(|(o, levels)| o.voiced(levels));
        let words = note.write(film, heard, french);
        let mut papers = vec![Paper {
            name: "note.md".into(),
            mime: "text/plain",
            bytes: words.into_bytes(),
        }];
        for (index, Picture { at, area }) in note.pictures.iter().enumerate() {
            let options = project.render_settings(None).0;
            // Like the other stills: one full-size decode at a time.
            let guard = session.playback.encoding.lock().map_err(text)?;
            let (mut image, _) = media::project_still(source, &timeline, options, *at, stale)?;
            drop(guard);
            if image.dimensions() != film {
                return Err("another size".into());
            }
            if let Some([l, t, r, b]) = *area {
                image = image::imageops::crop_imm(&image, l, t, r - l, b - t).to_image();
            }
            let longest = f64::from(image.width().max(image.height()));
            let image = thumbs::scaled(&image, (SIDE / longest).min(1.));
            papers.push(Paper {
                name: guide::file(index),
                mime: "image/jpeg",
                bytes: encode(&image, Format::Jpeg, QUALITY)?,
            });
        }
        if let Some((options, levels)) = clip {
            papers.push(Paper {
                name: CLIP.into(),
                mime: "video/mp4",
                bytes: media::preview_bytes(
                    source, &timeline, &levels, 0, &options, HEAVIEST, stale,
                )?,
            });
        }
        Ok(papers)
    })?;
    let packed = Packed {
        token: token()?,
        papers,
    };
    let packing = Packing {
        token: packed.token.clone(),
        words: String::from_utf8_lossy(&packed.papers[0].bytes).into_owned(),
        files: (packed.papers.iter())
            .map(|paper| (paper.name.clone(), paper.bytes.len()))
            .collect(),
    };
    with_session(label, |s| {
        // An edit may just have come.
        let same = s.view.preview.as_deref() == Some(preview);
        s.note = same.then(|| Arc::new(packed));
        same.then_some(packing).ok_or("cancelled".into())
    })?
}

impl Clip {
    /// Only its passage, at a size and a rate made to be attached. Without the sound, it has no track for it.
    fn settings(&self, project: &Project) -> (media::ProjectTrial, Vec<media::TrackLevel>) {
        let (mut options, mut levels) = project.render_settings(None);
        let edge = EDGE.min((self.span.end - self.span.start) / 4);
        options.portion = Some(self.span.start + edge..self.span.end - edge);
        options.movie = Movie {
            size: Size::Lines(1080),
            rate: Rate::Quality(Quality::Medium),
            fps: Some(30),
        };
        if !self.sound {
            levels.clear();
            options.sounds.clear();
            if let Some((pointer, _)) = &mut options.pointer {
                pointer.look.click = false;
            }
        }
        (options, levels)
    }
}

/// One of the files the page shows, by its place.
pub(super) fn paper(
    label: &str,
    token: &str,
    index: usize,
) -> Result<(Vec<u8>, &'static str), String> {
    let note = with_session(label, |s| s.note.clone())?;
    let note = note.filter(|note| note.token == token);
    let paper = note.as_ref().and_then(|note| note.papers.get(index));
    let paper = paper.ok_or("expired note")?;
    Ok((paper.bytes.clone(), paper.mime))
}

/// Writes the files the user has just seen in a new folder, and no others.
pub(super) fn hand(
    film: &Frozen,
    token: &str,
    storage: &Storage<'_>,
    parent: &Path,
) -> Result<(), String> {
    let session = &film.session;
    let note = session.note.as_ref().filter(|note| note.token == token);
    let papers = &note.ok_or("note changed")?.papers;
    let made = storage.export(
        parent,
        // The name of the project would leave with the folder.
        "note",
        "",
        papers.iter().map(|paper| paper.bytes.len() as u64).sum(),
        |path| {
            fs::create_dir(path).map_err(text)?;
            let put = |paper: &Paper| put(&path.join(&paper.name), &paper.bytes);
            papers.iter().try_for_each(put).map_err(text)
        },
        || film.landed(),
    )?;
    with_session(&session.label, |s| {
        s.view.exported = Some(parent.join(made))
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::owner;
    use super::*;
    use crate::video_project::tests::scratch;
    use crate::video_project::{Slot, SOURCE};

    const LABEL: &str = "noted";
    const HALF: i64 = SECOND / 2;

    /// Two seconds with a sound. The left is dark from 0.5 s to 1.5 s and nearly white before and after, the right is red.
    fn film(source: &Path) {
        let size = (320, 180);
        let mut writer =
            media::Writer::create(source, size, size, 30, &[1, 1], media::SCREEN_BPP).unwrap();
        for n in 0..60 {
            let left = if (15..45).contains(&n) { 60 } else { 230 };
            let row = (0..320).flat_map(|x| {
                if x < 160 {
                    [left, left, left, 255]
                } else {
                    [0, 0, 230, 255]
                }
            });
            let row: Vec<u8> = row.collect();
            writer.video(&row.repeat(180), n * SECOND / 30).unwrap();
            for track in 0..2 {
                let tone = [3000, -3000].repeat(800);
                writer.audio(track, &tone, n * SECOND / 30).unwrap();
            }
        }
        writer.finish().unwrap();
    }

    fn passage(span: Range<i64>, sound: bool) -> Option<Clip> {
        Some(Clip { span, sound })
    }

    #[test]
    fn only_what_was_chosen_and_shown_leaves_and_an_edit_takes_it_back() {
        let root = scratch("note");
        let (data, temp, folder) = (root.join("data"), root.join("temp"), root.join("exports"));
        for dir in [&data, &temp, &folder] {
            fs::create_dir(dir).unwrap();
        }
        let store = Storage {
            data: &data,
            temp: &temp,
        };
        let (id, draft) = store.begin(0).unwrap();
        let mut session = owner(&draft, LABEL, id);
        let source = draft.join(SOURCE);
        film(&source);
        let own = Arc::make_mut(&mut session.project);
        own.sha256 = crate::video_project::digest(&fs::File::open(&source).unwrap()).unwrap();
        session.view.name = "client.mp4".into();
        let project = session.project.clone();
        Slot::Recovery.save(&draft, &project).unwrap();
        *session.source.write().unwrap() =
            Some(WorkingCopy::resume(&draft, (*project).clone()).unwrap());
        WINDOWS.lock().unwrap().push(session);
        let grant = || with_session(LABEL, |s| s.view.preview.clone().unwrap()).unwrap();
        let mask = |to: i64| {
            let change = Change::Mask {
                index: None,
                span: 0..to,
                rect: [0., 0., 160., 180.],
            };
            revise(LABEL, &store, &grant(), change, || Ok(()), |_| Ok(())).unwrap()
        };
        let note = |sound| Note {
            words: "Why *here*?\n# 1\u{7}".into(),
            pictures: [None, Some([0, 20, 150, 170])]
                .map(|area| Picture { at: SECOND, area })
                .into(),
            clip: passage(HALF..3 * HALF, sound),
        };
        let export = |token: &str, change: &dyn Fn()| {
            freeze(LABEL, Making::Note, |film| {
                change();
                hand(film, token, &store, &folder)
            })
        };
        let bytes = |token: &str| -> Vec<_> {
            let one = |index| paper(LABEL, token, index).unwrap().0;
            (0..4).map(one).collect()
        };
        let clip = root.join("clip.mp4");
        // The level of the left of each picture, and the sound tracks.
        let played = |bytes: &[u8]| {
            fs::write(&clip, bytes).unwrap();
            let mut frames = media::Frames::decode(&clip, None, true).unwrap();
            let mut levels = Vec::new();
            while let Some((_, pixels)) = frames.next_bgra(i64::MIN).unwrap() {
                levels.push(pixels[(90 * 320 + 20) * 4]);
            }
            (levels, media::project_streams(&clip).unwrap().len())
        };

        let part = |token: &str, range: &str| {
            let address = format!("/project-{}/note/1/3/4/{token}", grant());
            let request = tauri::http::Request::get(address).header("Range", range);
            crate::library::project_preview(LABEL, &request.body(Vec::new()).unwrap())
        };

        let first = pack(LABEL, "initial", &note(false), false).unwrap();
        let shown = bytes(&first.token);
        let parts = ["bytes=8-19", "bytes=9999999-"].map(|range| part(&first.token, range));
        let sized = Change::Movie(Movie {
            size: Size::Lines(720),
            rate: Rate::Quality(Quality::Low),
            fps: None,
        });
        revise(LABEL, &store, &grant(), sized, || Ok(()), |_| Ok(())).unwrap();
        let older = paper(LABEL, "another", 1).is_err();
        let made = export(&first.token, &|| ());
        let heard = pack(LABEL, "initial", &note(true), false).unwrap();
        let replaced = export(&first.token, &|| ());
        let heard = played(&bytes(&heard.token)[3]);
        mask(SECOND / 10);
        let gone = paper(LABEL, &first.token, 1).is_err();
        let old_grant = pack(LABEL, "initial", &note(false), false).map(drop);
        let second = pack(LABEL, &grant(), &note(false), false).unwrap();
        let outrun = export(&second.token, &|| mask(2 * SECOND));
        let after = export(&second.token, &|| ());
        let hidden = pack(LABEL, &grant(), &note(false), false).unwrap();
        let hidden = bytes(&hidden.token);
        with_session(LABEL, |s| s.view.read_only = true).unwrap();
        let locked = pack(LABEL, &grant(), &note(false), false).map(drop);
        WINDOWS.lock().unwrap().retain(|s| s.label != LABEL);

        assert_eq!(
            first.words,
            "# Note from the user\n\nWhy *here*?\n# 1\n\n## Attached files\n\n\
             - `1.jpg`: Picture of the film at 00:00:01.000.\n\
             - `2.jpg`: Picture of the film at 00:00:01.000, only the area at (0, 20), 150 × 150 px, of a 320 × 180 px picture.\n\
             - `clip.mp4`: Passage of the film, from 00:00:00.500 to 00:00:01.500, without its sound.\n"
        );
        assert_eq!(shown[0], first.words.as_bytes());
        let picture = |bytes: &[u8]| image::load_from_memory(bytes).unwrap().into_rgb8();
        let red = |image: &image::RgbImage| image.pixels().any(|p| p[0] > p[1].saturating_add(90));
        let (whole, area) = (picture(&shown[1]), picture(&shown[2]));
        assert_eq!(
            [whole.dimensions(), area.dimensions()],
            [(320, 180), (150, 150)]
        );
        assert_eq!([red(&whole), red(&area)], [true, false]);
        // Neither the picture just before the passage nor the one just after, which are nearly white.
        let (levels, tracks) = played(&shown[3]);
        assert!(levels.len().abs_diff(30) < 2, "{}", levels.len());
        assert!(levels.iter().all(|level| *level < 110), "{levels:?}");
        assert_eq!([tracks, heard.1], [0, 1]);
        // In fragments, a player only learns how long it lasts once it has read it all.
        assert!(!shown[3].windows(4).any(|name| name == b"moof"));

        assert!(older && gone && old_grant.is_err() && locked.is_err());
        assert_eq!(made, Ok(false));
        assert_eq!(
            [replaced, outrun, after],
            [const { Err::<bool, _>("note changed") }; 3].map(|e| e.map_err(String::from))
        );
        // The page can move in the passage it shows.
        assert_eq!(parts[0].status(), 206);
        assert_eq!(parts[0].body()[..], shown[3][8..20]);
        assert_eq!(
            (parts[1].status().as_u16(), parts[1].body()),
            (200, &shown[3])
        );
        // One folder, the very files that were shown, and nothing that names the project.
        let written = fs::read_dir(&folder).unwrap().map(|e| e.unwrap().path());
        assert_eq!(written.collect::<Vec<_>>(), [folder.join("note")]);
        let names = ["note.md", "1.jpg", "2.jpg", "clip.mp4"];
        let read = |name: &str| fs::read(folder.join("note").join(name)).unwrap();
        assert!(names.map(read).to_vec() == shown);
        assert!(first.files.iter().map(|(name, _)| name).eq(names.iter()));
        let files = fs::read_dir(folder.join("note")).unwrap();
        assert_eq!(files.count(), names.len());

        assert!(picture(&hidden[1]).get_pixel(20, 90)[0] < 20);
        assert!(played(&hidden[3]).0.iter().all(|level| *level < 30));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_note_out_of_the_film_is_refused() {
        let made = |area, clip, pictures: usize, words: usize| Note {
            words: "é".repeat(words),
            pictures: (0..pictures)
                .map(|at| Picture {
                    at: at as i64,
                    area,
                })
                .collect(),
            clip,
        };
        let film = |note: Note| note.valid((320, 180), 60 * SECOND);
        for good in [
            made(None, None, MAX, WORDS),
            made(Some([0, 0, 320, 180]), None, 1, 0),
            made(None, passage(30 * SECOND..60 * SECOND, true), 0, 0),
            made(None, passage(0..1, false), 0, 0),
        ] {
            assert!(film(good));
        }
        for bad in [
            made(None, None, 0, 9),
            made(None, None, MAX + 1, 0),
            made(None, None, 1, WORDS + 1),
            made(Some([0, 0, 321, 180]), None, 1, 0),
            made(Some([9, 0, 9, 180]), None, 1, 0),
            made(Some([0, 90, 9, 80]), None, 1, 0),
            made(None, passage(0..LONGEST + 1, false), 0, 0),
            made(None, passage(5..5, false), 0, 0),
            made(None, passage(-1..5, false), 0, 0),
            made(None, passage(59 * SECOND..60 * SECOND + 1, false), 0, 0),
        ] {
            assert!(!film(bad));
        }
        let late = Note {
            words: String::new(),
            pictures: vec![Picture {
                at: 60 * SECOND,
                area: None,
            }],
            clip: None,
        };
        assert!(!film(late));
    }
}
