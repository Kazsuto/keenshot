//! What surrounds the film: its format, a background, a margin, a band, rounded corners and a shadow, the same for the
//! whole film. It comes last, over a picture already masked, drawn on and framed, and reads nothing else: a background
//! made of the film is made of what the film shows.
use super::*;
use image::RgbaImage;
use reframe::Reframe;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The shorter side the lengths are counted on: they follow the size of the film.
const UNIT: f64 = 1080.;
/// The longest side a format gives, as for a recording.
const LONGEST: f64 = 4096.;
/// The shorter side of a background made of the film, before it is enlarged.
const SMALL: f64 = 72.;
/// What the page keeps to open its panel again, once written.
const MAX_PAINT: usize = 4096;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
pub enum Format {
    /// That of the film.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "9:16")]
    Tall,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Shadow {
    #[default]
    None,
    Spread,
    Hug,
}

/// Lengths are in pixels of a film whose shorter side is 1080.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Backdrop {
    pub format: Format,
    /// The film covers all its room, and loses what goes past it. Else it shows whole.
    pub cover: bool,
    /// Where it is in its room, or the part it keeps when it covers it: 0 to 8, row by row.
    pub align: u8,
    pub padding: u8,
    /// A plain band around it.
    pub inset: u8,
    pub inset_color: [u8; 3],
    pub radius: u8,
    pub shadow: Shadow,
    pub opacity: u8,
    /// The record of the background. Left out, it is the film itself, blurred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// How much, for the film.
    pub blur: u8,
    /// How the page painted `picture`. Only the page reads it.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub paint: serde_json::Value,
}

/// Left, top, width and height.
type Area = [f64; 4];

/// Where everything goes in the whole picture.
struct Place {
    whole: (u32, u32),
    /// The band included.
    frame: Area,
    film: Area,
    unit: f64,
}

impl Backdrop {
    pub fn valid(&self) -> bool {
        self.align < 9
            && self.padding <= 200
            && self.inset <= 200
            && self.radius <= 50
            && (20..=100).contains(&self.opacity)
            && (1..=10).contains(&self.blur)
            && self.picture.as_deref().is_none_or(drawings::named)
            && self.paint.to_string().len() <= MAX_PAINT
    }

    /// The size of the whole, around a film of this size. A format keeps the film's shorter side.
    pub fn whole(&self, film: (u32, u32)) -> (u32, u32) {
        let long = match self.format {
            Format::Auto => return film,
            Format::Square => 1.,
            Format::Wide | Format::Tall => 16. / 9.,
        };
        let short = f64::from(film.0.min(film.1)).min(LONGEST / long);
        let [short, long] = [short, short * long].map(|side| (side.round() as u32 & !1).max(2));
        if self.format == Format::Tall {
            (short, long)
        } else {
            (long, short)
        }
    }

    fn place(&self, (w, h): (u32, u32)) -> Place {
        let whole = self.whole((w, h));
        let unit = f64::from(whole.0.min(whole.1)) / UNIT;
        let [pad, inset] = [self.padding, self.inset].map(|n| (f64::from(n) * unit).round());
        let room = [whole.0, whole.1].map(|side| (f64::from(side) - 2. * (pad + inset)).max(1.));
        let film = [w, h].map(f64::from);
        let scale = (room[0] / film[0]).min(room[1] / film[1]);
        let size = [0, 1].map(|n| {
            if self.cover {
                room[n]
            } else {
                (film[n] * scale).round().clamp(1., room[n])
            }
        });
        let at = self.aligned([0, 1].map(|n| room[n] - size[n]));
        Place {
            whole,
            frame: [
                pad + at[0],
                pad + at[1],
                size[0] + 2. * inset,
                size[1] + 2. * inset,
            ],
            film: [pad + inset + at[0], pad + inset + at[1], size[0], size[1]],
            unit,
        }
    }

    fn aligned(&self, free: [f64; 2]) -> [f64; 2] {
        let at = [self.align % 3, self.align / 3];
        [0, 1].map(|n| (free[n] * f64::from(at[n]) / 2.).round())
    }

