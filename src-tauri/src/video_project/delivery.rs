//! How a project is exported: the size, the rate and the weight of the file, never what the film shows.

use serde::{Deserialize, Serialize};

use crate::media::{self, GifOptions};
use crate::retouch::{target, Quality};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Size {
    #[default]
    Source,
    /// The shorter side in pixels, so that a vertical film has its 1080p too.
    Lines(u16),
    Percent(u8),
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Rate {
    /// Follows the size and the frames.
    Quality(Quality),
    /// The same whatever they are.
    Kbps(u32),
}

/// The default is the film as it is, at the quality of a recording.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Movie {
    pub size: Size,
    pub rate: Rate,
    /// Frames per second, the film's own without it.
    pub fps: Option<u8>,
}

/// The encoders of Windows refuse a side of 32 pixels.
const SMALLEST: f64 = 48.;

impl Default for Movie {
    fn default() -> Self {
        Self {
            size: Size::Source,
            rate: Rate::Quality(Quality::High),
            fps: None,
        }
    }
}

impl Movie {
    pub fn valid(&self) -> bool {
        let size = match self.size {
            Size::Source => true,
            Size::Lines(lines) => [720, 1080, 2160].contains(&lines),
            Size::Percent(share) => [25, 50, 75].contains(&share),
        };
        let rate = match self.rate {
            Rate::Quality(_) => true,
            Rate::Kbps(rate) => (100..=100_000).contains(&rate),
        };
        size && rate && self.fps.is_none_or(|fps| (1..=120).contains(&fps))
    }

    /// Never larger than the film, with even sides.
    pub fn size(&self, film: (u32, u32)) -> (u32, u32) {
        let short = f64::from(film.0.min(film.1).max(1));
        let scale = match self.size {
            Size::Source => 1.,
            Size::Lines(lines) => f64::from(lines) / short,
            Size::Percent(share) => f64::from(share) / 100.,
        };
        target(film, scale.max(SMALLEST / short))
    }

    /// Never more than the film has: the same picture twice adds nothing.
    pub fn fps(&self, film: u32) -> u32 {
        self.fps.map_or(film, |fps| film.min(fps.into())).max(1)
    }

    /// Bits per second of the picture, at most when a quality decides.
    pub fn rate(&self, size: (u32, u32), fps: u32) -> u32 {
        match self.rate {
            Rate::Quality(quality) => media::bitrate(size, fps, quality.bpp()),
            Rate::Kbps(rate) => rate * 1000,
        }
    }

    /// How close to the film every picture stays, from 1 to 100. Under a rate set by hand, the best there is: the
    /// encoder has nothing to spend more on.
    pub fn care(&self) -> u32 {
        match self.rate {
            Rate::Quality(Quality::High) => 80,
            Rate::Quality(Quality::Medium) => 60,
            Rate::Quality(Quality::Low) => 40,
            Rate::Kbps(_) => 100,
        }
    }

    /// What to ask for when this PC does not write this movie: a smaller one, a slower one, or one that is both when
    /// neither is enough. `writes` tries a size and a rate.
    pub fn instead(
        &self,
        film: (u32, u32),
        fps: u32,
        writes: impl Fn((u32, u32), u32) -> bool,
    ) -> Vec<Movie> {
        let area = |movie: &Movie| {
            let (width, height) = movie.size(film);
            u64::from(width) * u64::from(height)
        };
        let lines = [2160, 1080, 720].map(Size::Lines);
        let mut smaller: Vec<_> = lines
            .into_iter()
            .chain([75, 50, 25].map(Size::Percent))
            .map(|size| Movie { size, ..*self })
            .filter(|movie| area(movie) < area(self))
            .collect();
        smaller.sort_by_key(|movie| std::cmp::Reverse(area(movie)));
        let now = self.fps(fps);
        let slower = |movie: Movie| {
            let less = [60, 30, 24, 15].into_iter();
            less.filter(move |fps| u32::from(*fps) < now)
                .map(move |fps| Movie {
                    fps: Some(fps),
                    ..movie
                })
        };
        let good = |movie: &Movie| writes(movie.size(film), movie.fps(fps));
        let mut found: Vec<_> = smaller.iter().copied().find(good).into_iter().collect();
        found.extend(slower(*self).find(good));
        if found.is_empty() {
            found.extend(smaller.into_iter().flat_map(slower).find(good));
        }
        found
    }
}

