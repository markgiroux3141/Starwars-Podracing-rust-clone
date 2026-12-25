//! The sounds: banks (libaudio's `ALBankFile`, as its tool `ic` lays them out) and their samples (VADPCM), as WAV files and back.
//!
//! A WAV file of ours has the sound twice: decoded, as any program plays it, and in a chunk of its own as the game has it,
//! which is what goes back, as long as it still is the same sound.

use crate::{be32, err, Error, Result};

/// Samples a second: what the game asks of the AI (`func_80088150(22050)`). Most sounds are played at some other pitch as well.
pub const RATE: u32 = 22050;

const BOOK: usize = 8 + 16 * 2 * 4;
const LOOP: usize = 44;
/// Our chunk in a WAV file.
const CHUNK: &[u8; 4] = b"vadp";

/// A sample as the game has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wave {
    /// `ALADPCMBook`: order 2, 4 predictors, each of two times 8 factors.
    pub book: [u8; BOOK],
    /// `ALADPCMloop`: from and to which sample, how often (-1: for ever), the 16 samples before.
    pub repeat: Option<[u8; LOOP]>,
    /// Frames of 9 bytes for 16 samples. (Some have a byte more.)
    pub data: Vec<u8>,
}

impl Wave {
    pub fn decode(&self) -> Vec<i16> {
        let factor = |k: usize| i32::from(i16::from_be_bytes([self.book[8 + 2 * k], self.book[9 + 2 * k]]));
        let factors: Vec<i32> = (0..64).map(factor).collect();
        let mut out = Vec::with_capacity(self.data.len() / 9 * 16);
        let mut before = [0i32; 2];
        for frame in self.data.chunks_exact(9) {
            let (scale, p) = (frame[0] >> 4, usize::from(frame[0] & 3));
            let (older, last) = (&factors[16 * p..16 * p + 8], &factors[16 * p + 8..16 * p + 16]);
            for half in 0..2 {
                let step: [i32; 8] = std::array::from_fn(|k| {
                    let b = frame[1 + 4 * half + k / 2];
                    let four = if k % 2 == 0 { b >> 4 } else { b & 0xF };
                    i32::from((four << 4) as i8 >> 4) << scale
                });
                let now: [i32; 8] = std::array::from_fn(|k| {
                    let earlier: i32 = (0..k).map(|j| last[k - 1 - j].wrapping_mul(step[j])).fold(0, i32::wrapping_add);
                    let sum = (older[k].wrapping_mul(before[0])).wrapping_add(last[k].wrapping_mul(before[1])).wrapping_add(earlier).wrapping_add(step[k] << 11);
                    (sum >> 11).clamp(-32768, 32767)
                });
                before = [now[6], now[7]];
                out.extend(now.map(|s| s as i16));
            }
        }
        out
    }

    pub fn to_wav(&self) -> Vec<u8> {
        let samples: Vec<u8> = self.decode().iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut format = vec![1, 0, 1, 0];
        [RATE, 2 * RATE].iter().for_each(|v| format.extend(v.to_le_bytes()));
        format.extend([2, 0, 16, 0]);
        let mut own = self.book.to_vec();
        own.extend(u32::from(self.repeat.is_some()).to_be_bytes());
        own.extend(self.repeat.iter().flatten());
        own.extend(&self.data);
        riff(&[(b"fmt ", &format), (b"data", &samples), (CHUNK, &own)])
    }