    /// The part of a source picture the film keeps, in whole pixels: what `reframe` does, less what goes past the room.
    pub fn kept(&self, reframe: &Reframe, source: (u32, u32)) -> Area {
        let area = reframe.area(source);
        if !self.cover {
            return area;
        }
        let film = reframe.film(source);
        let [.., width, height] = self.place(film).film;
        let film = [film.0, film.1].map(f64::from);
        let scale = (width / film[0]).max(height / film[1]);
        let size = [width, height].map(|side| side / scale);
        let size = [0, 1].map(|n| size[n].round().clamp(1., film[n]));
        let at = self.aligned([0, 1].map(|n| film[n] - size[n]));
        let part = [
            at[0] / film[0],
            at[1] / film[1],
            size[0] / film[0],
            size[1] / film[1],
        ];
        within(area, reframe.back(part)).map(f64::round)
    }
}

/// The part of a source picture the film keeps, whatever surrounds it.
pub(crate) fn kept(reframe: &Reframe, backdrop: &Option<Backdrop>, source: (u32, u32)) -> Area {
    let area = |backdrop: &Backdrop| backdrop.kept(reframe, source);
    backdrop.as_ref().map_or_else(|| reframe.area(source), area)
}

/// The place in `area` of a part of it, given as shares.
fn within([x, y, w, h]: Area, part: Area) -> Area {
    [x + part[0] * w, y + part[1] * h, part[2] * w, part[3] * h]
}

/// How much of the pixel around a point is in `area`, whose corners are rounded.
fn covered([x, y, w, h]: Area, radius: f64, [px, py]: [f64; 2]) -> f64 {
    let radius = radius.min(w / 2.).min(h / 2.);
    let across = (px - x - w / 2.).abs() - (w / 2. - radius);
    let down = (py - y - h / 2.).abs() - (h / 2. - radius);
    let past = across.max(0.).hypot(down.max(0.)) + across.max(down).min(0.);
    (0.5 + radius - past).clamp(0., 1.)
}

/// `share` of 256 of `over`, and the rest of what is there.
fn mix(under: &mut [u8; 4], over: [u8; 4], share: u32) {
    let (a, b) = (u32::from_le_bytes(*under), u32::from_le_bytes(over));
    *under = media::mixed(a, b, share).to_le_bytes();
}

/// What lies under the film and never moves, in the colours of a video.
struct Under {
    /// Without one, it is made for each picture.
    ground: Option<Vec<u8>>,
    /// Without a ground, how dark the shadow is at each pixel, in each of its channels.
    shade: Vec<u8>,
}

type Key = (PathBuf, Backdrop, (u32, u32), (u32, u32));
/// The last two made: a still and a portion of the preview ask for the same, each at its own size.
static LAST: Mutex<Vec<(Key, Arc<Under>)>> = Mutex::new(Vec::new());

/// The film in its surroundings, for the pictures of one rendering.
pub(crate) struct Scene<'a> {
    backdrop: &'a Backdrop,
    reframe: &'a Reframe,
    source: (u32, u32),
    /// The part of the source the film keeps.
    kept: Area,
    place: Place,
    /// The size of the pictures made, which can be smaller than the film.
    size: (u32, u32),
    under: Arc<Under>,
}

impl<'a> Scene<'a> {
    pub fn open(
        folder: &Path,
        backdrop: &'a Backdrop,
        reframe: &'a Reframe,
        source: (u32, u32),
        size: (u32, u32),
    ) -> Result<Self, String> {
        let film = reframe.film(source);
        let place = backdrop.place(film);
        let key = (folder.to_owned(), backdrop.clone(), film, size);
        let mut last = LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let under = match last.iter().find(|(known, _)| *known == key) {
            Some((_, under)) => under.clone(),
            None => {
                let under = Arc::new(Under::new(folder, backdrop, &place, size)?);
                last.insert(0, (key, under.clone()));
                last.truncate(2);
                under
            }
        };
        Ok(Self {
            kept: backdrop.kept(reframe, source),
            backdrop,
            reframe,
            source,
            place,
            size,
            under,
        })
    }

