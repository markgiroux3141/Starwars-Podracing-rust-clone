//! From the game's buffers to a loudspeaker: another rate (22048 samples a second to 48000, say), and two clocks that don't quite go
//! alike. The game gives a buffer of a twentieth of a second at a time, about when it is due; the loudspeaker asks whenever it likes.
//!
//! What waits in between is kept at [`WAITING`] by playing a very little faster or slower ([`BEND`], less than anybody hears). If the
//! game doesn't come after, it fades out, and in again once there is enough.

use std::collections::VecDeque;

/// How long the samples that wait should last, on average: seconds. A buffer comes in one piece and pictures take unequally long, so it
/// goes up and down by some 0.05.
pub const WAITING: f64 = 0.08;
/// More than this is thrown away down to [`WAITING`]: the computer slept, or the game went ahead without a listener.
const TOO_LONG: f64 = 0.3;
/// How much faster or slower at most.
const BEND: f64 = 0.005;
/// How long the average looks back, and fading takes: seconds.
const LOOK_BACK: f64 = 1.0;
const FADE: f64 = 0.004;

/// The filter between the samples: so many of them, in so many places from one to the next.
const TAPS: usize = 24;
const PHASES: usize = 256;

pub struct Stream {
    /// Samples a second: the loudspeaker's, the game's.
    out_rate: f64,
    in_rate: f64,
    /// Left and right, the oldest first. The first [`TAPS`] are around the place where it is now.
    waiting: VecDeque<[f32; 2]>,
    /// How far it is from the middle one of those to the next.
    between: f64,
    average: f64,
    playing: bool,
    loudness: f32,
    last: [f32; 2],
    filter: Vec<[f32; TAPS]>,
    /// How often there was nothing left.
    pub gaps: u32,
}

impl Stream {
    pub fn new(out_rate: f64) -> Stream {
        Stream { out_rate, in_rate: 22048.0, waiting: VecDeque::new(), between: 0.0, average: 0.0, playing: false, loudness: 0.0, last: [0.0; 2], filter: filter(), gaps: 0 }
    }

    /// Samples that wait.
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// A buffer of the game's: words with left above and right below.
    pub fn push(&mut self, samples: &[u32], rate: f64) {
        self.in_rate = rate;
        self.waiting.extend(samples.iter().map(|&w| [(w >> 16) as i16, w as i16].map(|s| f32::from(s) / 32768.0)));
        if self.waiting.len() as f64 > TOO_LONG * rate {
            let keep = (WAITING * rate) as usize;
            self.waiting.drain(..self.waiting.len() - keep);
            self.average = keep as f64;
            // (Another place in the sound: faded in, or it would click.)
            self.loudness = 0.0;
        }
    }

    /// The next sample for the loudspeaker, left and right between -1 and 1.
    pub fn next_sample(&mut self) -> [f32; 2] {
        let step = 1.0 / (FADE * self.out_rate) as f32;
        let wanted = WAITING * self.in_rate;
        if !self.playing {
            if (self.waiting.len() as f64) < wanted + TAPS as f64 {
                // (What was left of the last sample.)
                self.last = self.last.map(|s| s * (1.0 - step));
                return self.last;
            }
            (self.playing, self.loudness, self.average) = (true, 0.0, wanted);
        }
        if self.waiting.len() <= TAPS {
            self.playing = false;
            self.gaps += 1;
            return self.last;
        }
        self.average += (self.waiting.len() as f64 - self.average) / (LOOK_BACK * self.out_rate);
        let place = self.between * PHASES as f64;
        let (k, rest) = (place as usize, (place - place.floor()) as f32);
        let (one, two) = (&self.filter[k], &self.filter[k + 1]);
        let mut out = [0.0; 2];
        for (j, s) in self.waiting.iter().take(TAPS).enumerate() {
            let f = one[j] + (two[j] - one[j]) * rest;
            out[0] += s[0] * f;
            out[1] += s[1] * f;
        }
        let bend = ((self.average - wanted) / wanted * 0.02).clamp(-BEND, BEND);
        self.between += self.in_rate / self.out_rate * (1.0 + bend);
        while self.between >= 1.0 {
            self.waiting.pop_front();
            self.between -= 1.0;
        }
        self.loudness = (self.loudness + step).min(1.0);
        self.last = out.map(|s| (s * self.loudness).clamp(-1.0, 1.0));
        self.last
    }
}

