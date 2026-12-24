//! Sound played faster or slower at its own pitch: short pieces of it follow one another, nearer or farther apart in
//! the source than in the film, each one moved a little to where its wave continues the one before (WSOLA).

use std::collections::VecDeque;

/// All in samples at `media::RATE`: 40 ms of film from each place of the source, ...
const PIECE: usize = 1920;
/// ... mixed over 10 ms with what followed the piece before, ...
const FADE: usize = 480;
/// ... and moved by 15 ms at most, over a period of the deepest voices in all.
const REACH: usize = 720;
/// Each piece depends on the one before. Every 4 s one doesn't, so a portion late in a long passage is the same as in
/// the export without all that comes before it. When faster, that is every 4 s of the source it has to read.
const CHAIN: usize = 100;
/// How far before its place a piece can start: near the end of the passage they are held back.
const BACK: usize = PIECE + FADE + REACH;

type Sample = [f32; 2];

pub(crate) struct Stretch {
    /// How long the passage is, in the source and in the film.
    source: usize,
    output: usize,
    /// How many pieces depend on one another.
    chain: usize,
    /// The next piece.
    piece: usize,
    /// What followed the last one in the source.
    tail: Vec<Sample>,
    /// The source from `base` on.
    held: VecDeque<Sample>,
    base: usize,
    /// Made and not given yet, interleaved. The first `skip` samples are only there to start the chain.
    ready: VecDeque<i16>,
    skip: usize,
}

impl Stretch {
    /// `from`: the first sample of the film it gives.
    pub fn new(source: usize, output: usize, from: usize) -> Self {
        // The piece at the head of a chain needs the end of the chain before.
        let chain = (CHAIN * output / source.max(1)).clamp(CHAIN / 16, CHAIN);
        let piece = (from / PIECE).saturating_sub(1) / chain * chain;
        let mut new = Self {
            source,
            output,
            chain,
            piece,
            tail: Vec::new(),
            held: VecDeque::new(),
            base: 0,
            ready: VecDeque::new(),
            skip: from - piece * PIECE,
        };
        new.base = new.due(piece).saturating_sub(BACK);
        new
    }

    /// The first sample of the source it reads.
    pub fn first(&self) -> usize {
        self.base
    }

    /// Where a piece comes from, before it is moved.
    fn due(&self, piece: usize) -> usize {
        let far = (piece * PIECE) as u128 * self.source as u128;
        (far / self.output.max(1) as u128) as usize
    }

    /// The next `count` samples of the film, interleaved. `read` gives the source from where it stopped up to a sample,
    /// or to its end.
    pub fn take(
        &mut self,
        count: usize,
        mut read: impl FnMut(usize) -> Result<Vec<i16>, String>,
    ) -> Result<Vec<i16>, String> {
        while self.ready.len() < 2 * count {
            self.next(&mut read)?;
            let skipped = self.skip.min(self.ready.len() / 2);
            self.ready.drain(..2 * skipped);
            self.skip -= skipped;
        }
        Ok(self.ready.drain(..2 * count).collect())
    }

    /// Makes one piece.
    fn next(
        &mut self,
        read: &mut impl FnMut(usize) -> Result<Vec<i16>, String>,
    ) -> Result<(), String> {
        let left = self.output.saturating_sub(self.piece * PIECE);
        if left == 0 {
            self.ready.extend([0; 2 * PIECE]);
            return Ok(());
        }
        let place = self.due(self.piece);
        let longest = self.source.saturating_sub(PIECE + FADE);
        let due = place.min(longest);
        let (low, high) = if left <= PIECE {
            // The passage ends on its last sample: what comes next follows it without a click.
            let end = self.source.saturating_sub(left);
            (end, end)
        } else if self.piece.is_multiple_of(self.chain) {
            (due, due)
        } else {
            (due.saturating_sub(REACH), (due + REACH).min(longest))
        };
        let until = high + PIECE + FADE;
        if self.base + self.held.len() < until {
            let pcm = read(until)?;
            let pairs = pcm.as_chunks::<2>().0.iter();
            self.held.extend(pairs.map(|pair| pair.map(f32::from)));
            // Silent past its end.
            self.held.resize(until - self.base, [0.; 2]);
        }
        let old = place.saturating_sub(BACK).saturating_sub(self.base);
        self.held.drain(..old);
        self.base += old;
        let held: &[Sample] = self.held.make_contiguous();
        if self.piece == 0 {
            // It starts on its first sample, even when that piece is also the last.
            self.tail = held[..FADE].to_vec();
        }
        let start = if low == high {
            low - self.base
        } else {
            let (low, due, high) = (low - self.base, due - self.base, high - self.base);
            low + nearest(&self.tail, &held[low..high + FADE], due - low)
        };
        let count = left.min(PIECE);
        let fade = FADE.min(count) as f32;
        let mut tail = self.tail.iter();
        for (n, new) in held[start..start + count].iter().enumerate() {
            let share = ((n as f32 + 0.5) / fade).min(1.);
            let old = tail.next().filter(|_| share < 1.).unwrap_or(new);
            for side in 0..2 {
                let value = old[side] + (new[side] - old[side]) * share;
                self.ready.push_back(value.round() as i16);
            }
        }
        self.tail = held[start + count..start + count + FADE].to_vec();
        self.piece += 1;
        Ok(())
    }
}