    /// The part of the whole a zoom on `crop` shows when it enlarges the surroundings too.
    fn seen(&self, crop: Area) -> Area {
        let whole = [self.place.whole.0, self.place.whole.1].map(f64::from);
        let [x, y, w, h] = self.kept;
        let middle = [
            (crop[0] + crop[2] / 2. - x) / w,
            (crop[1] + crop[3] / 2. - y) / h,
        ];
        let middle = self.reframe.shown(middle);
        let [left, top, width, height] = self.place.film;
        let middle = [left + middle[0] * width, top + middle[1] * height];
        let side = whole.map(|side| side * (crop[2] / w).min(1.));
        let at = [0, 1].map(|n| (middle[n] - side[n] / 2.).clamp(0., whole[n] - side[n]));
        [at[0], at[1], side[0], side[1]]
    }

    /// The film, soft, over the whole picture. A zoom on the film alone leaves it as it is.
    fn blurred(
        &self,
        pixels: &[u8],
        enlarged: impl Fn(&[u8], (u32, u32)) -> Result<Vec<u8>, String>,
    ) -> Result<Vec<u8>, String> {
        let (w, h) = self.place.whole;
        let scale = SMALL / f64::from(w.min(h));
        let small = [w, h].map(|side| (f64::from(side) * scale).round() as u32);
        let small = (small[0], small[1]);
        let (source, kept) = (self.source, self.kept);
        let film = self.reframe.turned((kept[2] as u32, kept[3] as u32));
        let part = within(kept, self.reframe.back(cover(film, small)));
        // Some of its pixels are enough: the blur hides the others.
        let some = (small.0 * 4, small.1 * 4);
        let film = media::resample(pixels, source, kept, part, some, self.reframe, false)?;
        let all = [0., 0., f64::from(some.0), f64::from(some.1)];
        let film = media::resample(&film, some, all, all, small, &Reframe::default(), true)?;
        let film = RgbaImage::from_raw(small.0, small.1, film).ok_or("truncated picture")?;
        let blur = 0.8 + 0.4 * f32::from(self.backdrop.blur);
        // Not `fast_blur`: it rounds small strengths to the same few.
        let film = image::DynamicImage::from(film).blur(blur).into_rgba8();
        enlarged(film.as_raw(), small)
    }

