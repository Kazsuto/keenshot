//! A step by step guide made from a film: a moment, its words and its picture. The project keeps no place of a click,
//! only the moments and the frames the user drew. A picture comes from the renderer of the exports, so what they hide
//! stays hidden: a click a mask covers, or out of the film, never tells where it was, not even by what is around it.
use super::suggestions::{Kind, Moment};
use super::*;

pub(super) const MAX: usize = 200;
/// The longest words of a step, and the longest title, in characters.
const LONGEST: usize = 1000;
const TITLE: usize = 200;

/// The least a frame made around a click shows, in source pixels.
const AROUND: [u32; 2] = [1280, 720];
/// The longest side of a picture.
const SIDE: f64 = 1920.;
const QUALITY: u8 = 90;

/// The ring around a click, for a picture as wide as `AROUND`.
const RADIUS: f64 = 30.;
const LINE: f64 = 5.;
const COLOR: [u8; 3] = [230, 60, 40];

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Guide {
    pub title: String,
    /// One for each moment, in order.
    #[serde(deserialize_with = "bounded::<_, _, MAX>")]
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Step {
    /// On the clock of the source: a cut takes it out of the guide, and brings it back.
    pub at: i64,
    pub text: String,
    /// The left, top, right and bottom of its picture, in source pixels. Left out, it is around the click.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<[u32; 4]>,
}

impl Guide {
    pub(super) fn valid(&self, size: (u32, u32), duration: i64) -> bool {
        let framed = |frame: &Option<[u32; 4]>| {
            let whole = reframe::Reframe {
                crop: *frame,
                ..Default::default()
            };
            whole.valid(size)
        };
        self.title.chars().count() <= TITLE
            && self.steps.len() <= MAX
            && self.steps.windows(2).all(|pair| pair[0].at < pair[1].at)
            && self.steps.iter().all(|step| {
                (0..duration).contains(&step.at)
                    && step.text.chars().count() <= LONGEST
                    && framed(&step.frame)
            })
    }
}

/// Something the user did in the film, that can be a step.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Click {
    at: i64,
    /// When the film shows it.
    shown: i64,
    kind: Kind,
    /// The film doesn't show its place: neither does its picture.
    hidden: bool,
}

#[derive(Clone, Serialize)]
pub struct GuideView {
    title: String,
    steps: Vec<StepView>,
}

#[derive(Clone, Serialize)]
struct StepView {
    #[serde(flatten)]
    step: Step,
    /// Nothing once its passage is removed: the guide leaves it aside.
    shown: Option<i64>,
    /// What its picture shows.
    area: [u32; 4],
}

/// Where the user clicked at `at`, if the film shows that place.
fn place(project: &Project, moment: &Moment) -> Option<[f64; 2]> {
    let seen = reframe::keeps(project.kept(), moment.place)
        && !pointer::covered(&project.masks, moment.at, moment.place);
    seen.then_some(moment.place)
}

pub(super) fn clicks(project: &Project, moments: &[Moment], timeline: &Timeline) -> Vec<Click> {
    let hidden = |moment: &Moment| place(project, moment).is_none();
    // A mark can have no place, or be removed since.
    let marks = project.marks.iter().map(|&at| {
        let mut here = moments.iter().filter(|m| m.at == at);
        (at, Kind::Mark, here.any(hidden))
    });
    let presses = moments.iter().filter(|moment| moment.kind != Kind::Mark);
    let presses = presses.map(|m| (m.at, m.kind, hidden(m)));
    let mut all: Vec<_> = presses.chain(marks).collect();
    all.sort_by_key(|(at, ..)| *at);
    all.dedup_by_key(|(at, ..)| *at);
    let shown = |(at, kind, hidden)| {
        Some(Click {
            at,
            shown: timeline.output_at(at)?,
            kind,
            hidden,
        })
    };
    all.into_iter().filter_map(shown).collect()
}

pub(super) fn view(
    project: &Project,
    moments: &[Moment],
    timeline: &Timeline,
) -> Option<GuideView> {
    let guide = project.guide.as_ref()?;
    let steps = guide.steps.iter().map(|step| StepView {
        step: step.clone(),
        shown: timeline.output_at(step.at),
        area: framed(project, moments, step),
    });
    Some(GuideView {
        title: guide.title.clone(),
        steps: steps.collect(),
    })
}

