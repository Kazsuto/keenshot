//! The pointer of a film recorded without one, drawn again from the private journal. It is part of what a mask hides.
//! The journal is read by windows: however long the film, only what surrounds one moment is held.
use super::gestures::{Event, Motion, Shape, MAX_ROW, NAME};
use super::*;
use crate::media::SECOND;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, SeekFrom};

/// A button held longer than this no longer shows. The same for a portion and for the whole film: neither has to read
/// the journal from its beginning.
const BACK: i64 = 30 * SECOND;
/// Far more than a mouse sends in that time. A received journal can hold anything.
pub(super) const MOST: usize = 400_000;
const PRESS: i64 = SECOND * 8 / 100;
const RELEASE: i64 = SECOND * 15 / 100;
/// How much smaller the pointer gets while a button is held.
const PRESSED: f64 = 0.16;

/// Without a move for this long, it rests: a steady motion stops there too.
const REST: i64 = SECOND * 15 / 100;
/// The longest steady stretch. On the clock of the source, so that a portion finds the same ones.
const STRETCH: i64 = 5 * SECOND;
/// How far the smoothing looks on each side, at 100 %.
const SMOOTH: i64 = SECOND / 4;
const SAMPLES: i32 = 24;
/// At rest for this long, it fades out, and is back just before it moves.
const IDLE: i64 = 2 * SECOND;
/// The most places one trail is made of.
const TRAIL: i64 = 32;
/// Radius of the halo, radius of a wave from its first to its last picture and width of its ring, at 100 %.
const HALO: f64 = 20.;
const WAVE: [f64; 2] = [5., 28.];
const RING: f64 = 3.;
/// The longest a picture of a moving film lasts.
pub(super) const PICTURE: i64 = SECOND / 30;
/// The most waves of one picture.
const WAVES: usize = 32;
const FADE: i64 = SECOND * 3 / 10;
const RETURN: i64 = SECOND / 5;

/// Only in a film whose pictures have no pointer.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Pointer {
    /// Pixels of the film for one pixel of the screen at 100 %.
    pub scale: f64,
    #[serde(default, skip_serializing_if = "Look::plain")]
    pub look: Look,
}

/// What the edit can change.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Look {
    /// A light body and a dark edge, instead of the opposite.
    light: bool,
    /// In percent.
    size: u16,
    /// One speed between two clicks or two rests, along the same path.
    steady: bool,
    /// In percent.
    smoothing: u8,
    /// Out of sight at rest.
    hide: bool,
    /// Smaller while a button is held.
    press: bool,
    /// A disc that follows it.
    halo: bool,
    /// A ring that grows from each click.
    wave: bool,
    /// Of the halo and the wave: red, green, blue.
    color: [u8; 3],
    /// Of a wave, in milliseconds.
    duration: u16,
    /// The wave starts fast and slows down.
    eased: bool,
    /// How much of the time between two pictures leaves a trail, in percent.
    blur: u8,
    /// A sound at each click.
    pub click: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            light: false,
            size: 100,
            steady: false,
            smoothing: 0,
            hide: false,
            press: true,
            halo: false,
            wave: false,
            color: [255, 214, 10],
            duration: 450,
            eased: true,
            blur: 0,
            click: false,
        }
    }
}

impl Look {
    fn plain(&self) -> bool {
        *self == Self::default()
    }

    fn wave(&self) -> i64 {
        i64::from(self.duration) * (SECOND / 1000)
    }

    fn reach(&self) -> i64 {
        SMOOTH * i64::from(self.smoothing) / 100
    }

    /// How long after a moment the journal still changes what shows then.
    fn ahead(&self) -> i64 {
        let steady = if self.steady { STRETCH + REST } else { 0 };
        let back = if self.hide { RETURN } else { 0 };
        (self.reach() + steady).max(back)
    }
}

impl Pointer {
    pub fn new(scale: f64) -> Self {
        Self {
            // Three decimals are far below what shows.
            scale: (scale.clamp(0.01, 10.) * 1000.).round() / 1000.,
            look: Look::default(),
        }
    }

    pub fn valid(&self) -> bool {
        let look = &self.look;
        (0.01..=10.).contains(&self.scale)
            && (25..=400).contains(&look.size)
            && look.smoothing <= 100
            && (100..=2000).contains(&look.duration)
            && look.blur <= 100
    }
}

/// The rows of the journal around one moment.
pub(super) struct Trail {
    pub file: BufReader<File>,
    /// From the last one before the window to the first one after it.
    events: VecDeque<Event>,
    ended: bool,
}

impl Trail {
    pub fn open(folder: &Path) -> Result<Self, String> {
        Ok(Self {
            file: BufReader::new(admission::member(folder, NAME)?),
            events: VecDeque::new(),
            ended: false,
        })
    }

    pub fn row(input: &mut impl BufRead) -> Result<Option<(Event, u64)>, String> {
        let mut row = Vec::new();
        let read = input.take(MAX_ROW).read_until(b'\n', &mut row);
        if read.map_err(text)? == 0 {
            return Ok(None);
        }
        let event = serde_json::from_slice(&row).map_err(text)?;
        Ok(Some((event, row.len() as u64)))
    }

    /// Where the last row before `at` starts, or the first of all, and where the next one does.
    fn find(&mut self, at: i64) -> Result<(u64, u64), String> {
        let end = self.file.get_ref().metadata().map_err(text)?.len();
        let (mut before, mut low, mut high, mut found) = (0, 0, end, end);
        while low < high {
            let middle = low + (high - low) / 2;
            let mut start = middle;
            if middle > 0 {
                // From the byte before: `middle` can be the start of a row.
                self.file.seek(SeekFrom::Start(middle - 1)).map_err(text)?;
                let mut rest = Vec::new();
                let read = (&mut self.file).take(MAX_ROW).read_until(b'\n', &mut rest);
                start = middle - 1 + read.map_err(text)? as u64;
            } else {
                self.file.rewind().map_err(text)?;
            }
            match Self::row(&mut self.file)? {
                Some((event, length)) if start < high && event.0 < at => {
                    (before, low) = (start, start + length);
                }
                Some(_) if start < high => (high, found) = (middle, start),
                _ => high = middle,
            }
        }
        Ok((before, found))
    }

    /// Starts again at the last row before `at`.
    pub fn seek(&mut self, at: i64) -> Result<(), String> {
        let (before, _) = self.find(at)?;
        self.file.seek(SeekFrom::Start(before)).map_err(text)?;
        self.events.clear();
        self.ended = false;
        Ok(())
    }