    /// One picture. `pixels` are those of the source, already protected. `crop` is what a zoom shows of it, and with
    /// `whole` the surroundings grow with it.
    pub fn compose(
        &self,
        pixels: &[u8],
        crop: Option<Area>,
        whole: bool,
    ) -> Result<Vec<u8>, String> {
        let Self { size, reframe, .. } = *self;
        let [full_w, full_h] = [self.place.whole.0, self.place.whole.1].map(f64::from);
        let still = [0., 0., full_w, full_h];
        let seen = crop.filter(|_| whole).map_or(still, |crop| self.seen(crop));
        let shown = crop.filter(|_| !whole).unwrap_or(self.kept);
        let part = [
            seen[0] / full_w,
            seen[1] / full_h,
            seen[2] / full_w,
            seen[3] / full_h,
        ];
        let scale = [f64::from(size.0) / seen[2], f64::from(size.1) / seen[3]];
        let moved = |[x, y, w, h]: Area| {
            [
                (x - seen[0]) * scale[0],
                (y - seen[1]) * scale[1],
                w * scale[0],
                h * scale[1],
            ]
        };
        let enlarged = |pixels: &[u8], from: (u32, u32)| {
            let all = [0., 0., f64::from(from.0), f64::from(from.1)];
            let part = within(all, part);
            media::resample(pixels, from, all, part, size, &Reframe::default(), false)
        };
        let mut out = match &self.under.ground {
            Some(ground) if seen == still => ground.clone(),
            Some(ground) => enlarged(ground, size)?,
            None => {
                let mut out = self.blurred(pixels, enlarged)?;
                let shade = &self.under.shade;
                if seen == still {
                    darken(&mut out, size.0, shade);
                } else if !shade.is_empty() {
                    darken(&mut out, size.0, &enlarged(shade, size)?);
                }
                out
            }
        };
        let film = moved(self.place.film);
        let mut radius = f64::from(self.backdrop.radius) * self.place.unit * scale[0];
        if self.backdrop.inset > 0 {
            let [r, g, b] = self.backdrop.inset_color;
            let frame = moved(self.place.frame);
            let row = vec![[b, g, r, 255]; size.0 as usize];
            lay(&mut out, size, frame, radius, |_| &row);
            // The film follows the curve of the band: its corners never go past it.
            radius = (radius.min(frame[2] / 2.).min(frame[3] / 2.) - (film[0] - frame[0])).max(0.);
        }
        let start = [film[0], film[1]].map(|n| n.floor().max(0.));
        let end = [
            (film[0] + film[2]).ceil().min(f64::from(size.0)),
            (film[1] + film[3]).ceil().min(f64::from(size.1)),
        ];
        if start[0] >= end[0] || start[1] >= end[1] {
            return Ok(out);
        }
        let area = ((end[0] - start[0]) as u32, (end[1] - start[1]) as u32);
        let part = reframe.back([
            (start[0] - film[0]) / film[2],
            (start[1] - film[1]) / film[3],
            f64::from(area.0) / film[2],
            f64::from(area.1) / film[3],
        ]);
        let part = within(shown, part);
        let picture = media::resample(pixels, self.source, self.kept, part, area, reframe, true)?;
        let picture = picture.as_chunks::<4>().0;
        let (top, width) = (start[1] as usize, area.0 as usize);
        lay(&mut out, size, film, radius, |line| {
            &picture[(line - top) * width..]
        });
        Ok(out)
    }
}

/// The middle part of a picture, as shares, that covers another of the shape of `to`.
fn cover(from: (u32, u32), to: (u32, u32)) -> Area {
    let shape = |(w, h): (u32, u32)| f64::from(w.max(1)) / f64::from(h.max(1));
    let wider = shape(from) / shape(to);
    let side = [(1. / wider).min(1.), wider.min(1.)];
    [(1. - side[0]) / 2., (1. - side[1]) / 2., side[0], side[1]]
}

/// Paints `area`, corners rounded, with what `row` gives for each of its lines, from its first column on.
fn lay<'p>(
    out: &mut [u8],
    (w, h): (u32, u32),
    area: Area,
    radius: f64,
    row: impl Fn(usize) -> &'p [[u8; 4]] + Sync,
) {
    let [x, y, width, height] = area;
    let left = x.floor().max(0.) as usize;
    let right = (x + width).ceil().clamp(0., f64::from(w)) as usize;
    let lines = y.floor().max(0.) as usize..(y + height).ceil().clamp(0., f64::from(h)) as usize;
    // Between the corners, a line is the same all along.
    let edge = radius + 1.;
    let from = ((x + edge).ceil().max(0.) as usize).clamp(left, right);
    let to = ((x + width - edge).floor().max(0.) as usize).clamp(from, right);
    media::each_row(out, w, |line, pixels| {
        if !lines.contains(&line) || left >= right {
            return;
        }
        let over = row(line);
        let down = line as f64 + 0.5;
        let share = |across: f64| (covered(area, radius, [across, down]) * 256.).round() as u32;
        let middle = share(x + width / 2.);
        for column in (left..from).chain(to..right) {
            let share = share(column as f64 + 0.5);
            mix(&mut pixels[column], over[column - left], share);
        }
        if middle == 256 {
            pixels[from..to].copy_from_slice(&over[from - left..to - left]);
        } else {
            for column in from..to {
                mix(&mut pixels[column], over[column - left], middle);
            }
        }
    });
}