/// A low pass just below half the samples' rate, in a Kaiser window: a row for each place between two samples, and one for the end.
fn filter() -> Vec<[f32; TAPS]> {
    let bessel = |x: f64| {
        let (mut sum, mut t) = (1.0, 1.0);
        for k in 1..40 {
            t *= (x / 2.0 / f64::from(k)).powi(2);
            sum += t;
        }
        sum
    };
    let half = (TAPS / 2) as f64;
    (0..=PHASES)
        .map(|p| {
            let row: [f64; TAPS] = std::array::from_fn(|j| {
                let t = j as f64 - (half - 1.0) - p as f64 / PHASES as f64;
                let x = std::f64::consts::PI * t * 0.92;
                let low = if x == 0.0 { 1.0 } else { x.sin() / x };
                low * bessel(8.0 * (1.0 - (t / half).powi(2)).max(0.0).sqrt())
            });
            let sum: f64 = row.iter().sum();
            row.map(|f| (f / sum) as f32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 22047.9;

    /// A tone as the game would give it: buffers of 1088.
    fn tone(from: usize, hertz: f64) -> Vec<u32> {
        (from..from + 1088).map(|k| ((k as f64 * hertz / RATE * std::f64::consts::TAU).sin() * 16000.0) as i16 as u16 as u32 * 0x1_0001).collect()
    }

    /// So many seconds with a game that is `faster` than the loudspeaker; what comes out from the third second on.
    fn play(seconds: f64, faster: f64, hertz: f64) -> (Stream, Vec<f32>) {
        let mut s = Stream::new(48000.0);
        let (mut given, mut out) = (0usize, vec![]);
        for k in 0..(seconds * 48000.0) as usize {
            // (Whatever is due, looked at as often as a picture comes.)
            if k % 801 == 0 {
                while (given as f64) < k as f64 / 48000.0 * RATE * faster + 1.0 {
                    s.push(&tone(given, hertz), RATE);
                    given += 1088;
                }
            }
            let [l, r] = s.next_sample();
            assert_eq!(l, r);
            if k > 96000 {
                out.push(l);
            }
        }
        (s, out)
    }

    #[test]
    fn a_tone_stays_one() {
        for hertz in [200.0, 1000.0, 5000.0] {
            let (s, out) = play(4.0, 1.0, hertz);
            assert_eq!(s.gaps, 0);
            let loud = out.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!((0.47..0.5).contains(&loud), "{hertz}: {loud}");
            // No jump larger than the tone's own.
            let own = (hertz / 48000.0 * std::f64::consts::TAU) as f32 * 0.49 * 1.02;
            let jump = out.windows(2).fold(0f32, |m, w| m.max((w[1] - w[0]).abs()));
            assert!(jump < own, "{hertz}: {jump} of {own}");
        }
    }

    #[test]
    fn clocks_that_differ() {
        for faster in [0.997, 1.003] {
            let (s, _) = play(60.0, faster, 440.0);
            assert_eq!(s.gaps, 0, "{faster}");
            assert!((0.03..0.15).contains(&(s.len() as f64 / RATE)), "{faster}: {}", s.len());
        }
    }

    #[test]
    fn nothing_left_and_too_much() {
        let mut s = Stream::new(48000.0);
        assert_eq!(s.next_sample(), [0.0; 2]);
        for k in 0..3 {
            s.push(&tone(1088 * k, 300.0), RATE);
        }
        let out: Vec<f32> = (0..24000).map(|_| s.next_sample()[0]).collect();
        assert_eq!(s.gaps, 1);
        assert!(out[23000..].iter().all(|x| x.abs() < 1e-4));
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.03));
        for k in 0..20 {
            s.push(&tone(1088 * k, 300.0), RATE);
        }
        assert!((s.len() as f64) < TOO_LONG * RATE);
    }
}
