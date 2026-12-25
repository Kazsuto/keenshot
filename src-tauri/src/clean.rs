//! A voice made cleaner as it plays: the steady noise around it goes down, and its level comes to the usual one. A
//! project only keeps what was measured, so the sound itself never changes. Each instant depends on the 64 ms around
//! it and nothing else: a portion is the same as in the whole film.

use crate::media::RATE;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;

/// The samples of one spectrum, ...
const SIZE: usize = 2048;
/// ... and how far the next one starts.
const HOP: usize = SIZE / 4;
/// How many spectrums before and after one tell its noise from its voice: alone, it would whistle.
const AROUND: usize = 2;
/// How many samples on each side of an instant count in it.
pub(crate) const MARGIN: usize = SIZE + AROUND * HOP;
/// What is louder than the noise by this much is kept, in power.
const OVER: f32 = 2.2;
/// What is left of the noise: 18 dB less. With nothing at all, the background would come and go with the voice.
const LEFT: f32 = 0.125;
/// The loudest a noise is stored, in tenths of a decibel over one unit of a spectrum.
const LOUDEST: i16 = 2000;
/// Between its quiet and its loud moments, in tenths of a decibel over all its bands, a sound with less than this has no
/// pause where its noise is alone.
const APART: i16 = 45;
/// How much a steady noise changes from one moment to another. The end of a word goes through many levels.
const STEADY: i16 = 30;
/// A noise under this, in decibels of full scale, is not heard.
const FAINT: f64 = -70.;
/// The usual level of a voice, in LUFS (ITU-R BS.1770).
const LEVEL: f64 = -16.;
/// The most a voice is raised or lowered, in percent.
const GAIN: std::ops::RangeInclusive<u16> = 10..=1000;

/// What was measured in a voice, and what the film does with it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Clean {
    /// The noise in each band, in tenths of a decibel. Empty when there is none to take down.
    pub noise: Vec<i16>,
    pub reduce: bool,
    /// What brings it to the usual level.
    pub percent: u16,
    pub level: bool,
}

impl Clean {
    pub(crate) fn valid(&self) -> bool {
        (self.noise.is_empty() && !self.reduce || self.noise.len() == bands().len())
            && self.noise.iter().all(|band| (0..=LOUDEST).contains(band))
            && GAIN.contains(&self.percent)
    }

    pub(crate) fn gain(&self) -> f32 {
        if self.level {
            f32::from(self.percent) / 100.
        } else {
            1.
        }
    }
}

/// The lines of a spectrum that share one level: each its own for a hum, wider and wider above.
fn bands() -> Vec<Range<usize>> {
    let mut bands = Vec::new();
    let mut at = 0;
    while at <= SIZE / 2 {
        let end = (at + (at / 16).max(1)).min(SIZE / 2 + 1);
        bands.push(at..end);
        at = end;
    }
    bands
}

type Complex = [f32; 2];

/// Left and right go through it together, as the two parts of a complex number.
struct Spectrum {
    window: Vec<f32>,
    turns: Vec<Complex>,
}

impl Spectrum {
    fn new() -> Self {
        let turn = |n: usize| std::f64::consts::TAU * n as f64 / SIZE as f64;
        Self {
            // Its square, four times over, always adds up to 2.
            window: (0..SIZE)
                .map(|n| (0.5 - 0.5 * turn(n).cos()).sqrt() as f32)
                .collect(),
            turns: (0..SIZE / 2)
                .map(|n| [turn(n).cos() as f32, -turn(n).sin() as f32])
                .collect(),
        }
    }

