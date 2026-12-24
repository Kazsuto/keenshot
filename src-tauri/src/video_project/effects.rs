//! The drawings that change the picture under them instead of covering it: a mosaic, a loupe and a spotlight. They read
//! the picture once its masks are on it, so none of them can bring back what a mask hides.
use super::text;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Mosaic,
    Loupe,
    Spotlight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Effect {
    pub kind: Kind,
    /// Left, top, right and bottom in the film. It can go past its edges.
    area: [f64; 4],
    /// Strength of a mosaic, magnification of a loupe, darkness in percent around a spotlight.
    value: f64,
    scale: f64,
}

type Item = serde_json::Map<String, serde_json::Value>;

impl Effect {
    /// Nothing for a drawing that only covers. The values can come from another PC.
    pub fn of(item: &Item, scale: f64) -> Result<Option<Self>, String> {
        let (kind, values) = match item.get("kind").and_then(|kind| kind.as_str()) {
            Some("mask") => (Kind::Mosaic, 1. ..=10.),
            Some("zoom") => (Kind::Loupe, 1. ..=10.),
            Some("spot") => (Kind::Spotlight, 0. ..=100.),
            _ => return Ok(None),
        };
        let number = |name: &str| {
            let value = item.get(name).and_then(serde_json::Value::as_f64);
            value
                .filter(|n| n.abs() <= 100_000.)
                .ok_or("invalid drawing")
        };
        let ([x1, y1], [x2, y2]) = (
            [number("x1")?, number("y1")?],
            [number("x2")?, number("y2")?],
        );
        let area = [x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2)];
        let value = number("value")?;
        if area[0] >= area[2] || area[1] >= area[3] || !values.contains(&value) {
            return Err("invalid drawing".into());
        }
        Ok(Some(Self {
            kind,
            area,
            value,
            scale,
        }))
    }

    /// The columns and the rows of the film it touches.
    fn cells(&self, (w, h): (usize, usize)) -> [Range<usize>; 2] {
        let side = |from: f64, to: f64, most: usize| {
            let end = (to.ceil().max(0.) as usize).min(most);
            (from.floor().max(0.) as usize).min(end)..end
        };
        let [left, top, right, bottom] = self.area;
        [side(left, right, w), side(top, bottom, h)]
    }
}

/// `share` of 255 of `over`, the rest of `under`.
fn mix(over: u8, under: u8, share: u8) -> u8 {
    let share = u32::from(share);
    ((u32::from(over) * share + u32::from(under) * (255 - share) + 127) / 255) as u8
}

/// Gives `paint` these rows of the picture, `unit` at a time, on several cores.
fn bands(
    pixels: &mut [u8],
    width: usize,
    rows: Range<usize>,
    unit: usize,
    paint: impl Fn(usize, &mut [u8]) + Sync,
) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let part = pixels.get_mut(rows.start * width * 4..rows.end * width * 4);
    let part = part.ok_or("truncated source")?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let band = rows.len().div_ceil(unit).div_ceil(threads) * unit;
    std::thread::scope(|scope| {
        for (n, part) in part.chunks_mut(band * width * 4).enumerate() {
            let paint = &paint;
            scope.spawn(move || {
                for (i, part) in part.chunks_mut(unit * width * 4).enumerate() {
                    paint(rows.start + n * band + i * unit, part);
                }
            });
        }
    });
    Ok(())
}

/// Each block of the picture takes its mean colour.
fn mosaic(one: &Effect, share: u8, pixels: &mut [u8], film: (usize, usize)) -> Result<(), String> {
    let [columns, rows] = one.cells(film);
    let block = ((3. + 3. * one.value) * one.scale).round().max(3.) as usize;
    bands(pixels, film.0, rows, block, |_, part| {
        for left in columns.clone().step_by(block) {
            let line = left..(left + block).min(columns.end);
            let mut sum = [0_u64; 3];
            for row in part.as_chunks::<4>().0.chunks(film.0) {
                for pixel in &row[line.clone()] {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u64::from(*value);
                    }
                }
            }
            let count = (line.len() * (part.len() / 4 / film.0)) as u64;
            let mean = sum.map(|sum| ((sum + count / 2) / count) as u8);
            for row in part.as_chunks_mut::<4>().0.chunks_mut(film.0) {
                for pixel in &mut row[line.clone()] {
                    for (under, over) in pixel.iter_mut().zip(mean) {
                        *under = mix(over, *under, share);
                    }
                }
            }
        }
    })
}