    /// Holds what `BACK` before `from` to just after `until` contains. `from` only goes forward until the next `seek`.
    fn hold(&mut self, from: i64, until: i64) -> Result<(), String> {
        while self.events.get(1).is_some_and(|e| e.0 <= from - BACK) {
            self.events.pop_front();
        }
        while !self.ended && self.events.back().is_none_or(|e| e.0 <= until) {
            match Self::row(&mut self.file)? {
                Some((event, _)) => self.events.push_back(event),
                None => self.ended = true,
            }
            if self.events.get(1).is_some_and(|e| e.0 <= from - BACK) {
                self.events.pop_front();
            }
            if self.events.len() > MOST {
                return Err("gesture track too dense".into());
            }
        }
        Ok(())
    }
}

/// Reads the whole journal, one row at a time.
pub(super) fn rows(folder: &Path) -> Result<impl FnMut() -> Result<Option<Event>, String>, String> {
    let mut trail = Trail::open(folder)?;
    Ok(move || Ok(Trail::row(&mut trail.file)?.map(|(event, _)| event)))
}

/// What the pointer looks like at one moment, in pixels of the film.
#[derive(Debug, PartialEq)]
struct State {
    at: [f64; 2],
    shape: Shape,
    /// 0, up to 1 while a button is held.
    press: f64,
    opacity: f64,
}

/// When and where a film hides what it shows, in its own pixels.
pub(super) type Mask = (Range<i64>, [f64; 4]);

/// Whether a mask covers this place in the picture `shown`: all of it, like what the mask paints.
fn masked(masks: &[Mask], shown: &Range<i64>, [x, y]: [f64; 2]) -> bool {
    masks.iter().any(|(span, [left, top, right, bottom])| {
        let across = (left.floor()..right.ceil()).contains(&x);
        let down = (top.floor()..bottom.ceil()).contains(&y);
        span.start < shown.end && span.end > shown.start && across && down
    })
}

/// Whether a mask covers this place in the picture that shows it at `at`.
pub(super) fn covered(masks: &[Mask], at: i64, place: [f64; 2]) -> bool {
    masked(masks, &(at - PICTURE..at + PICTURE), place)
}

/// The same for a button that goes down or up.
fn secret(masks: &[Mask], event: &Event) -> bool {
    point(event).is_some_and(|place| covered(masks, event.0, place))
}

/// A stretch covered at one speed.
struct Leg {
    span: Range<i64>,
    /// How far each point is from the first one, along the path.
    path: Vec<(f64, [f64; 2])>,
}

impl Leg {
    fn at(&self, at: i64) -> Option<[f64; 2]> {
        let share = (at - self.span.start) as f64 / (self.span.end - self.span.start) as f64;
        let far = self.path.last()?.0 * share;
        let next = self.path.partition_point(|(length, _)| *length <= far);
        let (from, a) = *self.path.get(next.checked_sub(1)?)?;
        let Some((to, b)) = self.path.get(next) else {
            return Some(a);
        };
        let share = (far - from) / (to - from);
        Some([0, 1].map(|n| a[n] + (b[n] - a[n]) * share))
    }
}

/// In the middle of its pixel.
pub(super) fn point(event: &Event) -> Option<[f64; 2]> {
    let (x, y, ..) = event.1?;
    Some([f64::from(x) + 0.5, f64::from(y) + 0.5])
}

/// A button went down or up here: the pointer is exactly there then.
fn pressing(event: &Event) -> bool {
    !matches!(event.1, None | Some((.., Motion::Move)))
}

/// The pointer over the pictures of one rendering, from its first to its last.
pub(crate) struct Shown<'a> {
    pointer: &'a Pointer,
    trail: Trail,
    /// What the film keeps around the pictures shown: nothing is taken from what it removes.
    kept: Range<i64>,
    masks: &'a [Mask],
    leg: Option<Leg>,
    /// Pixels of these pictures for one of the film: a preview can be smaller.
    ratio: f64,
    size: (u32, u32),
    /// How long before a picture its trail starts.
    shutter: i64,
    sprites: Vec<(Shape, Sprite)>,
}

impl<'a> Shown<'a> {
    /// `source` is the video beside the journal, whose pictures come here in `size` and are seen `fps` a second.
    pub fn open(
        source: &Path,
        pointer: &'a Pointer,
        masks: &'a [Mask],
        film: (u32, u32),
        size: (u32, u32),
        fps: u32,
    ) -> Result<Self, String> {
        let folder = source.parent().ok_or("missing project")?;
        Ok(Self {
            pointer,
            trail: Trail::open(folder)?,
            kept: 0..i64::MAX,
            masks,
            leg: None,
            ratio: f64::from(size.0) / f64::from(film.0),
            size,
            shutter: SECOND / i64::from(fps) * i64::from(pointer.look.blur) / 100,
            sprites: Vec::new(),
        })
    }

    /// The next pictures start at `at`, on the source clock, inside the passage `kept`.
    pub fn enter(&mut self, at: i64, kept: &Range<i64>) -> Result<(), String> {
        self.kept = kept.clone();
        self.leg = None;
        self.trail.seek(at - BACK)
    }

    /// The part of the passage around `at` where no mask comes or goes: a path is never mixed across.
    fn open_air(&self, at: i64) -> Range<i64> {
        let edges = || {
            self.masks
                .iter()
                .flat_map(|(span, _)| [span.start, span.end])
        };
        let start = edges().filter(|edge| *edge <= at).max();
        let end = edges().filter(|edge| *edge > at).min();
        start.map_or(self.kept.start, |start| start.max(self.kept.start))
            ..end.map_or(self.kept.end, |end| end.min(self.kept.end))
    }

    /// Whether it changes while this source range is shown.
    pub fn moves(&mut self, shown: &Range<i64>) -> Result<bool, String> {
        let look = &self.pointer.look;
        let ahead = look.ahead();
        self.trail.hold(shown.start, shown.end + ahead)?;
        // Between two moves of a steady stretch there is less than a rest.
        let steady = if look.steady { REST } else { 0 };
        let before = (look.reach() + steady).max(if look.hide { RETURN } else { 0 });
        let after = look.reach() + steady + self.shutter;
        let press = if look.press { RELEASE } else { 0 };
        let press = press.max(if look.wave { look.wave() } else { 0 });
        let mut events = self.trail.events.iter();
        Ok(events.any(|event| {
            let after = after.max(if pressing(event) { press } else { 0 });
            let fading = event.0 + IDLE..event.0 + IDLE + FADE;
            event.0 - before < shown.end && event.0 + after > shown.start
                || look.hide && fading.start < shown.end && fading.end > shown.start
        }))
    }