/// Where `held` looks the most like `tail`; `due` when nowhere is better.
fn nearest(tail: &[Sample], held: &[Sample], due: usize) -> usize {
    let mono = |all: &[Sample]| all.iter().map(|[a, b]| a + b).collect::<Vec<f32>>();
    let (tail, held) = (mono(tail), mono(held));
    let alike = |at: usize| {
        let (mut both, mut own) = (0., 0.);
        // Every other sample tells a voice as well.
        for (old, new) in tail.iter().zip(&held[at..]).step_by(2) {
            both += old * new;
            own += new * new;
        }
        if own > 0. {
            both / own.sqrt()
        } else {
            0.
        }
    };
    let better = |best: (f32, usize), at: usize| {
        let score = alike(at);
        if score > best.0 {
            (score, at)
        } else {
            best
        }
    };
    let last = held.len() - FADE;
    let near = (0..=last).step_by(4).fold((alike(due), due), better);
    let around = near.1.saturating_sub(3)..=(near.1 + 3).min(last);
    around.fold(near, better).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::RATE;

    /// A voice of 140 Hz with its harmonics, whose loudness and pitch change, as long as asked.
    fn voice(length: usize) -> Vec<f64> {
        let mut turn = 0.;
        (0..length)
            .map(|n| {
                let at = n as f64 / f64::from(RATE);
                turn += (140. + 12. * (at * 5.).sin()) / f64::from(RATE);
                let wave = |k: f64| (turn * k * std::f64::consts::TAU).sin() / k;
                (0.6 + 0.4 * (at * 9.).sin()) * 6000. * (wave(1.) + wave(2.) + wave(3.) + wave(7.))
            })
            .collect()
    }

    fn played(sound: &[f64], output: usize, from: usize, parts: &[usize]) -> Vec<i16> {
        let mut stretch = Stretch::new(sound.len(), output, from);
        let mut read = stretch.first();
        let mut made = Vec::new();
        for count in parts {
            let more = |until: usize| {
                let until = until.min(sound.len()).max(read);
                let pcm = sound[read..until]
                    .iter()
                    .flat_map(|n| [n.round() as i16; 2]);
                read = until;
                Ok(pcm.collect())
            };
            made.extend(stretch.take(*count, more).unwrap());
        }
        made.as_chunks::<2>().0.iter().map(|pair| pair[0]).collect()
    }

    /// How many times a second it rises through zero, once only its lowest wave is left.
    fn pitch(sound: &[f64]) -> f64 {
        let mut low = 0.;
        let mut last = 0.;
        let mut rises = 0;
        for value in sound {
            low += (value - low) * 0.01;
            rises += usize::from(last < 0. && low >= 0.);
            last = low;
        }
        rises as f64 * f64::from(RATE) / sound.len() as f64
    }

    #[test]
    fn a_voice_keeps_its_pitch_without_a_click_at_any_speed() {
        let sound = voice(3 * RATE as usize);
        let steepest = |all: &[f64]| {
            all.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0., f64::max)
        };
        for percent in [50, 75, 125, 150, 200, 400] {
            let output = sound.len() * 100 / percent;
            let made = played(&sound, output, 0, &[output]);
            let made: Vec<_> = made.into_iter().map(f64::from).collect();
            assert_eq!(made.len(), output);
            let (was, is) = (pitch(&sound), pitch(&made));
            assert!(
                (is / was - 1.).abs() < 0.03,
                "{percent} %: {was} Hz, {is} Hz"
            );
            // No jump the voice doesn't make, up to both of its ends.
            assert!(steepest(&made) < 1.5 * steepest(&sound), "{percent} %");
            assert!((made[0] - sound[0]).abs() <= 1.);
            assert!(
                (made[output - 1] - sound[sound.len() - 1]).abs() <= 1.,
                "{percent} %"
            );
        }
    }

    #[test]
    fn a_portion_sounds_like_the_same_part_of_the_whole() {
        let sound = voice(20 * RATE as usize);
        let output = sound.len() * 2 / 3;
        let whole = played(&sound, output, 0, &[4800; 2]);
        assert_eq!(whole, played(&sound, output, 0, &[9600]));
        let whole = played(&sound, output, 0, &[output]);
        let chain = CHAIN * PIECE;
        for from in [
            1,
            PIECE,
            chain - 1,
            chain,
            chain + 1,
            2 * chain + PIECE,
            output - 700,
        ] {
            let count = 24_000.min(output - from);
            let part = played(&sound, output, from, &[count]);
            assert!(part == whole[from..from + count], "{from}");
        }
    }

    #[test]
    fn a_passage_shorter_than_a_piece_plays_to_its_end() {
        let sound = voice(1000);
        for output in [1, 60, 500, 1999, 4000] {
            let made = played(&sound, output, 0, &[output, 10]);
            assert_eq!(made.len(), output + 10);
            assert_eq!(made[output..], [0; 10]);
        }
    }
}