/// The settings of the recorded GIFs, for one film.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Gif {
    pub fps: u8,
    /// 0 keeps the film's.
    pub width: u16,
    pub optimize: bool,
    pub quality: u8,
}

impl Gif {
    pub fn of(settings: &Settings) -> Self {
        Self {
            fps: settings.gif_fps,
            width: settings.gif_width,
            optimize: settings.gif_optimize,
            quality: settings.gif_quality,
        }
    }

    pub fn valid(&self) -> bool {
        (5..=30).contains(&self.fps) && (1..=100).contains(&self.quality)
    }

    pub fn options(&self) -> GifOptions {
        GifOptions {
            fps: self.fps.into(),
            width: self.width.into(),
            optimize: self.optimize,
            quality: self.quality,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_is_never_larger_or_faster_than_its_film() {
        let made = |size, film| {
            let movie = Movie {
                size,
                ..Default::default()
            };
            movie.size(film)
        };
        let (hd, tall) = ((1920, 1080), (1080, 1920));
        for (size, film, wanted) in [
            (Size::Source, (1001, 601), (1000, 600)),
            (Size::Lines(720), hd, (1280, 720)),
            (Size::Lines(720), tall, (720, 1280)),
            (Size::Lines(1080), tall, tall),
            // Chosen for another film: this one keeps its size.
            (Size::Lines(2160), hd, hd),
            (Size::Lines(1080), (3440, 1440), (2580, 1080)),
            (Size::Lines(720), (1366, 767), (1282, 720)),
            (Size::Percent(75), (1366, 767), (1024, 574)),
            (Size::Percent(25), (200, 100), (96, 48)),
            (Size::Percent(25), (60, 40), (60, 40)),
        ] {
            assert_eq!(made(size, film), wanted, "{size:?} {film:?}");
        }
        let at = |fps| Movie {
            fps,
            ..Default::default()
        };
        assert_eq!(
            [None, Some(15), Some(60)].map(|n| at(n).fps(30)),
            [30, 15, 30]
        );
        // A quality follows the picture, a rate does not.
        assert_eq!(at(None).rate((3840, 2160), 30), at(None).rate(hd, 30) * 4);
        let fixed = Movie {
            rate: Rate::Kbps(1500),
            ..Default::default()
        };
        assert_eq!([fixed.rate(hd, 60), fixed.rate((2, 2), 1)], [1_500_000; 2]);
    }

    /// The encoder of another PC, which takes no more than `most` pixels at `fastest` pictures per second.
    #[test]
    fn a_refused_movie_gets_the_closest_ones_this_pc_writes() {
        let (film, fps) = ((3840, 2160), 60);
        let asked = Movie {
            rate: Rate::Kbps(8000),
            ..Default::default()
        };
        let instead = |movie: Movie, most: (u32, u32), fastest| {
            let writes = |(w, h): (u32, u32), fps| w * h <= most.0 * most.1 && fps <= fastest;
            movie.instead(film, fps, writes)
        };
        let set = |size, fps| Movie { size, fps, ..asked };
        let (hd, uhd) = ((1920, 1080), film);
        assert_eq!(
            instead(asked, hd, 60),
            [set(Size::Lines(1080), None)],
            "too large"
        );
        assert_eq!(
            instead(asked, uhd, 30),
            [set(Size::Source, Some(30))],
            "too fast"
        );
        // Neither is enough alone, then nothing is.
        assert_eq!(instead(asked, hd, 30), [set(Size::Lines(1080), Some(30))]);
        assert_eq!(instead(asked, hd, 10), []);
        // Never larger or faster than what was asked.
        let low = set(Size::Lines(720), Some(24));
        assert_eq!(
            instead(low, (1000, 600), 24),
            [set(Size::Percent(25), Some(24))]
        );
        // Either would do.
        let either = asked.instead(film, fps, |(w, _), fps| w < 3840 || fps <= 30);
        assert_eq!(
            either,
            [set(Size::Percent(75), None), set(Size::Source, Some(30))]
        );
    }
}