    /// Where it was at `at`, at one speed between the moments that count.
    fn steady(&mut self, at: i64) -> Option<[f64; 2]> {
        if let Some(leg) = self.leg.as_ref().filter(|leg| leg.span.contains(&at)) {
            return leg.at(at);
        }
        let events = &self.trail.events;
        let next = events.partition_point(|event| event.0 <= at);
        let last = next.checked_sub(1)?;
        let rests = |n: usize| {
            let after = events.get(n + 1).filter(|event| event.1.is_some());
            after.is_none_or(|event| event.0 - events[n].0 >= REST)
        };
        if rests(last) {
            return point(&events[last]);
        }
        let (stretch, open) = (at.div_euclid(STRETCH) * STRETCH, self.open_air(at));
        let low = stretch.max(open.start);
        let high = (stretch + STRETCH).min(open.end);
        let mut from = last;
        while from > 0
            && events[from].0 > low
            && !pressing(&events[from])
            && events[from - 1].1.is_some()
            && !rests(from - 1)
        {
            from -= 1;
        }
        let first = events[from].0.max(low);
        let (mut path, mut end) = (Vec::<(f64, [f64; 2])>::new(), high);
        for (n, event) in events.iter().enumerate().skip(from) {
            if n >= next && event.0 >= high {
                break;
            }
            let to = point(event)?;
            let (length, before) = path.last().copied().unwrap_or((0., to));
            let step = (to[0] - before[0]).hypot(to[1] - before[1]);
            if path.is_empty() || step > 0. {
                path.push((length + step, to));
            }
            if n >= next && (pressing(event) || rests(n)) {
                end = event.0;
                break;
            }
        }
        let span = first..end;
        self.leg = Some(Leg { span, path });
        self.leg.as_ref()?.at(at)
    }

    /// Where it was at `at`, before any smoothing.
    fn on(&mut self, at: i64) -> Option<[f64; 2]> {
        if self.pointer.look.steady {
            return self.steady(at);
        }
        let next = self.trail.events.partition_point(|event| event.0 <= at);
        point(self.trail.events.get(next.checked_sub(1)?)?)
    }

    /// Its average place around `at`, never looking past `from` or `to`.
    fn mean(&mut self, at: i64, from: Option<i64>, to: Option<i64>) -> Option<[f64; 2]> {
        let reach = self.pointer.look.reach() as f64;
        let (mut sum, mut weight) = ([0.; 2], 0.);
        for n in 0..SAMPLES {
            let side = f64::from(2 * n + 1 - SAMPLES) / f64::from(SAMPLES);
            let share = 1. - side.abs();
            let near = (at + (reach * side) as i64)
                .max(from.unwrap_or(i64::MIN))
                .min(to.unwrap_or(i64::MAX));
            let [x, y] = self.on(near)?;
            sum = [sum[0] + x * share, sum[1] + y * share];
            weight += share;
        }
        Some(sum.map(|n| n / weight))
    }

    /// Where it shows at `at`: exactly where it was at each click, at both ends of its path and of the passage.
    fn place(&mut self, at: i64) -> Option<[f64; 2]> {
        let reach = self.pointer.look.reach();
        if reach == 0 {
            return self.on(at);
        }
        let open = self.open_air(at);
        let mut from = Some(open.start).filter(|start| at - start <= reach);
        let mut to = Some(open.end - 1).filter(|end| end - at <= reach && *end > at);
        let events = &self.trail.events;
        let first = events.partition_point(|event| event.0 < at - reach);
        for (n, event) in events.iter().enumerate().skip(first) {
            let starts = n == 0 || events[n - 1].1.is_none();
            let exact = match event.1 {
                None => event.0 - 1,
                Some(_) if starts || pressing(event) => event.0,
                Some(_) => continue,
            };
            if exact > at + reach {
                break;
            }
            if exact <= at {
                from = from.max(Some(exact));
            } else {
                to = Some(to.map_or(exact, |to| to.min(exact)));
            }
        }
        let mut place = self.mean(at, from, to)?;
        // Each exact place pulls the average to it, more and more as it comes near, and none reaches the next one.
        let apart = from
            .zip(to)
            .map_or(reach, |(from, to)| to - from)
            .min(reach);
        for exact in [from, to].into_iter().flatten() {
            let near = (1. - (at - exact).abs() as f64 / apart as f64).max(0.);
            let pull = near * near * (3. - 2. * near);
            if pull > 0. {
                let (real, mean) = (self.on(exact)?, self.mean(exact, from, to)?);
                place = [0, 1].map(|n| place[n] + (real[n] - mean[n]) * pull);
            }
        }
        Some(place)
    }

    fn opacity(&self, at: i64) -> f64 {
        if !self.pointer.look.hide {
            return 1.;
        }
        let events = &self.trail.events;
        let next = events.partition_point(|event| event.0 <= at);
        let since = next.checked_sub(1).map_or(0, |last| at - events[last].0);
        let left = (since - IDLE) as f64 / FADE as f64;
        // Not for a move the film removes, nor when it leaves without one.
        let coming = events
            .get(next)
            .filter(|event| event.0 < self.kept.end && event.1.is_some());
        let back = coming.map_or(0., |event| 1. - (event.0 - at) as f64 / RETURN as f64);
        (1. - left).max(back).clamp(0., 1.)
    }

    fn state(&mut self, at: i64) -> Result<Option<State>, String> {
        self.trail.hold(at, at + self.pointer.look.ahead())?;
        let past = self.trail.events.iter().take_while(|event| event.0 <= at);
        let (mut place, mut down, mut up) = (None, None, None);
        for event in past {
            place = event.1;
            match event.1 {
                Some((.., Motion::Down(_))) => (down, up) = (Some(event.0), None),
                Some((.., Motion::Up(_))) => up = Some(event),
                None => down = None,
                _ => {}
            }
        }
        // Nothing is left of a press that ends before the passage or under a mask.
        if up.is_some_and(|up| up.0 < self.kept.start || secret(self.masks, up)) {
            down = None;
        }
        let ramp = |from: i64, length: i64| ((at - from) as f64 / length as f64).min(1.);
        let shown = self.opacity(at);
        let press = match (down.filter(|down| *down > at - BACK), up) {
            (None, _) => 0.,
            (Some(down), None) => ramp(down, PRESS),
            (Some(_), Some(up)) => 1. - ramp(up.0, RELEASE),
        };
        let Some(((.., shape, _), at)) = place.zip(self.place(at)) else {
            return Ok(None);
        };
        let held = press > 0.;
        Ok(Some(State {
            at,
            shape,
            press,
            opacity: if held { 1. } else { shown },
        }))
    }

    /// Over the picture `pixels`, in BGRA, before anything hides a part of it. `shown` is how long the source has it.
    pub fn over(&mut self, pixels: &mut [u8], at: i64, shown: &Range<i64>) -> Result<(), String> {
        let state = self.state(at)?;
        self.waves(pixels, at);
        let unit = self.unit();
        let ratio = self.ratio;
        let Some(State {
            at: [x, y],
            shape,
            press,
            opacity,
        }) = state
        else {
            return Ok(());
        };
        // Its edges and its halo would tell where it is around a mask.
        if masked(self.masks, shown, [x, y]) {
            return Ok(());
        }
        let look = &self.pointer.look;
        let press = if look.press { press } else { 0. };
        if look.halo {
            let radius = HALO * unit;
            let cover = |far: f64| (radius - far + 0.5).clamp(0., 1.) * 0.35 * opacity;
            tint(
                pixels,
                self.size,
                [x * ratio, y * ratio],
                radius,
                look.color,
                cover,
            );
        }
        let light = look.light;
        let places = self.trail(at, [x, y]);
        if !self.sprites.iter().any(|(known, _)| *known == shape) {
            let sprite = Sprite::new(shape, unit, light);
            self.sprites.push((shape, sprite));
        }
        let sprite = self.sprites.iter().find(|(known, _)| *known == shape);
        let (_, sprite) = sprite.ok_or("missing pointer")?;
        sprite.stamp(pixels, self.size, &places, 1. - PRESSED * press, opacity)
    }

