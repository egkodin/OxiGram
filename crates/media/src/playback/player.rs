//! Plays a decoded voice message on the default output (`Media::Player`
//! for voices): pause, seek and speed while the callback reads the shared
//! position.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, StreamTrait as _};

use crate::decode::Decoded;
use crate::devices::{PlayError, output_stream};
use crate::encode::RATE;
use crate::{MAX_SPEED, MIN_SPEED};

/// Positions count source samples in 32.32 fixed point.
const ONE: u64 = 1 << 32;

struct Shared {
    samples: Arc<Box<[i16]>>,
    position: AtomicU64,
    speed: AtomicU32,
    is_paused: AtomicBool,
}

pub struct Player {
    shared: Arc<Shared>,

    _stream: cpal::Stream,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Player")
            .field("position", &self.position())
            .finish_non_exhaustive()
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "steps are small and positive"
)]
fn fixed(value: f64) -> u64 {
    (value * ONE as f64) as u64
}

fn interpolated(samples: &[i16], position: u64) -> f32 {
    let index = (position >> 32) as usize;
    let Some(&sample) = samples.get(index) else {
        return 0.;
    };
    #[expect(clippy::cast_precision_loss, reason = "a 32-bit fraction")]
    let fraction = (position & (ONE - 1)) as f32 / ONE as f32;
    let next = samples.get(index + 1).copied().unwrap_or_default();
    (f32::from(sample) * (1. - fraction) + f32::from(next) * fraction) / 32768.
}

/// Convert the source sample rate to the device rate independently of tempo.
fn fill(output: &mut [f32], channels: usize, samples: &[i16], position: &mut u64, step: u64) {
    for frame in output.chunks_exact_mut(channels.max(1)) {
        frame.fill(interpolated(samples, *position));
        if (*position >> 32) < samples.len() as u64 {
            *position += step;
        }
    }
}

impl Player {
    /// Starts playing `decoded` from its start.
    ///
    /// # Errors
    ///
    /// When there is no output device or it cannot be opened.
    pub fn start(decoded: &Decoded) -> Result<Self, PlayError> {
        let device =
            crate::devices::device(crate::devices::Direction::Output).ok_or(PlayError::NoDevice)?;
        let supported = device.default_output_config()?;
        let config = supported.config();
        let shared = Arc::new(Shared {
            samples: Arc::clone(&decoded.samples),
            position: AtomicU64::new(0),
            speed: AtomicU32::new(1.0_f32.to_bits()),
            is_paused: AtomicBool::new(false),
        });
        let stream = build_stream(&device, &config, supported.sample_format(), &shared)?;
        stream.play()?;
        Ok(Self {
            shared,
            _stream: stream,
        })
    }

    fn total(&self) -> u64 {
        u64::try_from(self.shared.samples.len()).unwrap_or(u64::MAX)
    }

    pub fn duration(&self) -> Duration {
        Duration::from_micros(self.total() * 1_000_000 / u64::from(RATE))
    }

    pub fn position(&self) -> Duration {
        let samples = (self.shared.position.load(Ordering::Relaxed) >> 32).min(self.total());
        Duration::from_micros(samples * 1_000_000 / u64::from(RATE))
    }

    /// The share played, 0 to 1.
    pub fn progress(&self) -> f32 {
        let total = self.total();
        if total == 0 {
            return 1.0;
        }
        let samples = (self.shared.position.load(Ordering::Relaxed) >> 32).min(total);
        #[expect(clippy::cast_precision_loss, reason = "a share")]
        let share = samples as f32 / total as f32;
        share
    }

    pub fn is_finished(&self) -> bool {
        self.shared.position.load(Ordering::Relaxed) >> 32 >= self.total()
    }

    pub fn is_paused(&self) -> bool {
        self.shared.is_paused.load(Ordering::Relaxed)
    }

    pub fn pause(&self) {
        self.shared.is_paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.shared.is_paused.store(false, Ordering::Relaxed);
    }

    /// Jumps to `share` (0 to 1) of the message.
    pub fn seek(&self, share: f32) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "clamped to the sample count"
        )]
        let sample = (f64::from(share.clamp(0.0, 1.0)) * self.total() as f64) as u64;
        self.shared.position.store(sample << 32, Ordering::Relaxed);
    }

    /// Plays `speed` times as fast (tdesktop offers 0.5 to 2).
    pub fn set_speed(&self, speed: f32) {
        self.shared.speed.store(
            speed.clamp(MIN_SPEED, MAX_SPEED).to_bits(),
            Ordering::Relaxed,
        );
    }
}

fn build_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: cpal::SampleFormat,
    shared: &Arc<Shared>,
) -> Result<cpal::Stream, PlayError> {
    let channels = usize::from(config.channels.max(1));
    let shared = Arc::clone(shared);
    let step = fixed(f64::from(RATE) / f64::from(config.sample_rate));
    let mut tempo = super::tempo::Tempo::new(config.sample_rate, channels);
    let mut expected = 0;
    let render = move |data: &mut [f32]| {
        data.fill(0.0);
        if !shared.is_paused.load(Ordering::Relaxed) {
            let start = shared.position.load(Ordering::Relaxed);
            let speed = f32::from_bits(shared.speed.load(Ordering::Relaxed));
            if start != expected || speed == 1.0 {
                tempo.reset();
            }
            let mut position = start;
            if speed == 1.0 {
                fill(data, channels, &shared.samples, &mut position, step);
            } else {
                let end = (shared.samples.len() as u64) << 32;
                let available = end.saturating_sub(start).div_ceil(step) as usize;
                let frames = tempo.render(data, available, speed, |i, _| {
                    interpolated(&shared.samples, start + i as u64 * step)
                });
                position += frames as u64 * step;
            }
            expected = position;
            // A seek while filling wins over the advanced position.
            let _ = shared.position.compare_exchange(
                start,
                position,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
    };
    output_stream(device, config, format, render)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_copy_the_sample_to_every_channel() {
        let samples = [0_i16, 16_384, -16_384];
        let mut position = 0;
        let mut output = [1.0_f32; 6];
        fill(&mut output, 2, &samples, &mut position, ONE);
        assert_eq!(output, [0.0, 0.0, 0.5, 0.5, -0.5, -0.5]);
        assert_eq!(position >> 32, 3);
    }

    #[test]
    fn half_steps_interpolate_and_the_end_is_silent() {
        let samples = [0_i16, 16_384];
        let mut position = 0;
        let mut output = [1.0_f32; 5];
        fill(&mut output, 1, &samples, &mut position, ONE / 2);
        assert_eq!(output, [0.0, 0.25, 0.5, 0.25, 0.0]);
        // It stops moving once past the last sample.
        assert_eq!(position >> 32, 2);
    }
}