/// The middle of its disc, larger. `seen`: the picture before any loupe, so that none shows another.
fn loupe(
    one: &Effect,
    share: u8,
    pixels: &mut [u8],
    seen: &[u8],
    film: (usize, usize),
) -> Result<(), String> {
    let [columns, rows] = one.cells(film);
    let [left, top, right, bottom] = one.area;
    let (x, y, radius) = (
        (left + right) / 2.,
        (top + bottom) / 2.,
        (right - left) / 2.,
    );
    let seen = seen.as_chunks::<4>().0;
    if seen.len() < film.0 * film.1 {
        return Err("truncated source".into());
    }
    // The two neighbours of a place, and the share of the second.
    let tap = |centre: f64, by: f64, most: usize| {
        let at = (centre + by / one.value - 0.5).clamp(0., (most - 1) as f64);
        let near = at as usize;
        (near, (near + 1).min(most - 1), (at.fract() * 255.) as u8)
    };
    bands(pixels, film.0, rows, 1, |row, line| {
        let dy = row as f64 + 0.5 - y;
        let (up, down, lower) = tap(y, dy, film.1);
        let line = &mut line.as_chunks_mut::<4>().0[columns.clone()];
        for (column, pixel) in columns.clone().zip(line) {
            let dx = column as f64 + 0.5 - x;
            if dx * dx + dy * dy >= radius * radius {
                continue;
            }
            let (near, far, later) = tap(x, dx, film.0);
            let read = |row: usize, channel: usize| {
                let [a, b] = [near, far].map(|x| seen[row * film.0 + x][channel]);
                mix(b, a, later)
            };
            for (channel, under) in pixel.iter_mut().enumerate() {
                *under = mix(
                    mix(read(down, channel), read(up, channel), lower),
                    *under,
                    share,
                );
            }
        }
    })
}

/// One veil for all of them: what one of them lights stays clear.
fn veil(
    all: &[(Effect, u8)],
    pixels: &mut [u8],
    film: (usize, usize),
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    let most = all.iter().map(|(_, share)| *share).max().unwrap_or(0);
    if most == 0 {
        return Ok(());
    }
    let dark = |(one, share): &(Effect, u8)| one.value / 100. * f64::from(*share) / 255.;
    let dark = all.iter().map(dark).fold(0., f64::max);
    let mut lit = vec![0_u8; film.0 * film.1];
    for (one, share) in all {
        if cancelled() {
            return Err(crate::media::SUPERSEDED.into());
        }
        let [columns, rows] = one.cells(film);
        for row in lit.chunks_mut(film.0).take(rows.end).skip(rows.start) {
            for lit in &mut row[columns.clone()] {
                *lit = (*lit).max(*share);
            }
        }
    }
    // What is left of a pixel, by how much of it is lit.
    let left: [u8; 256] = std::array::from_fn(|lit| {
        let shade = dark * (1. - (lit as f64 / f64::from(most)).min(1.));
        (255. * (1. - shade)).round() as u8
    });
    bands(pixels, film.0, 0..film.1, 1, |row, line| {
        let lit = &lit[row * film.0..][..film.0];
        for (pixel, lit) in line.as_chunks_mut::<4>().0.iter_mut().zip(lit) {
            for value in pixel {
                *value = mix(*value, 0, left[usize::from(*lit)]);
            }
        }
    })
}