    fn turn(&self, all: &mut [Complex]) {
        let shift = usize::BITS - SIZE.trailing_zeros();
        for at in 0..SIZE {
            let other = at.reverse_bits() >> shift;
            if at < other {
                all.swap(at, other);
            }
        }
        let mut half = 1;
        while half < SIZE {
            let step = SIZE / 2 / half;
            for pair in all.chunks_exact_mut(2 * half) {
                let (low, high) = pair.split_at_mut(half);
                for (n, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let [x, y] = self.turns[n * step];
                    let far = [b[0] * x - b[1] * y, b[0] * y + b[1] * x];
                    *b = [a[0] - far[0], a[1] - far[1]];
                    *a = [a[0] + far[0], a[1] + far[1]];
                }
            }
            half *= 2;
        }
    }

    /// Of the samples from `start` on, silent where `sample` has none.
    fn of(&self, sample: impl Fn(usize) -> Complex) -> Vec<Complex> {
        let shaped = self.window.iter().enumerate();
        let mut all: Vec<_> = shaped
            .map(|(n, share)| sample(n).map(|side| side * share))
            .collect();
        self.turn(&mut all);
        all
    }

    /// How strong each line is, both sides together.
    fn power(all: &[Complex]) -> Vec<f32> {
        let square = |n: usize| all[n % SIZE].iter().map(|x| x * x).sum::<f32>();
        (0..=SIZE / 2)
            .map(|n| (square(n) + square(SIZE - n)) / 2.)
            .collect()
    }
}

/// One spectrum of a passage: what it holds, how strong its lines are, and its samples without the noise, once asked.
struct Slice {
    heard: Vec<Complex>,
    power: Vec<f32>,
    made: Vec<Complex>,
}

/// Takes the noise down in one passage of a voice.
pub(crate) struct Reducer {
    spectrum: Spectrum,
    noise: Vec<f32>,
    /// The slices of the last part, from this one on: a film asks for a picture's sound at a time, shorter than one.
    known: RefCell<(usize, VecDeque<Slice>)>,
}

impl Reducer {
    /// Nothing when this voice keeps its noise.
    pub fn new(clean: &Clean) -> Option<Self> {
        let mut noise = vec![0.; SIZE / 2 + 1];
        for (band, level) in bands().into_iter().zip(&clean.noise) {
            noise[band].fill(10_f32.powf(f32::from(*level) / 100.));
        }
        (clean.reduce && !clean.noise.is_empty()).then(|| Self {
            spectrum: Spectrum::new(),
            noise,
            known: RefCell::default(),
        })
    }

    /// The samples `want` of its passage, always the same one, interleaved stereo. `pcm` starts at its sample `from` and holds `MARGIN` more on
    /// each side: what it lacks is taken as outside of the passage, silent.
    pub fn reduce(&self, pcm: &[f32], from: usize, want: Range<usize>) -> Vec<f32> {
        let mut out = vec![0.; 2 * want.len()];
        if want.is_empty() {
            return out;
        }
        let pairs = pcm.as_chunks::<2>().0;
        // Spectrum `n` ends with the samples from `n * HOP` to the next one.
        let place = |n: usize| (n + 1) * HOP;
        let (first, last) = (want.start / HOP, (want.end - 1) / HOP + SIZE / HOP - 1);
        let base = first.saturating_sub(AROUND);
        let mut known = self.known.borrow_mut();
        let (start, slices) = &mut *known;
        let old = base.checked_sub(*start).unwrap_or(usize::MAX);
        slices.drain(..old.min(slices.len()));
        *start = base;
        for n in base + slices.len()..=last + AROUND {
            let heard = self.spectrum.of(|at| {
                let at = (place(n) + at).checked_sub(SIZE + from);
                at.and_then(|at| pairs.get(at)).copied().unwrap_or_default()
            });
            slices.push_back(Slice {
                power: Spectrum::power(&heard),
                heard,
                made: Vec::new(),
            });
        }
        for n in first..=last {
            if slices[n - base].made.is_empty() {
                slices[n - base].made = self.quiet(slices, n - base);
            }
            let made = &slices[n - base].made;
            for (at, (value, share)) in made.iter().zip(&self.spectrum.window).enumerate() {
                let Some(at) = (place(n) + at).checked_sub(SIZE + want.start) else {
                    continue;
                };
                if let Some(pair) = out.as_chunks_mut::<2>().0.get_mut(at) {
                    let share = share / (2 * SIZE) as f32;
                    pair[0] += value[1] * share;
                    pair[1] += value[0] * share;
                }
            }
        }
        out
    }