    /// Pixels of these pictures for one of the pointer at 100 %.
    fn unit(&self) -> f64 {
        self.pointer.scale * self.ratio * f64::from(self.pointer.look.size) / 100.
    }

    /// Where it was since the shutter opened, close enough to each other to make one trail.
    fn trail(&mut self, at: i64, now: [f64; 2]) -> Vec<[f64; 2]> {
        let mut places = Vec::new();
        let open = self.shutter.min(at - self.open_air(at).start);
        if let Some(from) = (open > 0).then(|| self.place(at - open)).flatten() {
            let far = (now[0] - from[0]).hypot(now[1] - from[1]) * self.ratio;
            let count = ((far / 2.).ceil() as i64).min(TRAIL);
            for n in (1..=count).rev() {
                match self.place(at - open * n / count) {
                    Some(place) => places.push(place),
                    // It starts again where the pointer came back.
                    None => places.clear(),
                }
            }
        }
        places.push(now);
        // Windows tells a place every few milliseconds: it went straight from one to the next.
        let mut last = 0;
        for n in 1..places.len() {
            let ([ax, ay], [bx, by]) = (places[last], places[n]);
            if (ax, ay) != (bx, by) {
                for (k, place) in places[last..n].iter_mut().enumerate() {
                    let share = k as f64 / (n - last) as f64;
                    *place = [ax + (bx - ax) * share, ay + (by - ay) * share];
                }
                last = n;
            }
        }
        let ratio = self.ratio;
        places
            .into_iter()
            .map(|place| place.map(|n| n * ratio))
            .collect()
    }

    /// The clicks still spreading, wherever the pointer has gone. Not those the film removes or hides.
    fn waves(&self, pixels: &mut [u8], at: i64) {
        let look = &self.pointer.look;
        if !look.wave {
            return;
        }
        let unit = self.unit();
        let since = self.kept.start.max(at - look.wave() + 1);
        let clicks = self.trail.events.iter().filter(|event| {
            (since..=at).contains(&event.0) && matches!(event.1, Some((.., Motion::Down(_))))
        });
        // A hand makes far fewer, a forged journal could make a picture endless.
        for event in clicks.rev().take(WAVES) {
            let Some([x, y]) = point(event).filter(|_| !secret(self.masks, event)) else {
                continue;
            };
            let time = (at - event.0) as f64 / look.wave() as f64;
            let grown = if look.eased {
                1. - (1. - time).powi(3)
            } else {
                time
            };
            let radius = (WAVE[0] + (WAVE[1] - WAVE[0]) * grown) * unit;
            let half = RING * unit / 2.;
            let cover = |far: f64| (half - (far - radius).abs() + 0.5).clamp(0., 1.) * (1. - time);
            let center = [x * self.ratio, y * self.ratio];
            tint(pixels, self.size, center, radius + half, look.color, cover);
        }
    }
}

/// Lays a colour over a picture, as much as `cover` says at each distance from `center`.
pub(super) fn tint(
    picture: &mut [u8],
    (width, height): (u32, u32),
    center: [f64; 2],
    radius: f64,
    color: [u8; 3],
    cover: impl Fn(f64) -> f64,
) {
    let [red, green, blue] = color.map(f64::from);
    let side = |center: f64, limit: u32| {
        let to = (center + radius + 1.).ceil().clamp(0., f64::from(limit));
        (center - radius - 1.).floor().max(0.) as usize..to as usize
    };
    let columns = side(center[0], width);
    for row in side(center[1], height) {
        let line = row * width as usize;
        for column in columns.clone() {
            let far = (column as f64 + 0.5 - center[0]).hypot(row as f64 + 0.5 - center[1]);
            if let Some(pixel) = picture.as_chunks_mut::<4>().0.get_mut(line + column) {
                crate::marks::blend(&mut pixel[..3], [blue, green, red], cover(far));
            }
        }
    }
}

/// When a button goes down in what `range` of the edited film shows, outside every
/// passage without sound and every mask.
pub(crate) fn clicks(
    source: &Path,
    timeline: &crate::timeline::Timeline,
    silence: &[Range<i64>],
    masks: &[Mask],
    range: Range<i64>,
) -> Result<Vec<i64>, String> {
    let mut trail = Trail::open(source.parent().ok_or("missing project")?)?;
    let mut found = Vec::new();
    for segment in timeline.segments() {
        let first = segment.output.start.max(range.start);
        let last = segment.output.end.min(range.end);
        if first >= last || segment.muted {
            continue;
        }
        let (_, start) = trail.find(segment.source_of(first))?;
        trail.file.seek(SeekFrom::Start(start)).map_err(text)?;
        while let Some((event, _)) = Trail::row(&mut trail.file)? {
            if event.0 >= segment.source_of(last) {
                break;
            }
            let down = matches!(event.1, Some((.., Motion::Down(_))));
            let quiet = silence.iter().any(|span| span.contains(&event.0));
            if down && !quiet && !secret(masks, &event) {
                found.push(segment.output_of(event.0));
            }
        }
    }
    Ok(found)
}

/// One shape at its size, around the point that clicks.
struct Sprite {
    width: usize,
    /// Where that point is in it.
    hot: [f64; 2],
    /// A grey already multiplied by its opacity, and that opacity, 0 to 1.
    pixels: Vec<[f32; 2]>,
}

/// Around every shape, in pixels at 100 %, from the point that clicks: left, top, right, bottom.
const BOUNDS: [f64; 4] = [-11., -12., 15., 23.];
const EDGE: f64 = 1.2;

/// How far a point is from a segment thickened by `radius`; less than 0 inside.
fn capsule([x, y]: [f64; 2], [ax, ay]: [f64; 2], [bx, by]: [f64; 2], radius: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let along = ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy);
    let along = along.clamp(0., 1.);
    (x - ax - dx * along).hypot(y - ay - dy * along) - radius
}

/// The same from a polygon whose corners are rounded by `radius`.
fn polygon(p: [f64; 2], corners: &[[f64; 2]], radius: f64) -> f64 {
    let mut nearest = f64::MAX;
    let mut inside = false;
    for (n, a) in corners.iter().enumerate() {
        let b = &corners[(n + 1) % corners.len()];
        nearest = nearest.min(capsule(p, *a, *b, 0.));
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            inside = !inside;
        }
    }
    if inside {
        -nearest - radius
    } else {
        nearest - radius
    }
}