/// Over a picture whose masks are on it: the mosaics, then the loupes, which show them, then the veil. Each one with
/// its share of 255.
pub(crate) fn apply(
    all: &[(Effect, u8)],
    pixels: &mut [u8],
    film: (u32, u32),
    cancelled: &impl Fn() -> bool,
) -> Result<(), String> {
    let film = (
        usize::try_from(film.0).map_err(text)?,
        usize::try_from(film.1).map_err(text)?,
    );
    let of = |kind| all.iter().copied().filter(move |(one, _)| one.kind == kind);
    let going = || match cancelled() {
        true => Err(String::from(crate::media::SUPERSEDED)),
        false => Ok(()),
    };
    for (one, share) in of(Kind::Mosaic) {
        going()?;
        mosaic(&one, share, pixels, film)?;
    }
    if of(Kind::Loupe).next().is_some() {
        let seen = pixels.to_vec();
        for (one, share) in of(Kind::Loupe) {
            going()?;
            loupe(&one, share, pixels, &seen, film)?;
        }
    }
    veil(
        &of(Kind::Spotlight).collect::<Vec<_>>(),
        pixels,
        film,
        cancelled,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: (u32, u32) = (64, 48);

    fn read(kind: &str, value: f64, [x1, y1, x2, y2]: [f64; 4]) -> Result<Option<Effect>, String> {
        let item = serde_json::json!({"kind": kind, "value": value, "x1": x1, "y1": y1, "x2": x2, "y2": y2});
        Effect::of(item.as_object().unwrap(), 1.)
    }

    fn one(kind: &str, value: f64, area: [f64; 4]) -> (Effect, u8) {
        (read(kind, value, area).unwrap().unwrap(), 255)
    }

    /// Grey, with one white column.
    fn picture() -> Vec<u8> {
        let white = |n: usize| if n % 64 == 34 { 255 } else { 100 };
        (0..64 * 48).flat_map(|n| [white(n); 4]).collect()
    }

    fn drawn(all: &[(Effect, u8)]) -> impl Fn(usize, usize) -> u8 {
        let mut pixels = picture();
        apply(all, &mut pixels, FILM, &|| false).unwrap();
        move |x, y| pixels[(y * 64 + x) * 4]
    }

    #[test]
    fn a_loupe_enlarges_the_middle_of_its_disc_and_nothing_else() {
        let at = drawn(&[one("zoom", 2., [22., 14., 42., 34.])]);
        // The column at 34, two pixels from the centre at 32, goes twice as far and is twice as wide.
        assert!(at(36, 24) > 180 && at(37, 24) > 180);
        assert_eq!((at(34, 12), at(34, 36)), (255, 255), "above and below");
        // A corner of its box is out of its disc.
        assert_eq!(at(22, 14), 100);
        // Past the edges of the film, whatever a received file holds.
        let _ = drawn(&[one("zoom", 10., [-90_000., -90_000., 90_000., 90_000.])]);
        let _ = drawn(&[one("mask", 10., [60., 40., 90_000., 90_000.])]);
        let _ = drawn(&[one("zoom", 2., [200., 200., 300., 300.])]);
    }

    #[test]
    fn spotlights_share_one_veil_and_each_one_stays_clear() {
        let two = [
            one("spot", 50., [0., 0., 10., 10.]),
            one("spot", 80., [20., 0., 30., 10.]),
        ];
        let at = drawn(&two);
        assert_eq!([at(5, 5), at(25, 5), at(15, 5)], [100, 100, 20]);
        // One that comes in does not dim what it lights, nor the other one.
        let at = drawn(&[two[0], (two[1].0, 128)]);
        assert_eq!(at(5, 5), 100);
        assert!(at(25, 5) > at(15, 5));
        let at = drawn(&[(two[0].0, 128)]);
        assert_eq!((at(5, 5), at(40, 40)), (100, 75));
    }

    #[test]
    fn a_mosaic_levels_each_block_and_a_loupe_shows_it() {
        let mosaic = one("mask", 1., [31., 10., 43., 40.]);
        let at = drawn(&[mosaic]);
        assert_eq!((at(31, 20), at(36, 20), at(37, 20)), (126, 126, 100));
        assert_eq!(at(34, 5), 255);
        let at = drawn(&[one("zoom", 2., [22., 14., 42., 34.]), mosaic]);
        assert!((32..40).all(|x| at(x, 24) < 140), "the column came back");
    }

    #[test]
    fn values_no_page_sends_are_refused() {
        let area = [0., 0., 10., 10.];
        for (kind, value, area) in [
            ("zoom", 0., area),
            ("zoom", 11., area),
            ("mask", 0., area),
            ("mask", 1e9, area),
            ("spot", -1., area),
            ("spot", 101., area),
            ("spot", 50., [0., 0., 0., 10.]),
            ("zoom", 2., [0., 0., 1e300, 10.]),
        ] {
            assert!(read(kind, value, area).is_err(), "{kind} {value} {area:?}");
        }
        assert!(Effect::of(serde_json::json!({"kind": "zoom"}).as_object().unwrap(), 1.).is_err());
        assert_eq!(read("rect", 0., area).unwrap(), None);
    }
}
