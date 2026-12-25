//! The game's sound on the computer's loudspeaker. Where there is none, or it goes away, the game goes on without, and looks again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use runtime::Machine;
use sound::stream::Stream;

pub struct Speaker {
    waiting: Arc<Mutex<Stream>>,
    device: Option<cpal::Stream>,
    /// The device has said that it goes no further.
    lost: Arc<AtomicBool>,
    quiet: Arc<AtomicBool>,
    /// What was said last about why there is none.
    said: String,
}

impl Speaker {
    /// Hears what `machine` plays from now on (one that is [`crate::mixed`]).
    pub fn new(machine: &Arc<Machine>) -> Speaker {
        let waiting = Arc::new(Mutex::new(Stream::new(48000.0)));
        let to = Arc::clone(&waiting);
        machine.look(|_, d| d.listener = Some(Box::new(move |samples, rate| to.lock().unwrap().push(samples, rate))));
        let mut s = Speaker { waiting, device: None, lost: Arc::new(AtomicBool::new(false)), quiet: Arc::new(AtomicBool::new(false)), said: String::new() };
        s.look_after();
        s
    }

    /// Now and then: another device, if the one there was is gone.
    pub fn look_after(&mut self) {
        if self.lost.swap(false, Ordering::Relaxed) {
            self.device = None;
        }
        if self.device.is_none() {
            match self.open() {
                Ok(d) => (self.device, self.said) = (Some(d), String::new()),
                Err(e) if e != self.said => {
                    eprintln!("no sound: {e}");
                    self.said = e;
                }
                Err(_) => {}
            }
        }
    }

    /// Sound off, or on again. Whether it is on now.
    pub fn switch(&self) -> bool {
        self.quiet.fetch_xor(true, Ordering::Relaxed)
    }

    /// How often there was nothing to play in time.
    pub fn gaps(&self) -> u32 {
        self.waiting.lock().unwrap().gaps
    }

    fn open(&self) -> Result<cpal::Stream, String> {
        let device = cpal::default_host().default_output_device().ok_or("the computer has no loudspeaker")?;
        let how = device.default_output_config().map_err(|e| e.to_string())?;
        *self.waiting.lock().unwrap() = Stream::new(how.sample_rate().into());
        let config: StreamConfig = how.into();
        let stream = match how.sample_format() {
            SampleFormat::F32 => self.stream::<f32>(&device, config),
            SampleFormat::I16 => self.stream::<i16>(&device, config),
            SampleFormat::I32 => self.stream::<i32>(&device, config),
            SampleFormat::U8 => self.stream::<u8>(&device, config),
            SampleFormat::U16 => self.stream::<u16>(&device, config),
            f => return Err(format!("the loudspeaker wants samples as {f}")),
        }
        .and_then(|s| s.play().map(|()| s))
        .map_err(|e| e.to_string())?;
        Ok(stream)
    }

    fn stream<T: SizedSample + FromSample<f32>>(&self, device: &cpal::Device, config: StreamConfig) -> Result<cpal::Stream, cpal::Error> {
        let (waiting, quiet, lost) = (Arc::clone(&self.waiting), Arc::clone(&self.quiet), Arc::clone(&self.lost));
        let channels = usize::from(config.channels);
        // (Up and down with the switch over some milliseconds: no click.)
        let (mut loudness, step) = (1.0f32, 200.0 / config.sample_rate as f32);
        let play = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            let mut waiting = waiting.lock().unwrap();
            let wanted = f32::from(u8::from(!quiet.load(Ordering::Relaxed)));
            for frame in out.chunks_mut(channels) {
                let [left, right] = waiting.next_sample();
                loudness += (wanted - loudness).clamp(-step, step);
                // One loudspeaker: both; more than two: the first two are the front ones.
                let both = if channels == 1 { [(left + right) / 2.0; 2] } else { [left, right] };
                for (k, s) in frame.iter_mut().enumerate() {
                    *s = T::from_sample(both.get(k).copied().unwrap_or(0.0) * loudness);
                }
            }
        };
        let trouble = move |e: cpal::Error| {
            if !matches!(e.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged) {
                lost.store(true, Ordering::Relaxed);
            }
        };
        device.build_output_stream(config, play, trouble, None)
    }
}