/// `shade` has four times the same number for each pixel, or nothing without a shadow.
fn darken(out: &mut [u8], width: u32, shade: &[u8]) {
    if shade.is_empty() {
        return;
    }
    let shade = shade.as_chunks::<4>().0;
    media::each_row(out, width, |line, pixels| {
        let start = line * width as usize;
        for (pixel, dark) in pixels.iter_mut().zip(&shade[start..]) {
            if dark[0] > 0 {
                let share = u32::from(dark[0]);
                mix(pixel, [0, 0, 0, 255], share + (share >> 7));
            }
        }
    });
}

impl Under {
    fn new(
        folder: &Path,
        backdrop: &Backdrop,
        place: &Place,
        size: (u32, u32),
    ) -> Result<Self, String> {
        let scale = f64::from(size.0) / f64::from(place.whole.0);
        let unit = place.unit * scale;
        let mut shade = Vec::new();
        // As the image editor casts it.
        let (blur, down, strength) = match backdrop.shadow {
            Shadow::None => (0., 0., 0.),
            Shadow::Spread => (28., 0., 1.),
            Shadow::Hug => (7., 5., 1.5),
        };
        if backdrop.shadow != Shadow::None {
            // Soft as it is, it is cast smaller, then enlarged: at full size it took longer than all the rest.
            let less = (blur * unit / 2.).floor().clamp(1., 8.);
            let small = [size.0, size.1].map(|side| (f64::from(side) / less).ceil() as u32);
            let small = (small[0], small[1]);
            let unit = unit / less;
            let [x, y, w, h] = place.frame.map(|n| n * scale / less);
            let frame = [x, y + down * unit, w, h];
            let dark = (f64::from(backdrop.opacity) / 100. * strength).min(1.) * 255.;
            let radius = f64::from(backdrop.radius) * unit;
            let cast = image::GrayImage::from_fn(small.0, small.1, |x, y| {
                let share = covered(frame, radius, [x, y].map(|n| f64::from(n) + 0.5));
                image::Luma([(share * dark).round() as u8])
            });
            let cast = image::DynamicImage::from(cast).blur((blur * unit) as f32);
            let cast = cast.into_luma8().into_raw();
            let cast: Vec<u8> = cast.into_iter().flat_map(|n| [n; 4]).collect();
            let all = [0., 0., f64::from(small.0), f64::from(small.1)];
            let part = [0., 0., f64::from(size.0) / less, f64::from(size.1) / less];
            shade = media::resample(&cast, small, all, part, size, &Reframe::default(), false)?;
        }
        let ground = match &backdrop.picture {
            None => None,
            Some(name) => {
                let picture = drawings::background(folder, name)?;
                let from = picture.dimensions();
                let mut pixels = picture.into_raw();
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                let all = [0., 0., f64::from(from.0), f64::from(from.1)];
                let part = within(all, cover(from, size));
                let mut out =
                    media::resample(&pixels, from, all, part, size, &Reframe::default(), true)?;
                darken(&mut out, size.0, &shade);
                shade = Vec::new();
                Some(out)
            }
        };
        Ok(Self { ground, shade })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video_project::editing::{Change, Editor};
    use serde_json::json;

    fn around(format: Format, cover: bool) -> Backdrop {
        Backdrop {
            format,
            cover,
            align: 4,
            opacity: 100,
            blur: 5,
            ..Default::default()
        }
    }

    /// The middle, then the four corners of a picture, as blue, green and red.
    fn seen(pixels: &[u8], (w, h): (u32, u32)) -> [[u8; 3]; 5] {
        let at = |x: u32, y: u32| {
            let [b, g, r, _] = pixels.as_chunks::<4>().0[(y * w + x) as usize];
            [b, g, r]
        };
        [
            at(w / 2, h / 2),
            at(0, 0),
            at(w - 1, 0),
            at(0, h - 1),
            at(w - 1, h - 1),
        ]
    }

    #[test]
    fn a_format_keeps_the_shorter_side_and_covering_it_keeps_the_part_seen() {
        for (film, format, whole) in [
            ((1920, 1080), Format::Auto, (1920, 1080)),
            ((321, 181), Format::Auto, (321, 181)),
            ((1920, 1080), Format::Wide, (1920, 1080)),
            ((1920, 1080), Format::Square, (1080, 1080)),
            ((1920, 1080), Format::Tall, (1080, 1920)),
            ((3840, 2160), Format::Tall, (2160, 3840)),
            // Windows encodes nothing longer.
            ((7680, 4320), Format::Wide, (4096, 2304)),
            ((607, 1080), Format::Square, (606, 606)),
            ((5120, 1440), Format::Wide, (2560, 1440)),
        ] {
            for cover in [false, true] {
                let mut backdrop = around(format, cover);
                assert_eq!(backdrop.whole(film), whole, "{film:?} {format:?}");
                for (padding, inset) in [(0, 0), (64, 12), (200, 200)] {
                    (backdrop.padding, backdrop.inset) = (padding, inset);
                    for align in 0..9 {
                        backdrop.align = align;
                        let place = backdrop.place(film);
                        for [x, y, w, h] in [place.frame, place.film] {
                            assert!(x >= 0. && y >= 0. && w >= 1. && h >= 1.);
                            assert!(x + w <= f64::from(whole.0) && y + h <= f64::from(whole.1));
                        }
                    }
                }
            }
        }

        let source = (1920, 1080);
        let mut tall = around(Format::Tall, true);
        let kept = |backdrop: &Backdrop, reframe: &Reframe| backdrop.kept(reframe, source);
        let plain = Reframe::default();
        assert_eq!(kept(&tall, &plain), [656., 0., 608., 1080.]);
        assert_eq!(
            around(Format::Tall, false).kept(&plain, source),
            [0., 0., 1920., 1080.]
        );
        // The left of the film, whichever way it was recorded.
        tall.align = 3;
        assert_eq!(kept(&tall, &plain)[0], 0.);
        let mirrored = Reframe {
            mirror: true,
            ..Default::default()
        };
        assert_eq!(kept(&tall, &mirrored), [1312., 0., 608., 1080.]);
        let mut turned = Reframe {
            turns: 1,
            ..Default::default()
        };
        // Already upright: all of it. Its top is what was on the left.
        assert_eq!(kept(&tall, &turned), [0., 0., 1920., 1080.]);
        let mut square = around(Format::Square, true);
        square.align = 1;
        assert_eq!(kept(&square, &turned), [0., 0., 1080., 1080.]);
        turned.crop = Some([100, 200, 1100, 700]);
        square.align = 7;
        assert_eq!(kept(&square, &turned), [600., 200., 500., 500.]);

        let part = [0.1, 0.2, 0.3, 0.4];
        for (mirror, turns) in (0..8).map(|n| (n > 3, n % 4)) {
            let framing = Reframe {
                crop: None,
                mirror,
                turns,
            };
            let [x, y, w, h] = framing.back(part);
            let [u, v] = framing.shown([x + w / 2., y + h / 2.]);
            assert!((u - 0.25).abs() < 1e-9 && (v - 0.4).abs() < 1e-9);
        }
    }

    #[test]
    fn a_backdrop_undoes_reopens_and_a_hostile_one_is_refused() {
        let before = json!({
            "version": 1, "revision": 1, "source": SOURCE, "sha256": ([0; 32]), "size": [320, 180],
            "duration": 100, "audio": [], "cuts": [], "masks": [], "silence": [], "outputScale": 1.0
        });
        let project: Project = serde_json::from_value(before.clone()).unwrap();
        assert_eq!(serde_json::to_value(&project).unwrap(), before);
        let mut backdrop = around(Format::Tall, true);
        backdrop.picture = Some("a".repeat(64));
        backdrop.paint = json!({ "fill": { "kind": "gradient", "index": 3 } });
        let mut editor = Editor::new(&project);
        let made = editor
            .apply(&project, Change::Backdrop(Some(backdrop.clone())))
            .unwrap();
        assert_eq!((project.film(), made.film()), ((320, 180), (180, 320)));
        assert_eq!(made.kept(), [110., 0., 101., 180.]);
        assert_eq!(made.records().count(), 1);
        let reopened: Project =
            serde_json::from_slice(&serde_json::to_vec(&made).unwrap()).unwrap();
        assert_eq!(reopened, made);
        let undone = editor.apply(&made, Change::Undo).unwrap();
        assert!(undone.backdrop.is_none());
        // A redo would need its picture.
        assert_eq!(editor.records().collect::<Vec<_>>(), ["a".repeat(64)]);
        assert_eq!(
            editor.apply(&undone, Change::Redo).unwrap().backdrop,
            made.backdrop
        );

        let good = serde_json::to_value(&backdrop).unwrap();
        for (field, value) in [
            ("format", json!("4:3")),
            ("align", json!(9)),
            ("padding", json!(201)),
            ("padding", json!(-1)),
            ("inset", json!(201)),
            ("radius", json!(51)),
            ("opacity", json!(19)),
            ("blur", json!(0)),
            ("blur", json!(11)),
            ("picture", json!("../secret.png")),
            ("paint", json!("x".repeat(MAX_PAINT))),
            ("other", json!(1)),
        ] {
            let mut bad = good.clone();
            bad[field] = value;
            let mut hostile = before.clone();
            hostile["backdrop"] = bad;
            let read = serde_json::from_value::<Project>(hostile);
            assert!(
                read.is_err() || read.unwrap().timeline().is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn a_smaller_film_keeps_its_lines_and_colours_and_each_zoom_its_surroundings() {
        // Plain grey, with one white line a pixel wide, and a red left half under it.
        let source = (320, 180);
        let (grey, white, red) = ([90, 90, 90, 0], [255; 4], [0, 0, 200, 0]);
        let pixels: Vec<u8> = (0..180 * 320)
            .flat_map(|i| match (i % 320, i / 320) {
                (_, 41) => white,
                (x, y) if x < 160 && y > 90 => red,
                _ => grey,
            })
            .collect();
        let framing = Reframe::default();
        let mut backdrop = around(Format::Square, false);
        backdrop.inset_color = [0, 255, 0];
        // Blue behind, painted at another size.
        let folder = tests_folder("scene");
        let mut png = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(50, 40, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        backdrop.picture = Some(drawings::add(&folder, png.get_ref(), source).unwrap());
        let size = backdrop.whole(source);
        assert_eq!(size, (180, 180));
        let compose = |backdrop: &Backdrop, crop, whole| {
            let scene = Scene::open(&folder, backdrop, &framing, source, size).unwrap();
            scene.compose(&pixels, crop, whole).unwrap()
        };
        let blue = [255, 0, 0];
        let out = compose(&backdrop, None, false);
        assert_eq!(seen(&out, size)[1..], [blue; 4]);
        let at = |out: &[u8], x: usize, y: usize| {
            let [b, g, r, _] = out.as_chunks::<4>().0[y * 180 + x];
            [b, g, r]
        };
        // The film is 180 by 101, from row 40 on. Its colours are exact, and its line is still there.
        assert_eq!(at(&out, 170, 60), [90, 90, 90]);
        assert_eq!(at(&out, 20, 120), [0, 0, 200]);
        let line: u32 = (55..70).map(|y| u32::from(at(&out, 90, y)[0]) - 90).sum();
        assert!((80..110).contains(&line), "{line}");

        // Enlarged alone, the film stays in its place. With the rest, it covers more, and the edge follows.
        let corner = Some([160., 0., 160., 90.]);
        let alone = compose(&backdrop, corner, false);
        assert_eq!(seen(&alone, size)[1..], [blue; 4]);
        assert_eq!(at(&alone, 20, 135), [90, 90, 90]);
        let all = compose(&backdrop, corner, true);
        assert_eq!(at(&all, 90, 175), [90, 90, 90]);
        assert_eq!(at(&all, 90, 1), blue);
        assert_ne!(at(&alone, 90, 175), [90, 90, 90]);

        // A band, then corners: nothing of the film outside them.
        (backdrop.padding, backdrop.inset, backdrop.radius) = (60, 30, 50);
        let out = compose(&backdrop, None, false);
        let film = backdrop.place(source).film;
        // Its corners follow those of the band.
        assert_eq!(at(&out, film[0] as usize, film[1] as usize), [0, 255, 0]);
        assert_eq!(
            at(&out, film[0] as usize + 3, film[1] as usize + 3),
            [90; 3]
        );
        assert_eq!(at(&out, film[0] as usize - 2, 90), [0, 255, 0]);
        backdrop.inset = 5;
        let out = compose(&backdrop, None, false);
        let film = backdrop.place(source).film;
        assert_eq!(at(&out, film[0] as usize, film[1] as usize), blue);
        backdrop.inset = 0;
        let out = compose(&backdrop, None, false);
        let film = backdrop.place(source).film;
        assert_eq!(at(&out, film[0] as usize, film[1] as usize), blue);
        // The shadow darkens what is around, never the film.
        backdrop.shadow = Shadow::Spread;
        let dark = compose(&backdrop, None, false);
        assert!(at(&dark, 90, film[1] as usize - 3)[0] < 200);
        assert_eq!(at(&dark, 90, 60), at(&out, 90, 60));

        // A picture that is lost leaves the film behind itself.
        backdrop.picture = None;
        backdrop.shadow = Shadow::None;
        let [_, corners @ ..] = seen(&compose(&backdrop, None, false), size);
        assert!(corners
            .iter()
            .all(|c| *c != blue && c.iter().any(|&n| n > 60)));
        // Enlarged alone, the film leaves it as it was.
        assert_eq!(seen(&compose(&backdrop, corner, false), size)[1..], corners);
        // Each strength is another one.
        let blurs = (1..=10).map(|blur| {
            compose(
                &Backdrop {
                    blur,
                    ..backdrop.clone()
                },
                None,
                false,
            )
        });
        let blurs: Vec<_> = blurs.collect();
        assert!(blurs.windows(2).all(|two| two[0] != two[1]));
        fs::remove_dir_all(folder).unwrap();
    }

    /// What the format leaves out never comes back, in the film, at the edge of a zoom or in the blur behind it.
    #[test]
    fn nothing_left_out_shows_in_the_film_or_behind_it() {
        let source = (320, 180);
        for (format, mirror, turns) in [
            (Format::Tall, false, 0),
            (Format::Square, true, 1),
            (Format::Wide, false, 3),
        ] {
            let framing = Reframe {
                crop: Some([20, 10, 300, 170]),
                mirror,
                turns,
            };
            let mut backdrop = around(format, true);
            (backdrop.padding, backdrop.align, backdrop.radius) = (90, 2, 20);
            let kept = backdrop.kept(&framing, source);
            let pixels: Vec<u8> = (0..180 * 320)
                .flat_map(|i| {
                    let place = [f64::from(i % 320), f64::from(i / 320)];
                    match reframe::keeps(kept, place) {
                        true => [120, 120, 120, 0],
                        false => [0, 255, 0, 0],
                    }
                })
                .collect();
            let size = media::halved(backdrop.whole(framing.film(source)));
            let folder = Path::new("nowhere");
            let scene = Scene::open(folder, &backdrop, &framing, source, size).unwrap();
            let [x, y, w, h] = kept;
            for crop in [
                None,
                Some([x, y, w / 8., h / 8.]),
                Some([x + w * 0.7, y + h * 0.7, w * 0.3, h * 0.3]),
            ] {
                for whole in [false, true] {
                    let out = scene.compose(&pixels, crop, whole).unwrap();
                    let plain = |p: &[u8; 4]| p[..3] == [120, 120, 120];
                    assert!(
                        out.as_chunks::<4>().0.iter().all(plain),
                        "{format:?} {crop:?}"
                    );
                }
            }
        }
    }

    fn tests_folder(name: &str) -> PathBuf {
        crate::video_project::tests::scratch(&format!("backdrop-{name}"))
    }
}
