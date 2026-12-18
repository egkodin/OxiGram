//! Waveform similarity overlap-add. Read each grain at normal pitch,
//! advancing the source clock by tempo only between grains. All scratch
//! storage is allocated before the device callback starts.

pub(super) struct Tempo {
    channels: usize,
    hop: usize,
    overlap: usize,
    grain: Vec<f32>,
    tail: Vec<f32>,
    cursor: usize,
    blend: bool,
    fraction: f64,
    speed: f32,
}

impl Tempo {
    pub(super) fn new(rate: u32, channels: usize) -> Self {
        let hop = (rate as usize / 50).max(1);
        let overlap = (hop / 3).max(1);
        Self {
            channels,
            hop,
            overlap,
            grain: vec![0.; hop * channels],
            tail: vec![0.; overlap * channels],
            cursor: hop,
            blend: false,
            fraction: 0.,
            speed: 1.,
        }
    }

    pub(super) fn reset(&mut self) {
        self.cursor = self.hop;
        self.blend = false;
        self.fraction = 0.;
    }

    // One alignment for every channel preserves the stereo image. Search
    // up to 10 ms forward, scoring a subsample of the overlap.
    fn align(&self, sample: &impl Fn(usize, usize) -> f32, available: usize) -> usize {
        let limit = (self.hop / 2).min(available.saturating_sub(self.hop + self.overlap));
        let stride = (self.overlap / 48).max(1);
        let mut best = (f32::INFINITY, 0);
        for offset in 0..=limit {
            let mut error = 0.;
            for i in (0..self.overlap).step_by(stride) {
                let diff = self.tail[i * self.channels] - sample(offset + i, 0);
                error += diff * diff;
                if error >= best.0 {
                    break;
                }
            }
            if error < best.0 {
                best = (error, offset);
            }
            if error == 0. {
                break;
            }
        }
        best.1
    }

    fn prepare(&mut self, sample: impl Fn(usize, usize) -> f32, available: usize) {
        let start = if self.blend {
            self.align(&sample, available)
        } else {
            0
        };
        for (i, frame) in self.grain.chunks_exact_mut(self.channels).enumerate() {
            for (ch, out) in frame.iter_mut().enumerate() {
                let value = sample(start + i, ch);
                *out = if self.blend && i < self.overlap {
                    let old = self.tail[i * self.channels + ch];
                    old + (value - old) * (i as f32 / self.overlap as f32)
                } else {
                    value
                };
            }
        }
        for (i, out) in self.tail.iter_mut().enumerate() {
            *out = sample(start + self.hop + i / self.channels, i % self.channels);
        }
        self.blend = true;
        self.cursor = 0;
    }

    /// Returns consumed source frames. The caller retains the unconsumed
    /// suffix across callbacks and supplies zero outside the input.
    pub(super) fn render(
        &mut self,
        output: &mut [f32],
        available: usize,
        speed: f32,
        sample: impl Fn(usize, usize) -> f32,
    ) -> usize {
        if self.speed != speed {
            self.reset();
            self.speed = speed;
        }
        let mut consumed = 0;
        for frame in output.chunks_exact_mut(self.channels) {
            if consumed >= available {
                break;
            }
            if speed == 1. {
                for (ch, out) in frame.iter_mut().enumerate() {
                    *out = sample(consumed, ch);
                }
            } else {
                if self.cursor == self.hop {
                    self.prepare(|i, ch| sample(consumed + i, ch), available - consumed);
                }
                let index = self.cursor * self.channels;
                frame.copy_from_slice(&self.grain[index..index + self.channels]);
                self.cursor += 1;
            }
            self.fraction += f64::from(speed);
            let step = self.fraction as u32;
            consumed += step as usize;
            self.fraction -= f64::from(step);
        }
        consumed.min(available)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_tone_keeps_pitch_and_clock_across_callbacks() {
        for speed in [0.75, 1., 1.5, 2., 2.5] {
            let mut tempo = Tempo::new(48000, 2);
            let mut pos = 0;
            let mut output = vec![0.; 96000];
            for block in output.chunks_mut(514) {
                pos += tempo.render(block, 200000 - pos, speed, |i, ch| {
                    let tone = ((pos + i) as f32 * std::f32::consts::TAU * 217. / 48000.).sin();
                    if ch == 0 { tone } else { -tone }
                });
            }
            assert_eq!(pos, (48000. * speed) as usize);
            assert!(
                output
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|pair| pair[0] == -pair[1])
            );
            let cycles = output
                .windows(3)
                .step_by(2)
                .filter(|w| w[0] <= 0. && w[2] > 0.)
                .count();
            assert!(cycles.abs_diff(217) <= 2, "{speed}x: {cycles} Hz");
        }
    }
}