    /// The samples of a slice without the noise, both sides exchanged.
    fn quiet(&self, slices: &VecDeque<Slice>, at: usize) -> Vec<Complex> {
        let near = slices.range(at.saturating_sub(AROUND)..=at + AROUND);
        let mut heard = vec![0.; SIZE / 2 + 1];
        for slice in near {
            for (sum, power) in heard.iter_mut().zip(&slice.power) {
                *sum += power;
            }
        }
        let share = |line: usize| {
            let lines = line.saturating_sub(AROUND)..=(line + AROUND).min(SIZE / 2);
            let count = lines.clone().count() * (2 * AROUND + 1);
            let mean = heard[lines].iter().sum::<f32>() / count as f32;
            let kept = 1. - OVER * self.noise[line] / mean.max(f32::MIN_POSITIVE);
            kept.max(LEFT * LEFT).sqrt()
        };
        let mut all = slices[at].heard.clone();
        for line in 0..=SIZE / 2 {
            let share = share(line);
            all[line] = all[line].map(|x| x * share);
            if line > 0 && line < SIZE / 2 {
                all[SIZE - line] = all[SIZE - line].map(|x| x * share);
            }
        }
        // The way back is the same one with both parts exchanged.
        all.iter_mut().for_each(|x| x.swap(0, 1));
        self.spectrum.turn(&mut all);
        all
    }
}

/// What the ear counts of a sound (ITU-R BS.1770), on one side.
#[derive(Clone, Copy, Default)]
struct Ear([[f64; 2]; 2]);

impl Ear {
    fn hear(&mut self, sample: f64) -> f64 {
        // At 48 kHz: the head, then what is too low to be heard.
        const STAGES: [([f64; 3], [f64; 2]); 2] = [
            (
                [1.53512485958697, -2.69169618940638, 1.19839281085285],
                [-1.69065929318241, 0.73248077421585],
            ),
            ([1., -2., 1.], [-1.99004745483398, 0.99007225036621]),
        ];
        let mut value = sample;
        for (held, (b, a)) in self.0.iter_mut().zip(STAGES) {
            let new = b[0] * value + held[0];
            *held = [
                b[1] * value - a[0] * new + held[1],
                b[2] * value - a[1] * new,
            ];
            value = new;
        }
        value
    }
}

fn decibels(power: f64) -> f64 {
    10. * power.max(1e-20).log10()
}

/// Listens to a whole voice, a part at a time.
pub(crate) struct Meter {
    spectrum: Spectrum,
    bands: Vec<Range<usize>>,
    /// Not in a spectrum yet.
    held: Vec<Complex>,
    /// The bands of each spectrum that is not silent, one after the other: 18 MB per hour.
    levels: Vec<i16>,
    ears: [Ear; 2],
    /// For each tenth of a second, its strength for the ear and its highest sample.
    tenths: Vec<(f64, f32)>,
    count: usize,
}

impl Meter {
    pub fn new() -> Self {
        Self {
            spectrum: Spectrum::new(),
            bands: bands(),
            held: Vec::new(),
            levels: Vec::new(),
            ears: Default::default(),
            tenths: Vec::new(),
            count: 0,
        }
    }