/// What the picture of a step shows of the source: never more than the film keeps. All of it for a click the film hides,
/// even one the user framed: that frame was drawn from the one around the click. A mark removed since is like it, as
/// nothing tells any more what hides its place.
fn framed(project: &Project, moments: &[Moment], step: &Step) -> [u32; 4] {
    let [x, y, w, h] = project.kept();
    let [left, top, right, bottom] = [x, y, x + w, y + h].map(|n| n.round() as u32);
    let (w, h) = (right - left, bottom - top);
    let around = |[x, y]: [f64; 2]| {
        let side = |at: f64, from: u32, whole: u32, least: u32| {
            let length = least.max(whole / 2).min(whole);
            let start = (at - f64::from(length) / 2.).max(f64::from(from)) as u32;
            let start = start.min(from + whole - length);
            (start, start + length)
        };
        let (left, right) = side(x, left, w, AROUND[0]);
        let (top, bottom) = side(y, top, h, AROUND[1]);
        [left, top, right, bottom]
    };
    let marked = project.marks.binary_search(&step.at).is_ok();
    let here = |m: &&Moment| m.at == step.at && (marked || m.kind != Kind::Mark);
    let asked = match moments.iter().find(here) {
        Some(moment) => place(project, moment).map(|click| step.frame.unwrap_or(around(click))),
        None => step.frame.filter(|_| marked),
    };
    let part = asked.map(|[l, t, r, b]| [l.max(left), t.max(top), r.min(right), b.min(bottom)]);
    // Cropped since, the film can keep too little of it.
    let enough =
        |&[l, t, r, b]: &[u32; 4]| r >= l + reframe::LEAST.min(w) && b >= t + reframe::LEAST.min(h);
    part.filter(enough).unwrap_or([left, top, right, bottom])
}

/// The picture of a step, as the guide has it: a JPEG, with neither the zooms of the film nor what surrounds it.
pub(crate) fn picture(
    source: &Path,
    project: &Project,
    moments: &[Moment],
    step: &Step,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    // At the speed of the take: a faster film would show the click a little before or after.
    let timeline = Timeline::new(project.duration, &project.cuts, &[]).ok_or("invalid cuts")?;
    let at = timeline.output_at(step.at).ok_or("removed step")?;
    let area = framed(project, moments, step);
    let mut options = project.render_settings(None).0;
    options.zooms.clear();
    options.backdrop = None;
    options.reframe.crop = Some(area);
    let (mut image, _) = media::project_still(source, &timeline, options, at, cancelled)?;
    let press = |m: &&Moment| m.at == step.at && m.kind != Kind::Mark;
    if let Some(click) = moments
        .iter()
        .find(press)
        .and_then(|moment| place(project, moment))
    {
        let [l, t, r, b] = area.map(f64::from);
        let share = [(click[0] - l) / (r - l), (click[1] - t) / (b - t)];
        if share.iter().all(|share| (0. ..1.).contains(share)) {
            ring(&mut image, project.reframe.shown(share));
        }
    }
    let longest = f64::from(image.width().max(image.height()));
    let image = crate::thumbs::scaled(&image, SIDE / longest);
    crate::output::encode(&image, crate::output::Format::Jpeg, QUALITY)
}

fn ring(image: &mut image::RgbaImage, [x, y]: [f64; 2]) {
    let size = image.dimensions();
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let unit = (w.max(h) / f64::from(AROUND[0])).max(0.5);
    let half = LINE * unit / 2.;
    // A light edge, to be seen on any colour.
    for (color, half) in [([255; 3], half + 2. * unit), (COLOR, half)] {
        let radius = RADIUS * unit;
        let cover = |far: f64| (half - (far - radius).abs() + 0.5).clamp(0., 1.);
        // The colours of a video come the other way round.
        let [red, green, blue] = color;
        let color = [blue, green, red];
        pointer::tint(image, size, [x * w, y * h], radius + half, color, cover);
    }
}

/// The steps a film shows, in order: what the pictures and the words of a guide are made from.
pub(crate) fn steps(project: &Project) -> Result<Vec<&Step>, String> {
    let timeline = project.timeline()?;
    let steps = project.guide.iter().flat_map(|guide| &guide.steps);
    Ok(steps
        .filter(|step| timeline.output_at(step.at).is_some())
        .collect())
}

/// The name of a picture beside the words, from the place of its step.
pub(crate) fn file(index: usize) -> String {
    format!("{}.jpg", index + 1)
}