fn distance(shape: Shape, p: [f64; 2]) -> f64 {
    let lines: &[([f64; 2], [f64; 2], f64)] = match shape {
        Shape::Arrow => {
            let corners = [[0.6, 0.9], [0.6, 16.2], [4.9, 12.2], [11.4, 11.7]];
            return polygon(p, &corners, 0.6);
        }
        Shape::Hand => &[
            ([0., 1.8], [0., 12.], 1.8),
            ([3.6, 8.], [3.6, 13.], 1.8),
            ([7., 8.8], [7., 13.], 1.8),
            ([10., 10.2], [10., 14.], 1.5),
            ([2.6, 15.], [6.6, 15.], 4.8),
            ([-0.6, 15.4], [-4.2, 11.6], 1.6),
        ],
        Shape::Text => &[
            ([0., -8.], [0., 8.], 0.7),
            ([-2.4, -8.4], [2.4, -8.4], 0.7),
            ([-2.4, 8.4], [2.4, 8.4], 0.7),
        ],
        Shape::Cross => &[([-9., 0.], [9., 0.], 0.7), ([0., -9.], [0., 9.], 0.7)],
    };
    let far = lines
        .iter()
        .map(|(a, b, radius)| capsule(p, *a, *b, *radius));
    far.fold(f64::MAX, f64::min)
}

impl Sprite {
    fn new(shape: Shape, scale: f64, light: bool) -> Self {
        let (dark, bright) = if light { (1., 0.07) } else { (0.07, 1.) };
        let [left, top, right, bottom] = BOUNDS.map(|side| (side * scale).abs().ceil());
        let (width, height) = ((left + right) as usize, (top + bottom) as usize);
        let hot = [left, top];
        let place = |n: usize, hot: f64| (n as f64 + 0.5 - hot) / scale;
        let pixels = (0..width * height).map(|n| {
            let far = distance(shape, [place(n % width, hot[0]), place(n / width, hot[1])]);
            let cover = |edge: f64| (0.5 - (far - edge) * scale).clamp(0., 1.);
            // An edge around a body of the other tone: it shows over anything.
            let (body, whole) = (cover(0.), cover(EDGE));
            [((whole - body) * bright + body * dark) as f32, whole as f32]
        });
        Self {
            width,
            hot,
            pixels: pixels.collect(),
        }
    }

    /// Between the four pixels around a point, nothing outside.
    fn at(&self, x: f64, y: f64) -> [f32; 2] {
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = ((x - left) as f32, (y - top) as f32);
        let mut sum = [0.; 2];
        for (dx, dy, share) in [
            (0., 0., (1. - fx) * (1. - fy)),
            (1., 0., fx * (1. - fy)),
            (0., 1., (1. - fx) * fy),
            (1., 1., fx * fy),
        ] {
            let (x, y) = (left + dx, top + dy);
            if x < 0. || y < 0. || x >= self.width as f64 {
                continue;
            }
            if let Some(pixel) = self.pixels.get(y as usize * self.width + x as usize) {
                sum = [sum[0] + pixel[0] * share, sum[1] + pixel[1] * share];
            }
        }
        sum
    }