    /// A WAV file of ours that hasn't been changed. (None: another; it has to be encoded, which is still to be written.)
    pub fn from_wav(file: &[u8]) -> Result<Option<Wave>> {
        if file.len() < 12 || &file[..4] != b"RIFF" || &file[8..12] != b"WAVE" {
            return err("no WAV file");
        }
        let (mut samples, mut own, mut at) = (None, None, 12);
        while let Some(head) = file.get(at..at + 8) {
            let size = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
            let data = file.get(at + 8..at + 8 + size).ok_or_else(|| Error("WAV file cut off".into()))?;
            match &head[..4] {
                b"data" => samples = Some(data),
                c if c == CHUNK => own = Some(data),
                _ => {}
            }
            at += 8 + size.next_multiple_of(2);
        }
        let (Some(samples), Some(own)) = (samples, own) else { return Ok(None) };
        let looped = if own.len() >= BOOK + 4 { be32(own, BOOK)? as usize * LOOP } else { return err("WAV file: our part is cut off") };
        let Some(repeat) = own.get(BOOK + 4..BOOK + 4 + looped) else { return err("WAV file: our part is cut off") };
        let w = Wave { book: own[..BOOK].try_into().unwrap(), repeat: repeat.try_into().ok(), data: own[BOOK + 4 + looped..].to_vec() };
        let same = w.decode().iter().flat_map(|s| s.to_le_bytes()).eq(samples.iter().copied());
        Ok(same.then_some(w))
    }
}

fn riff(parts: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
    for (name, data) in parts {
        out.extend(*name);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(*data);
        out.resize(out.len().next_multiple_of(2), 0);
    }
    let size = out.len() as u32 - 8;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out
}

/// What the game plays as a WAV file: words with left above and right below, `rate` of them a second.
pub fn stereo_wav(samples: &[u32], rate: u32) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|w| [(w >> 16) as u16, *w as u16]).flat_map(u16::to_le_bytes).collect();
    let mut format = vec![1, 0, 2, 0];
    [rate, 4 * rate].iter().for_each(|v| format.extend(v.to_le_bytes()));
    format.extend([4, 0, 16, 0]);
    riff(&[(b"fmt ", &format), (b"data", &data)])
}

/// One sound of a bank: which of its samples, and how long it takes to fade (`ALEnvelope.decayTime`, microseconds; -1 never).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    pub wave: usize,
    pub fade: i32,
}

/// A bank: all of the game's have one instrument, all sounds of which have the same range, volume and side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bank {
    pub sounds: Vec<Sound>,
    pub waves: Vec<Wave>,
}

impl Bank {
    /// `file` is the bank, `samples` everything from where its samples begin.
    pub fn parse(file: &[u8], samples: &[u8]) -> Result<Bank> {
        let word = |at: u32| be32(file, at as usize);
        let instrument = word(word(4)? + 12)?;
        let count = word(instrument + 12)? & 0xFFFF;
        let at: Vec<u32> = (0..count).map(|k| word(instrument + 16 + 4 * k)).collect::<Result<_>>()?;
        let mut waves: Vec<u32> = at.iter().map(|&s| word(s + 8)).collect::<Result<_>>()?;
        let used = waves.clone();
        waves.sort_unstable();
        waves.dedup();
        let part = |at: u32, n: usize| file.get(at as usize..at as usize + n).ok_or_else(|| Error("bank cut off".into()));
        let sound = |(&s, wave): (&u32, &u32)| Ok(Sound { wave: waves.binary_search(wave).unwrap(), fade: word(word(s)? + 4)? as i32 });
        let wave = |&w: &u32| {
            let (from, size, repeat) = (word(w)? as usize, word(w + 4)? as usize, word(w + 12)?);
            Ok(Wave {
                book: part(word(w + 16)?, BOOK)?.try_into().unwrap(),
                repeat: if repeat == 0 { None } else { Some(part(repeat, LOOP)?.try_into().unwrap()) },
                data: samples.get(from..from + size).ok_or_else(|| Error("samples cut off".into()))?.to_vec(),
            })
        };
        Ok(Bank { sounds: at.iter().zip(&used).map(sound).collect::<Result<_>>()?, waves: waves.iter().map(wave).collect::<Result<_>>()? })
    }