/// The lines typed by the user, without what isn't text.
fn lines(text: &str) -> impl Iterator<Item = String> + '_ {
    let plain = |line: &str| {
        line.replace('\t', " ")
            .replace(|c: char| c.is_control(), "")
    };
    text.lines()
        .map(move |line| plain(line).trim().to_owned())
        .filter(|line| !line.is_empty())
}

/// The guide as a list, each picture in the file of its step.
pub(crate) fn markdown(title: &str, steps: &[&Step]) -> String {
    let mut out = String::new();
    let title = lines(title).collect::<Vec<_>>().join(" ");
    if !title.is_empty() {
        out += &format!("# {}\n\n", literal(&title));
    }
    for (index, step) in steps.iter().enumerate() {
        let number = format!("{}. ", index + 1);
        // What belongs to a step stands under its first word.
        let under = " ".repeat(number.len());
        let words: Vec<_> = lines(&step.text).map(|line| literal(&line)).collect();
        out += &number;
        if !words.is_empty() {
            out += &words.join(&format!("\\\n{under}"));
            out += &format!("\n\n{under}");
        }
        out += &format!("![{}]({})\n\n", index + 1, file(index));
    }
    out.truncate(out.trim_end().len());
    out + "\n"
}

/// A line that reads as it was typed: nothing in it is a title, a picture or code. An address written in full leads
/// where it says.
fn literal(line: &str) -> String {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let list = digits > 0 && line[digits..].starts_with(['.', ')']);
    let mark = line.starts_with(['#', '>', '+', '-', '=']);
    let (mut out, mut address) = (String::new(), 0);
    for (at, c) in line.char_indices() {
        if at >= address {
            address = at + self::address(&line[at..]);
            if address > at {
                out += &format!("<{}>", &line[at..address]);
            }
        }
        if at < address {
            continue;
        }
        // A title can also end with a `#`, which would go.
        let edge = mark && at == 0 || list && at == digits || c == '#' && at + 1 == line.len();
        if edge || "\\`*_[]<&~|$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// How long the address is that starts `line`, without what ends the sentence.
fn address(line: &str) -> usize {
    if !line.starts_with("http://") && !line.starts_with("https://") {
        return 0;
    }
    let ends = |c: char| c.is_whitespace() || "<>\"»".contains(c);
    let mut word = line.split(ends).next().unwrap_or_default();
    loop {
        // One that closes a parenthesis of the address is part of it.
        let extra = word.matches(')').count() > word.matches('(').count();
        let end = |c: char| ".,;:!?'".contains(c) || c == ')' && extra;
        match word.strip_suffix(end) {
            Some(shorter) => word = shorter,
            None => return word.len(),
        }
    }
}

/// The guide as a page to print. `name` stands for a title left empty, in what a reader of the file shows.
pub(crate) fn page(title: &str, name: &str, steps: &[&Step]) -> String {
    let title = lines(title).collect::<Vec<_>>().join(" ");
    let escaped = |line: &str| {
        let line = line.replace('&', "&amp;").replace('<', "&lt;");
        line.replace('>', "&gt;")
    };
    let mut out = String::from("<!doctype html><meta charset=\"utf-8\"><title>");
    out += &escaped(if title.is_empty() { name } else { &title });
    out += "</title><style>";
    out += STYLE;
    out += "</style>";
    if !title.is_empty() {
        out += &format!("<h1>{}</h1>", escaped(&title));
    }
    out += "<ol>";
    for (index, step) in steps.iter().enumerate() {
        let words: Vec<_> = lines(&step.text).map(|line| escaped(&line)).collect();
        out += &format!("<li><p>{}</p>", words.join("<br>"));
        out += &format!("<img src=\"{}\" alt=\"{}\">", file(index), index + 1);
    }
    out + "</ol>"
}

const STYLE: &str = "\
body{margin:0;font:11.5pt/1.5 'Segoe UI',sans-serif;color:#1b1d22;overflow-wrap:anywhere}\
h1{margin:0 0 9mm;font-size:22pt;line-height:1.25;font-weight:600}\
ol{margin:0;padding:0;list-style:none;counter-reset:step}\
li{position:relative;margin:0 0 10mm;padding-left:12mm;break-inside:avoid;counter-increment:step}\
li::before{content:counter(step);position:absolute;left:0;top:-.5mm;font-size:15pt;font-weight:600;color:#c8341f}\
p{margin:0 0 3mm;min-height:1.5em}\
img{display:block;max-width:100%;max-height:200mm;border:.3mm solid #d5d8de;border-radius:1.5mm}";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::SECOND;
    use crate::video_project::tests::{edit, fixture, scratch};
    use serde_json::json;

    fn step(at: i64, text: &str) -> Step {
        Step {
            at,
            text: text.into(),
            frame: None,
        }
    }

    fn click(at: i64, place: [f64; 2]) -> Moment {
        Moment {
            at,
            place,
            kind: Kind::Left,
        }
    }

    fn told(project: &Project, moments: &[Moment]) -> serde_json::Value {
        let timeline = project.timeline().unwrap();
        json!({
            "clicks": clicks(project, moments, &timeline),
            "guide": view(project, moments, &timeline),
        })
    }

    #[test]
    fn a_step_never_tells_where_a_click_the_film_hides_was() {
        let mut project = edit();
        project.size = (3840, 2160);
        project.masks = vec![(SECOND..2 * SECOND, [3000., 1700., 3200., 1900.])];
        project.cuts = std::iter::once(5 * SECOND..6 * SECOND).collect();
        // Clicked before the mask, under it, off the film once it is cropped, then in what is removed.
        let mark = |at| Moment {
            kind: Kind::Mark,
            ..click(at, [3100., 1800.])
        };
        let moments = [
            click(0, [3100., 1800.]),
            click(SECOND, [3100., 1800.]),
            click(3 * SECOND, [10., 10.]),
            click(5 * SECOND, [2000., 1000.]),
            mark(SECOND + SECOND / 2),
            mark(8 * SECOND),
        ];
        // The last one is removed since, and the pointer had no place at the one before.
        project.marks = vec![SECOND + SECOND / 2, 7 * SECOND];
        let mut steps: Vec<_> = moments[..4].iter().map(|m| step(m.at, "")).collect();
        // Framed around the click before the mask came.
        steps[1].frame = Some([2460, 1440, 3740, 2060]);
        // Drawn by the user, wider than what the film keeps.
        steps.push(Step {
            frame: Some([0, 0, 3840, 500]),
            ..step(7 * SECOND, "")
        });
        steps.push(Step {
            at: 8 * SECOND,
            ..steps[1].clone()
        });
        project.guide = Some(Guide {
            title: String::new(),
            steps,
        });
        project.reframe.crop = Some([100, 100, 3740, 2060]);
        let told = told(&project, &moments);
        let areas: Vec<[u32; 4]> = told["guide"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| serde_json::from_value(step["area"].clone()).unwrap())
            .collect();
        let whole = [100, 100, 3740, 2060];
        // Half of the film around the click, and no further than its edge.
        assert_eq!(areas[0], [1920, 1080, 3740, 2060]);
        assert_eq!(areas[1..3], [whole, whole]);
        assert_eq!(areas[4..], [[100, 100, 3740, 500], whole]);
        assert_eq!(told["guide"]["steps"][3]["shown"], json!(null));
        assert_eq!(told["guide"]["steps"][4]["shown"], json!(6 * SECOND));
        let hidden = |at| told["clicks"][at]["hidden"].clone();
        assert_eq!(
            [0, 1, 2, 3, 4].map(hidden),
            [false, true, true, true, false]
        );
        assert_eq!(told["clicks"].as_array().unwrap().len(), 5);
        // No place goes to the page, whatever hides it.
        assert!(told["clicks"][0].get("place").is_none());
        let kept: Vec<_> = steps_at(&project);
        assert_eq!(kept, [0, SECOND, 3 * SECOND, 7 * SECOND, 8 * SECOND]);
    }

    fn steps_at(project: &Project) -> Vec<i64> {
        let steps = super::steps(project).unwrap();
        steps.iter().map(|step| step.at).collect()
    }

    #[test]
    fn a_picture_is_protected_like_the_film_and_circles_only_a_click_it_shows() {
        let dir = scratch("guide-picture");
        let mut project = fixture(&dir);
        project.cuts.clear();
        project.audio.clear();
        project.masks = vec![(SECOND..2 * SECOND, [100., 40., 220., 140.])];
        let at = [SECOND / 2, SECOND + SECOND / 2];
        let moments = at.map(|at| click(at, [160., 90.]));
        let made = |project: &Project, moments: &[Moment], step: &Step| {
            let bytes = picture(&dir.join(SOURCE), project, moments, step, || false).unwrap();
            image::load_from_memory(&bytes).unwrap().into_rgb8()
        };
        let red = |image: &image::RgbImage| {
            let red = |p: &&image::Rgb<u8>| p[0] > 150 && p[1] < 120;
            image.pixels().filter(red).count()
        };
        let open = made(&project, &moments, &step(at[0], ""));
        assert_eq!(open.dimensions(), (320, 180));
        assert!(red(&open) > 50);
        // Under a mask: the same picture as without any click, and the mask is on it.
        let masked = made(&project, &moments, &step(at[1], ""));
        assert_eq!(masked, made(&project, &[], &step(at[1], "")));
        assert_eq!(red(&masked), 0);
        assert!(masked.get_pixel(160, 90)[1] < 20 && masked.get_pixel(20, 20)[1] > 20);
        // A frame of the user, an odd one, and a click it leaves out.
        let framed = Step {
            frame: Some([11, 7, 142, 110]),
            ..step(at[0], "")
        };
        let part = made(&project, &moments, &framed);
        assert!(part.width().abs_diff(131) < 2 && part.height().abs_diff(103) < 2);
        assert_eq!(red(&part), 0);
        project.cuts = std::iter::once(0..SECOND).collect();
        let gone = step(at[0], "");
        let source = dir.join(SOURCE);
        assert!(picture(&source, &project, &moments, &gone, || false).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_the_user_types_is_only_words_in_both_forms() {
        let steps = [
            step(
                0,
                "Open the *menu* [here](http://a.b) <b>\n\n  # then\u{7} `wait`\t& go\n",
            ),
            step(
                1,
                "See (https://a.b/x_y#/z?q=1&r), then «\u{a0}https://a.b/c_(d)\u{a0}»<i>. C #",
            ),
            step(2, "12. of 13\n- a_b\n</ol><script>1</script>"),
        ];
        let steps: Vec<_> = steps.iter().collect();
        assert_eq!(
            markdown("A <guide>\n#1", &steps),
            "# A \\<guide> #1\n\n\
             1. Open the \\*menu\\* \\[here\\](<http://a.b>) \\<b>\\\n   \\# then \\`wait\\` \\& go\n\n   ![1](1.jpg)\n\n\
             2. See (<https://a.b/x_y#/z?q=1&r>), then «\u{a0}<https://a.b/c_(d)>\u{a0}»\\<i>. C \\#\n\n   ![2](2.jpg)\n\n\
             3. 12\\. of 13\\\n   \\- a\\_b\\\n   \\</ol>\\<script>1\\</script>\n\n   ![3](3.jpg)\n"
        );
        let page = page(" ", "film & co", &steps);
        assert!(page.contains("<title>film &amp; co</title>") && !page.contains("<h1>"));
        assert!(page.contains("&lt;/ol&gt;&lt;script&gt;1&lt;/script&gt;</p>"));
        assert_eq!(page.matches("<li>").count(), 3);
        assert!(!page.contains("<script") && !page.contains("<b>"));
    }

    #[test]
    fn a_descriptor_with_an_impossible_guide_is_refused() {
        let good = json!({ "title": "t".repeat(TITLE), "steps": [
            { "at": 0, "text": "é".repeat(LONGEST), "frame": [0, 0, 320, 180] },
            { "at": SECOND, "text": "" },
        ]});
        let read = |guide: &serde_json::Value| {
            let mut project = serde_json::to_value(edit()).unwrap();
            project["guide"] = guide.clone();
            let project: Project = serde_json::from_value(project).map_err(text)?;
            project.timeline().map(|_| project)
        };
        assert!(read(&good).is_ok());
        for (path, value) in [
            ("/title", json!("t".repeat(TITLE + 1))),
            ("/steps/0/at", json!(-1)),
            ("/steps/0/at", json!(SECOND)),
            ("/steps/1/at", json!(30 * SECOND)),
            ("/steps/0/text", json!("e".repeat(LONGEST + 1))),
            ("/steps/0/frame", json!([0, 0, 321, 180])),
            ("/steps/0/frame", json!([200, 0, 100, 180])),
            ("/steps/0/frame", json!([0, 0, 1, 180])),
            ("/steps/0", json!({ "at": 0, "text": "", "path": "a.png" })),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(read(&bad).is_err(), "{path}");
        }
        let many: Vec<_> = (0..=MAX)
            .map(|at| json!({ "at": at, "text": "" }))
            .collect();
        let mut most = good.clone();
        most["steps"] = many[..MAX].into();
        assert!(read(&most).is_ok());
        most["steps"] = many.into();
        assert!(read(&most).is_err());
        // One written before it was known reads as it is, and stays the same.
        assert!(!serde_json::to_string(&edit()).unwrap().contains("guide"));
    }
}