    pub fn hear(&mut self, pcm: &[f32]) {
        const TENTH: usize = RATE as usize / 10;
        for pair in pcm.as_chunks::<2>().0 {
            if self.count.is_multiple_of(TENTH) {
                self.tenths.push((0., 0.));
            }
            self.count += 1;
            let mut strength = 0.;
            for (ear, sample) in self.ears.iter_mut().zip(pair) {
                strength += ear.hear(f64::from(*sample) / 32768.).powi(2);
            }
            if let Some(tenth) = self.tenths.last_mut() {
                tenth.0 += strength / TENTH as f64;
                tenth.1 = tenth.1.max(pair[0].abs()).max(pair[1].abs());
            }
            self.held.push(*pair);
            if self.held.len() < SIZE {
                continue;
            }
            // A passage without any sound says nothing of the noise.
            if self
                .held
                .iter()
                .any(|pair| pair[0].abs().max(pair[1].abs()) >= 1.)
            {
                let power = Spectrum::power(&self.spectrum.of(|at| self.held[at]));
                self.levels.extend(self.bands.iter().map(|band| {
                    let mean = power[band.clone()].iter().sum::<f32>() / band.len() as f32;
                    (decibels(mean.into()) * 10.).clamp(0., LOUDEST.into()) as i16
                }));
            }
            self.held.clear();
        }
    }

    /// The noise that is there even when nobody speaks, or nothing.
    fn noise(&self) -> Vec<i16> {
        let count = self.bands.len();
        let mean = |levels: &[i16]| {
            (levels.iter().map(|level| i64::from(*level)).sum::<i64>() / count as i64) as i16
        };
        let all = self.levels.chunks_exact(count);
        let means: Vec<_> = all.clone().map(mean).collect();
        let mut sorted = means.clone();
        sorted.sort_unstable();
        let Some(quiet) = sorted.get(sorted.len() / 10).copied() else {
            return Vec::new();
        };
        let lowest = sorted[sorted.len() / 25];
        if sorted[sorted.len() * 9 / 10] - quiet < APART || quiet - lowest > STEADY {
            return Vec::new();
        }
        let quiet: Vec<_> = all
            .zip(&means)
            .filter(|(_, mean)| **mean <= quiet + STEADY)
            .map(|(levels, _)| levels)
            .collect();
        let noise = (0..count).map(|band| {
            let power = |levels: &&[i16]| 10_f64.powf(f64::from(levels[band]) / 100.);
            quiet.iter().map(power).sum::<f64>() / quiet.len() as f64
        });
        let noise: Vec<_> = noise.collect();
        let lines = noise.iter().zip(&self.bands);
        let whole: f64 = lines.map(|(power, band)| power * band.len() as f64).sum();
        // Each line counts twice, for a window that keeps half of the sound, on two sides.
        let strength = 2. * whole / (SIZE * SIZE / 2) as f64 / 2. / 32768_f64.powi(2);
        if decibels(strength) < FAINT {
            return Vec::new();
        }
        let stored = |power: &f64| (decibels(*power) * 10.).round() as i16;
        noise
            .iter()
            .map(|power| stored(power).clamp(0, LOUDEST))
            .collect()
    }

    /// What brings the voice to the usual level, in percent. Nothing when nothing is heard.
    fn percent(&self) -> Option<u16> {
        // Over 400 ms, at each tenth of a second. What is far under the rest is a pause.
        let loud = |power: f64| decibels(power) - 0.691;
        let blocks = || {
            self.tenths.windows(4).filter_map(|four| {
                let power = four.iter().map(|(power, _)| power).sum::<f64>() / 4.;
                let peak = four.iter().map(|(_, peak)| *peak).fold(0., f32::max);
                (loud(power) > -70.).then_some((power, peak))
            })
        };
        let mean = |powers: &[f64]| powers.iter().sum::<f64>() / powers.len().max(1) as f64;
        let all: Vec<_> = blocks().map(|(power, _)| power).collect();
        let least = loud(mean(&all)) - 10.;
        let spoken: Vec<_> = blocks().filter(|(power, _)| loud(*power) > least).collect();
        let powers: Vec<_> = spoken.iter().map(|(power, _)| *power).collect();
        let mut peaks: Vec<_> = spoken.iter().map(|(_, peak)| *peak).collect();
        peaks.sort_unstable_by(f32::total_cmp);
        // One knock on the desk must not keep a whole voice low: it is limited with the film, as any sound.
        let peak = f64::from(*peaks.get(peaks.len().saturating_sub(1) * 9 / 10)?);
        let wanted = 10_f64.powf((LEVEL - loud(mean(&powers))) / 20.);
        let room = 0.9 * 32768. / peak.max(1.);
        let gain = if wanted > 1. {
            wanted.min(room).max(1.)
        } else {
            wanted
        };
        let percent = (gain * 100.).round();
        Some((percent as u16).clamp(*GAIN.start(), *GAIN.end()))
    }