    /// Lays it on a picture, `shrink` times its size, with the point that clicks at each of `places`: the average of
    /// them all.
    fn stamp(
        &self,
        picture: &mut [u8],
        (width, height): (u32, u32),
        places: &[[f64; 2]],
        shrink: f64,
        opacity: f64,
    ) -> Result<(), String> {
        let tall = self.pixels.len() / self.width.max(1);
        let side = |axis: usize, length: usize, limit: u32| {
            let all = || places.iter().map(|place| place[axis]);
            let (low, high) = (
                all().fold(f64::MAX, f64::min),
                all().fold(f64::MIN, f64::max),
            );
            let hot = self.hot[axis];
            let from = (low - hot * shrink - 1.).floor().max(0.);
            let to = (high + (length as f64 - hot) * shrink + 1.).ceil();
            from as usize..to.clamp(0., f64::from(limit)) as usize
        };
        let part = opacity as f32 / places.len() as f32;
        let columns = side(0, self.width, width);
        for row in side(1, tall, height) {
            let start = row * width as usize;
            let line = picture
                .as_chunks_mut::<4>()
                .0
                .get_mut(start..start + width as usize)
                .ok_or("truncated source")?;
            for (column, pixel) in line
                .iter_mut()
                .enumerate()
                .take(columns.end)
                .skip(columns.start)
            {
                let (mut grey, mut share) = (0., 0.);
                for place in places {
                    let x = (column as f64 + 0.5 - place[0]) / shrink + self.hot[0] - 0.5;
                    let y = (row as f64 + 0.5 - place[1]) / shrink + self.hot[1] - 0.5;
                    let [tone, cover] = self.at(x, y);
                    (grey, share) = (grey + tone * part, share + cover * part);
                }
                if share > 0. {
                    for value in &mut pixel[..3] {
                        let under = f32::from(*value) * (1. - share);
                        *value = (under + grey * 255.).round() as u8;
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::gestures::Button::Left;
    use super::Motion::{Click, Down, Move, Up};
    use super::Shape::{Arrow, Hand};
    use super::*;
    use crate::video_project::tests::scratch;

    fn journal(folder: &Path, events: &[Event]) {
        let mut file = File::create_new(folder.join(NAME)).unwrap();
        for event in events {
            event.append(&mut file).unwrap();
        }
    }

    #[test]
    fn a_portion_finds_the_pointer_as_the_whole_film_does() {
        let folder = scratch("pointer-trail");
        // Rows of every length, a minute without any, an exit, and a button held across a long move.
        let mut events = vec![
            Event(0, Some((3, 4, Arrow, Move))),
            Event(60 * SECOND, Some((5, 6, Hand, Down(Left)))),
        ];
        for n in 1..4000 {
            let at = 60 * SECOND + n * SECOND / 100;
            events.push(Event(at, Some((n as u32, 7, Arrow, Move))));
        }
        let left = 100 * SECOND;
        events.push(Event(left, Some((1, 1, Arrow, Up(Left)))));
        events.push(Event(left, Some((1, 1, Arrow, Click(Left)))));
        events.push(Event(left + SECOND, None));
        events.push(Event(left + 2 * SECOND, Some((9, 9, Arrow, Move))));
        journal(&folder, &events);
        let (pointer, film) = (Pointer::new(1.), (4096, 100));
        let open = || Shown::open(&folder.join(SOURCE), &pointer, &[], film, film, 30).unwrap();
        let all = 0..i64::MAX;
        let mut whole = open();
        whole.enter(0, &all).unwrap();
        for n in 0..=1040 {
            let at = n * SECOND / 10;
            let state = whole.state(at).unwrap();
            let mut portion = open();
            portion.enter(at, &all).unwrap();
            assert_eq!(portion.state(at).unwrap(), state, "at {n}");
            let place = events.iter().rev().find(|event| event.0 <= at).unwrap().1;
            let place = place.map(|(x, y, ..)| [f64::from(x) + 0.5, f64::from(y) + 0.5]);
            assert_eq!(state.as_ref().map(|state| state.at), place, "at {n}");
            let held = |state: Option<State>| state.map(|state| state.press);
            match n {
                0..=600 | 900..=999 | 1002..=1009 | 1020.. => assert_eq!(held(state), Some(0.)),
                601..=899 => assert_eq!(held(state), Some(1.)),
                1010..=1019 => assert_eq!(state, None),
                _ => {}
            }
        }
        // A row is found from any of its bytes, first and last included.
        let mut trail = open().trail;
        let bytes = fs::read(folder.join(NAME)).unwrap();
        let (mut start, mut last) = (0, 0);
        for (n, row) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
            if n == 0 || events[n - 1].0 < events[n].0 {
                let before = if n == 0 { 0 } else { last };
                assert_eq!(trail.find(events[n].0).unwrap(), (before, start as u64));
            }
            last = start as u64;
            start += row.len();
        }
        assert_eq!(trail.find(i64::MAX).unwrap(), (last, start as u64));
        drop((whole, trail));
        fs::remove_dir_all(folder).unwrap();
    }

    /// Two seconds still, a fast and uneven move, a click at its end, a slower way back, a rest, then an exit.
    #[test]
    fn a_smooth_or_steady_pointer_still_clicks_where_it_did() {
        let folder = scratch("pointer-path");
        let (ms, mut events) = (SECOND / 1000, vec![Event(0, Some((100, 100, Arrow, Move)))]);
        let mut go = |at: i64, x: f64, y: f64, motion| {
            events.push(Event(at * ms, Some((x as u32, y as u32, Arrow, motion))));
        };
        for n in 1..=100 {
            // Slow, then fast.
            let share = (f64::from(n) / 100.).powi(3);
            go(
                2000 + i64::from(n),
                100. + 800. * share,
                100. + 400. * share,
                Move,
            );
        }
        go(2101, 900., 500., Down(Left));
        go(2180, 900., 500., Up(Left));
        go(2180, 900., 500., Click(Left));
        for n in 1..=400 {
            let turn = f64::from(n) / 400. * std::f64::consts::PI;
            go(
                2200 + i64::from(n),
                500. + 400. * turn.cos(),
                500. - 300. * turn.sin(),
                Move,
            );
        }
        go(8000, 110., 500., Move);
        events.push(Event(8500 * ms, None));
        journal(&folder, &events);
        let film = (1000, 600);
        let all = 0..9000 * ms;
        let open =
            |pointer| Shown::open(&folder.join(SOURCE), pointer, &[], film, film, 30).unwrap();
        let look = |steady, smoothing, hide| Pointer {
            look: Look {
                steady,
                smoothing,
                hide,
                ..Look::default()
            },
            ..Pointer::new(1.)
        };
        let far = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let looks = [
            look(false, 0, false),
            look(false, 100, false),
            look(true, 0, false),
            look(true, 60, true),
        ];
        for pointer in &looks {
            let tag = format!("{:?}", pointer.look);
            let mut whole = open(pointer);
            whole.enter(0, &all).unwrap();
            let mut states = Vec::new();
            for n in 0..900 {
                let at = n * 10 * ms;
                let state = whole.state(at).unwrap();
                if n % 7 == 0 {
                    let mut portion = open(pointer);
                    portion.enter(at, &all).unwrap();
                    assert_eq!(portion.state(at).unwrap(), state, "{tag} {n}");
                }
                assert_eq!(state.is_some(), n < 850, "{tag} {n}");
                states.extend(state);
            }
            whole.enter(0, &all).unwrap();
            for at in [2101, 2180] {
                let state = whole.state(at * ms).unwrap().unwrap();
                assert!(
                    far(state.at, [900.5, 500.5]) < 1e-9,
                    "{tag} {at}: {state:?}"
                );
                assert_eq!(state.opacity, 1.);
            }
            // Its fastest pictures, 10 ms apart, before the click.
            let step = |n: usize| far(states[n].at, states[n - 1].at);
            let fastest = (195..=210).map(step).fold(0., f64::max);
            match (pointer.look.steady, pointer.look.smoothing) {
                (false, 0) => assert!(fastest > 200., "{fastest}"),
                (true, 0) => {
                    // 900 pixels in 0.1 s, and the way back, each at one speed.
                    for n in (202..=210).chain(225..=258) {
                        let expected = if n < 220 { 89.4 } else { 26.4 };
                        assert!((step(n) - expected).abs() < 1., "{n}: {}", step(n));
                    }
                }
                _ => assert!(fastest < 150., "{tag} {fastest}"),
            }
            let faded: Vec<_> = [100, 199, 205, 400, 500, 790, 799, 800]
                .map(|n: usize| (states[n].opacity * 100.).round())
                .into();
            if pointer.look.hide {
                assert_eq!(faded, [100., 100., 100., 100., 0., 50., 95., 100.]);
                // It does not come back for a move that is cut.
                whole.enter(7000 * ms, &(3000 * ms..7950 * ms)).unwrap();
                assert_eq!(whole.state(7940 * ms).unwrap().unwrap().opacity, 0.);
            } else {
                assert_eq!(faded, [100.; 8]);
            }
            // A film that keeps only the way back shows nothing of what came before, nor of what comes after.
            let kept = 2300 * ms..2500 * ms;
            whole.enter(kept.start, &kept).unwrap();
            let ends = [2300, 2499].map(|at| {
                let raw = events
                    .iter()
                    .rev()
                    .find(|event| event.0 <= at * ms)
                    .unwrap();
                point(raw).unwrap()
            });
            for at in 2300..2500 {
                let [x, y] = whole.state(at * ms).unwrap().unwrap().at;
                assert!(
                    x <= ends[0][0] + 1. && x >= ends[1][0] - 1. && y < 290.,
                    "{tag} {at}: {x} {y}"
                );
                if at == 2300 {
                    assert!(far([x, y], ends[0]) < 1e-9, "{tag}");
                }
            }
        }
        // It moves for as long as something changes.
        let mut smooth = open(&looks[3]);
        for (start, end, moves) in [
            (1200, 1700, false),
            (1790, 1810, true),
            (2150, 2160, true),
            (4000, 4500, true),
            (6000, 7000, false),
            (7850, 7900, true),
        ] {
            smooth.enter(start * ms, &all).unwrap();
            assert_eq!(
                smooth.moves(&(start * ms..end * ms)).unwrap(),
                moves,
                "{start}"
            );
        }
        drop(smooth);
        fs::remove_dir_all(folder).unwrap();
    }

    /// Two clicks far apart, the first in a passage that can be cut, then a fast move and an exit.
    #[test]
    fn clicks_and_moves_leave_the_marks_asked_for_and_none_from_a_cut() {
        let folder = scratch("pointer-marks");
        let ms = SECOND / 1000;
        let here = |x, y, motion| Some((x, y, Arrow, motion));
        let mut events = vec![
            Event(0, here(50, 50, Move)),
            Event(1000 * ms, here(50, 50, Down(Left))),
            Event(1050 * ms, here(50, 50, Up(Left))),
            Event(1100 * ms, here(200, 100, Down(Left))),
            Event(1150 * ms, here(200, 100, Up(Left))),
        ];
        events.extend(
            (0..13).map(|n| Event((2000 + 8 * n) * ms, here(100 + 16 * n as u32, 150, Move))),
        );
        events.push(Event(2100 * ms, None));
        journal(&folder, &events);
        let film = (400, 200);
        let plain = Look {
            press: false,
            ..Look::default()
        };
        let draw = |look: &Look, at: i64, kept: Range<i64>, from: i64| {
            let pointer = Pointer {
                look: look.clone(),
                ..Pointer::new(1.)
            };
            let mut shown =
                Shown::open(&folder.join(SOURCE), &pointer, &[], film, film, 30).unwrap();
            shown
                .enter(from * ms, &(kept.start * ms..kept.end * ms))
                .unwrap();
            let mut picture = vec![0; 400 * 200 * 4];
            for at in (from..at).step_by(10).chain([at]) {
                picture.fill(0);
                shown
                    .over(&mut picture, at * ms, &(at * ms..at * ms + 1))
                    .unwrap();
            }
            picture
        };
        // Blue, green, red.
        let at = |picture: &[u8], x: usize, y: usize| {
            <[u8; 3]>::try_from(&picture[(y * 400 + x) * 4..][..3]).unwrap()
        };
        let all = 0..3000;
        let wave = Look {
            wave: true,
            color: [200, 100, 0],
            duration: 400,
            eased: false,
            ..plain.clone()
        };
        // Half way, each ring is half as strong and as large as its share of the time.
        let picture = draw(&wave, 1300, all.clone(), 1300);
        assert_eq!(at(&picture, 183, 100), [0, 50, 100]);
        assert_eq!(at(&picture, 200, 135), [0; 3]);
        assert_eq!(at(&picture, 50, 72), [0, 25, 50]);
        assert_eq!(picture, draw(&wave, 1300, all.clone(), 0));
        // The first click is removed: its ring too, not the other.
        let picture = draw(&wave, 1300, 1080..3000, 1300);
        assert_eq!(at(&picture, 50, 72), [0; 3]);
        assert_eq!(at(&picture, 183, 100), [0, 50, 100]);
        // Eased, it is already almost open; over, it leaves nothing.
        let eased = Look {
            eased: true,
            ..wave.clone()
        };
        let picture = draw(&eased, 1300, all.clone(), 1300);
        assert_eq!(at(&picture, 183, 100), [0; 3]);
        assert_eq!(at(&picture, 175, 100), [0, 50, 100]);
        let still = draw(&plain, 1500, all.clone(), 1500);
        assert_eq!(draw(&wave, 1500, all.clone(), 1500), still);
        // A film whose picture lasts redraws a wave to its end.
        for (look, moves) in [(&plain, false), (&wave, true)] {
            let pointer = Pointer {
                look: look.clone(),
                ..Pointer::new(1.)
            };
            let mut shown =
                Shown::open(&folder.join(SOURCE), &pointer, &[], film, film, 30).unwrap();
            shown.enter(1400 * ms, &(0..3000 * ms)).unwrap();
            assert_eq!(shown.moves(&(1400 * ms..1450 * ms)).unwrap(), moves);
        }

        let halo = Look {
            halo: true,
            color: [200, 100, 0],
            ..plain.clone()
        };
        let picture = draw(&halo, 1500, all.clone(), 1500);
        assert_eq!(at(&picture, 185, 100), [0, 35, 70]);
        assert_eq!(at(&picture, 200, 122), at(&still, 200, 122));
        let gone = draw(&halo, 2200, all.clone(), 2200);
        assert!(gone.iter().all(|value| *value == 0));

        // A trail as long as the move while the shutter is open, and none before what the film keeps.
        let blurred = Look {
            blur: 60,
            light: true,
            ..plain.clone()
        };
        let sharp = Look {
            light: true,
            ..plain
        };
        let left = |picture: &[u8]| {
            (0..400)
                .find(|x| (145..170).any(|y| at(picture, *x, y)[0] > 0))
                .unwrap()
        };
        let strongest = |picture: &[u8]| picture.iter().copied().max().unwrap();
        let (trail, one) = [&blurred, &sharp]
            .map(|look| draw(look, 2080, all.clone(), 2080))
            .into();
        assert!(left(&one) >= 257 && left(&trail).abs_diff(left(&one) - 48) <= 2);
        // Without a hole between two places Windows told.
        assert!((214..260).all(|x| at(&trail, x, 154)[0] > 0));
        assert!(strongest(&trail) < strongest(&one));
        assert_eq!(trail, draw(&blurred, 2080, all.clone(), 1900));
        assert_eq!(
            draw(&blurred, 2080, 2080..3000, 2080),
            draw(&sharp, 2080, 2080..3000, 2080)
        );
        assert_eq!(
            draw(&blurred, 1500, all.clone(), 1500),
            draw(&sharp, 1500, all, 1500)
        );
        fs::remove_dir_all(folder).unwrap();
    }

    /// The 23-second film whose click comes at 14 seconds, then with a faster passage around it.
    #[test]
    fn a_click_is_dated_at_the_speed_of_its_passage_and_a_muted_one_keeps_none() {
        use crate::timeline::{Speed, Timeline};
        let folder = scratch("pointer-speeds");
        let presses =
            [2, 6, 21, 25].map(|at| Event(at * SECOND, Some((50, 50, Arrow, Down(Left)))));
        journal(&folder, &presses);
        let source = folder.join(SOURCE);
        let speed = |span: Range<i64>, percent, muted| Speed {
            span: span.start * SECOND..span.end * SECOND,
            percent,
            muted,
            enter: 0,
            exit: 0,
        };
        let heard = |speeds: &[Speed], range: Range<i64>| {
            let cut = 5 * SECOND..12 * SECOND;
            let film = Timeline::new(30 * SECOND, std::slice::from_ref(&cut), speeds).unwrap();
            let range = range.start * SECOND / 2..range.end * SECOND / 2;
            clicks(&source, &film, &[], &[], range).unwrap()
        };
        assert_eq!(heard(&[], 0..46), [2, 14, 18].map(|at| at * SECOND));
        let fast = speed(20..24, 200, false);
        let half = [4, 27, 32].map(|at| at * SECOND / 2);
        assert_eq!(heard(std::slice::from_ref(&fast), 0..42), half);
        assert_eq!(heard(&[fast], 27..28), half[1..2]);
        let quiet = speed(20..24, 200, true);
        assert_eq!(heard(&[quiet], 0..42), [half[0], half[2]]);
        fs::remove_dir_all(folder).unwrap();
    }

    /// A click and a move under a mask, a press that ends just before a cut, a rest that ends with an exit.
    #[test]
    fn a_mask_a_cut_and_an_exit_leave_no_trace_of_what_they_hide() {
        let folder = scratch("pointer-hidden");
        let ms = SECOND / 1000;
        let here = |x, y, motion| Some((x, y, Arrow, motion));
        let mut events = vec![
            Event(0, here(20, 20, Move)),
            Event(500 * ms, here(300, 100, Move)),
            Event(900 * ms, here(300, 100, Down(Left))),
            Event(950 * ms, here(300, 100, Up(Left))),
        ];
        // Out of the mask in 100 ms, the last half once it is over.
        events.extend(
            (1..=10).map(|n| Event((990 + n * 2) * ms, here(300 - 20 * n as u32, 100, Move))),
        );
        events.push(Event(8000 * ms, None));
        // One click more than a picture shows: a forged journal could hold any number.
        events.push(Event(9000 * ms, here(50, 100, Down(Left))));
        events.extend((0..32).map(|_| Event(9001 * ms, here(200, 100, Down(Left)))));
        journal(&folder, &events);
        fn open<'a>(folder: &Path, pointer: &'a Pointer, masks: &'a [Mask]) -> Shown<'a> {
            let film = (400, 200);
            Shown::open(&folder.join(SOURCE), pointer, masks, film, film, 30).unwrap()
        }
        let masks = [(500 * ms..1000 * ms, [250., 50., 350., 150.])];
        let pointer = |look| Pointer {
            look,
            ..Pointer::new(1.)
        };
        let marks = pointer(Look {
            wave: true,
            halo: true,
            duration: 2000,
            ..Look::default()
        });
        let all = 0..10_000 * ms;
        let draw = |shown: &mut Shown, at: i64| {
            let mut picture = vec![0; 400 * 200 * 4];
            shown.enter(at * ms, &all).unwrap();
            shown
                .over(&mut picture, at * ms, &(at * ms..at * ms + 1))
                .unwrap();
            picture
        };
        let bare = |picture: &[u8], from: usize| {
            let pixels = picture.as_chunks::<4>().0.iter().enumerate();
            pixels
                .clone()
                .all(|(n, pixel)| n % 400 < from || *pixel == [0; 4])
        };
        // Neither the pointer nor its click, under the mask or once it is over.
        assert!(bare(&draw(&mut open(&folder, &marks, &masks), 940), 0));
        assert!(bare(&draw(&mut open(&folder, &marks, &masks), 1500), 130));
        assert!(!bare(&draw(&mut open(&folder, &marks, &[]), 1500), 130));
        // The picture a mask starts or ends in is hidden like the others.
        let whole = [(500 * ms..1000 * ms, [0., 0., 400., 200.])];
        for (at, picture) in [(498, 490..510), (1005, 995..1015)] {
            let mut shown = open(&folder, &marks, &whole);
            shown.enter(at * ms, &all).unwrap();
            let mut pixels = vec![0; 400 * 200 * 4];
            let picture = picture.start * ms..picture.end * ms;
            shown.over(&mut pixels, at * ms, &picture).unwrap();
            assert!(bare(&pixels, 0), "{at}");
        }
        // What is averaged or replayed at one speed starts again at its real place.
        for (steady, smoothing) in [(false, 100), (true, 0), (true, 100)] {
            let path = pointer(Look {
                steady,
                smoothing,
                ..Look::default()
            });
            let mut shown = open(&folder, &path, &masks);
            shown.enter(1000 * ms, &all).unwrap();
            let State { at, press, .. } = shown.state(1000 * ms).unwrap().unwrap();
            assert_eq!((at, press), ([200.5, 100.5], 0.), "{steady} {smoothing}");
        }

        // A press over before the passage does not end in it.
        let plain = pointer(Look::default());
        let mut shown = open(&folder, &plain, &[]);
        for (start, press) in [(960, 0.), (940, 0.9)] {
            shown.enter(960 * ms, &(start * ms..2000 * ms)).unwrap();
            let state = shown.state(965 * ms).unwrap().unwrap();
            assert!((state.press - press).abs() < 1e-9, "{start}: {state:?}");
        }

        // Out of sight, it does not come back to leave.
        let hidden = pointer(Look {
            hide: true,
            ..Look::default()
        });
        drop(shown);
        let mut shown = open(&folder, &hidden, &[]);
        shown.enter(7000 * ms, &all).unwrap();
        assert_eq!(shown.state(7990 * ms).unwrap().unwrap().opacity, 0.);

        let crowded = draw(&mut open(&folder, &marks, &[]), 9100);
        assert!(!bare(&crowded, 130));
        let left = crowded.as_chunks::<4>().0.iter().enumerate();
        assert!(left
            .into_iter()
            .all(|(n, pixel)| n % 400 > 130 || *pixel == [0; 4]));
        drop(shown);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_point_that_clicks_stays_in_place_at_every_scale_and_shape() {
        let size = (200_u32, 200_u32);
        for shape in [Arrow, Hand, Shape::Text, Shape::Cross] {
            for (scale, shrink) in [(1., 1.), (2.5, 1.), (2.5, 1. - PRESSED), (0.5, 1.)] {
                let mut picture = vec![120; 200 * 200 * 4];
                let sprite = Sprite::new(shape, scale, false);
                sprite
                    .stamp(&mut picture, size, &[[100.5, 90.5]], shrink, 1.)
                    .unwrap();
                let changed = |x: usize, y: usize| picture[(y * 200 + x) * 4] != 120;
                assert!(changed(100, 90), "{shape:?} {scale}");
                let rows: Vec<_> = (0..200)
                    .filter(|y| (0..200).any(|x| changed(x, *y)))
                    .collect();
                let [_, top, _, bottom] = BOUNDS.map(|side| side * scale * shrink + 90.5);
                assert!(
                    rows[0] as f64 + 1. >= top.floor() && *rows.last().unwrap() as f64 <= bottom
                );
                if matches!(shape, Arrow | Hand) {
                    // Nothing but its edge above the point.
                    assert!(
                        rows[0] as f64 >= 90.5 - (EDGE + 1.) * scale - 1.,
                        "{shape:?}"
                    );
                }
                // The opacity byte of the source is left alone.
                assert!(picture.iter().skip(3).step_by(4).all(|a| *a == 120));
            }
        }
        // Half outside, or all of it, is clipped.
        let sprite = Sprite::new(Arrow, 3., false);
        for place in [[-400., 5.], [0., 0.], [199.9, 199.9], [900., 900.]] {
            let mut picture = vec![0; 200 * 200 * 4];
            sprite.stamp(&mut picture, size, &[place], 1., 1.).unwrap();
        }
    }
}