    /// The bank's file and its samples, both a multiple of 16 bytes.
    pub fn build(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        fn put(out: &mut Vec<u8>, words: &[u32]) -> u32 {
            let at = out.len() as u32;
            words.iter().for_each(|w| out.extend(w.to_be_bytes()));
            at
        }
        let mut samples = vec![];
        // "B1", one bank; the range of keys and velocities every sound has; how each fade goes, the shortest first.
        let mut out = vec![];
        put(&mut out, &[0x4231_0001, 0, 0x007F_2C2C, 0x2C00_0000]);
        let mut fades: Vec<u32> = self.sounds.iter().map(|s| s.fade as u32).collect();
        fades.sort_unstable();
        fades.dedup();
        let fades: Vec<(u32, u32)> = fades.into_iter().map(|f| (f, put(&mut out, &[0, f, 0, 0x7F7F_0000]))).collect();
        // Each sound, with its sample behind it if no sound before had that one.
        let mut at = vec![];
        let mut waves = vec![None; self.waves.len()];
        for s in &self.sounds {
            let fade = fades.iter().find(|f| f.0 == s.fade as u32).unwrap().1;
            let Some(&known) = waves.get(s.wave) else { return err(format!("a sound with sample {}, of {}", s.wave, waves.len())) };
            let wave = known.unwrap_or(out.len() as u32 + 16);
            at.push(put(&mut out, &[fade, 8, wave, 0x407F_0000]));
            if known.is_some() {
                continue;
            }
            waves[s.wave] = Some(wave);
            let w = &self.waves[s.wave];
            let (repeat, book) = if w.repeat.is_some() { (wave + 24, wave + 72) } else { (0, wave + 24) };
            put(&mut out, &[samples.len() as u32, w.data.len() as u32, 0, repeat, book, 0]);
            if let Some(r) = &w.repeat {
                out.extend(r);
                out.extend([0; 4]);
            }
            out.extend(w.book);
            out.extend([0; 8]);
            samples.extend(&w.data);
            samples.resize(samples.len().next_multiple_of(8), 0);
        }
        let instrument = put(&mut out, &[0x7F40_0500, 0, 0, 200 << 16 | self.sounds.len() as u32]);
        put(&mut out, &at);
        out.resize(out.len().next_multiple_of(8), 0);
        let bank = put(&mut out, &[0x0001_0000, 44100, 0, instrument, 0, 0]);
        out[4..8].copy_from_slice(&bank.to_be_bytes());
        out.resize(out.len().next_multiple_of(16), 0);
        samples.resize(samples.len().next_multiple_of(16), 0);
        Ok((out, samples))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (Made up: a predictor that keeps the last sample, one that keeps nothing.)
    fn wave(repeat: bool) -> Wave {
        let mut book = [0; BOOK];
        (book[3], book[7]) = (2, 4);
        (0..8).for_each(|k| book[8 + 16 + 2 * k] = 8);
        let data = vec![0x00, 0x10, 0, 0, 0, 0x01, 0, 0, 0, 0x11, 0x1F, 0, 0, 0, 0, 0, 0, 0x70];
        Wave { book, repeat: repeat.then_some([3; LOOP]), data }
    }

    #[test]
    fn decoding() {
        let s = wave(false).decode();
        // Keeping the last: a step stays. From the 2nd of the next eight on, one more.
        assert_eq!(s[..16], [1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2][..]);
        // Keeping nothing: the steps, twice as large.
        assert_eq!(s[16..], [2, -2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 14, 0][..]);
    }

    #[test]
    fn wav_there_and_back() {
        for repeat in [false, true] {
            let mut file = wave(repeat).to_wav();
            assert_eq!(Wave::from_wav(&file).unwrap(), Some(wave(repeat)));
            file[44] ^= 1;
            assert_eq!(Wave::from_wav(&file).unwrap(), None);
        }
        assert!(Wave::from_wav(b"RIFF").is_err());
    }

    #[test]
    fn bank_there_and_back() {
        let sound = |wave, fade| Sound { wave, fade };
        let b = Bank { sounds: vec![sound(0, -1), sound(1, 5), sound(0, 9)], waves: vec![wave(true), wave(false)] };
        let (file, samples) = b.build().unwrap();
        assert_eq!(Bank::parse(&file, &samples).unwrap(), b);
        assert!(Bank { waves: vec![], ..b }.build().is_err());
    }
}