    /// What to do for this voice, all of it at once. Nothing when there is no voice.
    pub fn finish(self) -> Option<Clean> {
        let (noise, percent) = (self.noise(), self.percent()?);
        // Less than half a decibel is not heard.
        let near = (95..=105).contains(&percent);
        Some(Clean {
            reduce: !noise.is_empty(),
            noise,
            percent: if near { 100 } else { percent },
            level: !near,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::tests::tone_strength;

    const SECOND: usize = RATE as usize;

    /// Hiss over a hum, and a voice one second out of two when `loud`.
    fn take(seconds: usize, hiss: f32, loud: f32) -> Vec<f32> {
        let mut seed = 1_u32;
        let wave = |n: usize, hertz: f64| {
            (n as f64 * hertz * std::f64::consts::TAU / f64::from(RATE)).sin() as f32
        };
        let sample = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = ((seed >> 16) as f32 / 65_536. - 0.5) * 2.;
            let voice = if (n / SECOND).is_multiple_of(2) {
                0.
            } else {
                loud
            };
            let hum = hiss * wave(n, 100.);
            [noise * hiss + hum + voice * (wave(n, 440.) + wave(n, 1320.)) / 2.; 2]
        };
        (0..seconds * SECOND).flat_map(sample).collect()
    }

    fn measured(pcm: &[f32]) -> Option<Clean> {
        let mut meter = Meter::new();
        pcm.chunks(9600).for_each(|part| meter.hear(part));
        meter.finish()
    }

    fn strength(pcm: &[f32]) -> f64 {
        let sum: f64 = pcm.iter().map(|x| f64::from(*x).powi(2)).sum();
        (sum / pcm.len() as f64).sqrt()
    }

    /// From one moment to another, in tenths of a second.
    fn part(pcm: &[f32], from: usize, to: usize) -> &[f32] {
        &pcm[from * SECOND / 5..to * SECOND / 5]
    }

    #[test]
    fn the_noise_goes_down_and_the_voice_stays() {
        let pcm = take(8, 300., 8000.);
        let clean = measured(&pcm).unwrap();
        assert!(clean.valid() && clean.reduce, "{clean:?}");
        let whole = 0..pcm.len() / 2;
        let out = Reducer::new(&clean).unwrap().reduce(&pcm, 0, whole);
        // Between two words, all of it by about 18 dB: neither the hum nor a whistle is left.
        let left = strength(part(&out, 42, 48)) / strength(part(&pcm, 42, 48));
        assert!((0.1..0.16).contains(&left), "{left}");
        let tone = |pcm: &[f32], hertz| {
            let whole: Vec<_> = part(pcm, 32, 38).iter().map(|x| *x as i16).collect();
            tone_strength(&whole, hertz)
        };
        for hertz in [440., 1320.] {
            let kept = tone(&out, hertz) / tone(&pcm, hertz);
            assert!((0.97..1.03).contains(&kept), "{hertz}: {kept}");
        }
        // Left as it was, a sound comes out as it went in.
        let open = Clean {
            noise: vec![0; clean.noise.len()],
            ..clean
        };
        let same = Reducer::new(&open).unwrap().reduce(&pcm, 0, 0..SECOND);
        assert!(same.iter().zip(&pcm).all(|(a, b)| (a - b).abs() < 1.));
    }

    #[test]
    fn a_portion_is_the_same_as_in_the_whole_and_nothing_outside_counts() {
        let pcm = take(3, 300., 8000.);
        let clean = measured(&pcm).unwrap();
        let reducer = Reducer::new(&clean).unwrap();
        let whole = reducer.reduce(&pcm, 0, 0..pcm.len() / 2);
        for want in [
            0..1,
            1..777,
            SECOND - 5..SECOND + 4800,
            3 * SECOND - 9..3 * SECOND,
        ] {
            let from = want.start.saturating_sub(MARGIN);
            let to = (want.end + MARGIN).min(3 * SECOND);
            let part = reducer.reduce(&pcm[2 * from..2 * to], from, want.clone());
            assert_eq!(part, whole[2 * want.start..2 * want.end], "{want:?}");
        }
    }

    #[test]
    fn only_a_steady_noise_under_a_voice_is_taken_down() {
        // A noise alone, a sound that never stops, one nobody hears, one of nothing.
        assert!(!measured(&take(6, 300., 0.)).unwrap().reduce);
        assert!(!measured(&take(6, 1., 8000.)).unwrap().reduce);
        // Words that die away in a silence: the end of each one is not a noise.
        let faded = take(8, 0., 8000.).into_iter().enumerate();
        let faded: Vec<_> = faded
            .map(|(n, x)| {
                x * (-((n / 2 % (2 * SECOND)) as f32 - SECOND as f32) / 4000.)
                    .exp()
                    .min(1.)
            })
            .collect();
        assert!(!measured(&faded).unwrap().reduce);
        assert_eq!(measured(&vec![0.; 4 * SECOND]), None);
        assert_eq!(measured(&[]), None);
        assert_eq!(measured(&[5000.; 200]), None);
        let forged = |noise: Vec<i16>, reduce, percent| {
            let clean = Clean {
                noise,
                reduce,
                percent,
                level: true,
            };
            clean.valid()
        };
        let count = bands().len();
        assert!(forged(vec![2000; count], true, 1000) && forged(vec![], false, 10));
        assert!(!forged(vec![], true, 100) && !forged(vec![5; count - 1], false, 100));
        assert!(!forged(vec![5; count + 1], true, 100) && !forged(vec![2001; count], true, 100));
        assert!(!forged(vec![-1; count], true, 100));
        assert!(!forged(vec![], false, 0) && !forged(vec![], false, 1001));
    }

    #[test]
    fn a_voice_comes_to_the_usual_level_without_being_crushed() {
        // 1 kHz on both sides at -23 dB of full scale is -23 LUFS + 3 for the second side.
        let tone = |peak: f64| -> Vec<f32> {
            let at = |n: usize| (n as f64 * 1000. * std::f64::consts::TAU / f64::from(RATE)).sin();
            (0..4 * SECOND)
                .flat_map(|n| [(at(n) * peak) as f32; 2])
                .collect()
        };
        let peak = |decibels: f64| 32768. * 10_f64.powf(decibels / 20.);
        let percent = |pcm: &[f32]| measured(pcm).unwrap().percent;
        // Within a tenth of a decibel of what the standard asks: 7 dB more, then 4 less.
        assert!((221..=227).contains(&percent(&tone(peak(-23.)))));
        assert!((62..=65).contains(&percent(&tone(peak(-12.)))));
        // Already there, it is left alone. Too faint, it stops at 20 dB.
        assert_eq!(percent(&tone(peak(-16.))), 100);
        assert_eq!(percent(&tone(peak(-50.))), 1000);
        // One knock doesn't keep it low. A sharp sound all along does.
        let mut knocked = tone(peak(-30.));
        knocked[SECOND..SECOND + 40].fill(30_000.);
        assert!(percent(&knocked) > 450);
        for at in (0..knocked.len()).step_by(SECOND / 10) {
            knocked[at] = 16_384.;
        }
        assert!(percent(&knocked) <= 180);
    }
}
