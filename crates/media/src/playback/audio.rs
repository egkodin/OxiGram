//! Streams the sound of any file FFmpeg reads, music or a video's track,
//! to the default output (`Media::Player` over `Media::Streaming`): a
//! thread decodes and resamples to the output's format a little ahead of
//! what plays, and the output callback takes from that buffer.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait as _, StreamTrait as _};
use ffmpeg::format::sample::{Sample, Type};
use ffmpeg::software::resampling;
use ffmpeg::{ChannelLayout, Packet, codec, frame, media};
use ffmpeg_next as ffmpeg;

use crate::devices::{output_is_silent, output_stream};
use crate::input::Origin;
use crate::stream::{Signal, Stream};
use crate::{MAX_SPEED, MIN_SPEED};

/// Decoded sound kept ahead of the output.
const AHEAD: Duration = Duration::from_millis(500);
/// The silent output's format, and its step.
const SILENT_RATE: u32 = 48_000;
const SILENT_CHANNELS: u16 = 2;
const SILENT_TICK: Duration = Duration::from_millis(10);

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("cannot open the file")]
    Open(#[source] ffmpeg::Error),
    #[error("the file has no sound")]
    NoAudio,
    #[error("cannot start the decoder thread")]
    Thread(#[source] std::io::Error),
    #[error("the decoder thread stopped")]
    Stopped,
}

// Seeking invalidates both the queued samples and the overlap from the last block.
struct Buffer {
    samples: VecDeque<f32>,
    tempo: super::tempo::Tempo,
}

impl Buffer {
    fn clear(&mut self) {
        self.samples.clear();
        self.tempo.reset();
    }
}

/// What the decoder and the output share.
struct Shared {
    /// Interleaved samples in the output's format.
    buffer: Mutex<Buffer>,
    space: Condvar,
    #[cfg(test)]
    ticks: (Mutex<u64>, Condvar),
    channels: usize,
    rate: u32,
    /// Where the buffer's first sample is, in microseconds.
    base: AtomicU64,
    /// Frames played since `base`.
    played: AtomicU64,
    seek: Mutex<Option<Duration>>,
    seeking: AtomicBool,
    is_paused: AtomicBool,
    /// How many source frames play per output frame, as `f32` bits.
    speed: AtomicU32,
    gain: AtomicU32,
    /// The decoder reached the end of the file.
    is_drained: AtomicBool,
    reached_end: AtomicBool,
    is_closed: AtomicBool,
    /// The file's length in microseconds, once it opened.
    duration: AtomicU64,
}

impl Shared {
    fn new(rate: u32, channels: u16, start: Duration, volume: u8) -> Self {
        Self {
            buffer: Mutex::new(Buffer {
                samples: VecDeque::new(),
                tempo: super::tempo::Tempo::new(rate, usize::from(channels)),
            }),
            space: Condvar::new(),
            #[cfg(test)]
            ticks: Default::default(),
            channels: usize::from(channels),
            rate,
            base: AtomicU64::new(0),
            played: AtomicU64::new(0),
            seek: Mutex::new((start > Duration::ZERO).then_some(start)),
            seeking: AtomicBool::new(!start.is_zero()),
            is_paused: AtomicBool::new(false),
            speed: AtomicU32::new(1.0_f32.to_bits()),
            gain: AtomicU32::new(gain(volume).to_bits()),
            is_drained: AtomicBool::new(false),
            reached_end: AtomicBool::new(false),
            is_closed: AtomicBool::new(false),
            duration: AtomicU64::new(0),
        }
    }

    fn buffer(&self) -> MutexGuard<'_, Buffer> {
        self.buffer.lock().expect("audio buffer lock poisoned")
    }

    /// Fills `output` from the buffer, never waiting on the decoder.
    fn pull(&self, output: &mut [f32]) {
        output.fill(0.0);
        if self.is_paused.load(Ordering::Relaxed) {
            return;
        }
        let mut buffer = match self.buffer.try_lock() {
            Ok(buffer) => buffer,
            // The decoder holds it for a moment: a few samples of silence.
            Err(TryLockError::WouldBlock) => return,
            Err(TryLockError::Poisoned(_)) => panic!("audio buffer lock poisoned"),
        };
        let speed = f32::from_bits(self.speed.load(Ordering::Relaxed));
        let Buffer { samples, tempo } = &mut *buffer;
        let available = samples.len() / self.channels;
        // Don't bake an underrun into the next grain.
        if speed != 1.0
            && !self.is_drained.load(Ordering::Acquire)
            && available
                < (self.rate as usize / 25 + output.len() / self.channels * 4)
                    .min(self.ahead() / self.channels)
        {
            return;
        }
        let frames = tempo.render(output, available, speed, |i, ch| {
            samples
                .get(i * self.channels + ch)
                .copied()
                .unwrap_or_default()
        });
        samples.drain(..frames * self.channels);
        self.played.fetch_add(frames as u64, Ordering::Relaxed);
        drop(buffer);
        let gain = f32::from_bits(self.gain.load(Ordering::Relaxed));
        if gain == 0.0 {
            output.fill(0.0);
        } else if gain < 1.0 {
            for sample in output {
                *sample *= gain;
            }
        }
        self.space.notify_one();
    }

    fn position(&self) -> Duration {
        let played = self.played.load(Ordering::Relaxed) * 1_000_000 / u64::from(self.rate);
        Duration::from_micros(self.base.load(Ordering::Relaxed) + played)
    }

    fn ahead(&self) -> usize {
        let frames = AHEAD.as_secs_f64() * f64::from(self.rate);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "half a second of frames"
        )]
        let frames = frames as usize;
        frames * self.channels
    }
}

/// Where the samples go.
enum Sink {
    Device {
        _stream: cpal::Stream,
    },
    /// No output, or a silent run: a thread takes samples in real time
    /// until the player closes.
    Clock,
}

pub struct AudioPlayer {
    shared: Arc<Shared>,
    /// Wakes a decoder that waits for a streamed file's bytes.
    signal: Option<Signal>,
    _sink: Sink,
}

impl std::fmt::Debug for AudioPlayer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AudioPlayer")
            .field("position", &self.position())
            .finish_non_exhaustive()
    }
}

impl AudioPlayer {
    /// Starts playing `path`'s sound from `start`.
    ///
    /// # Errors
    ///
    /// When the file cannot be opened or has no sound.
    pub fn open(path: &Path, start: Duration, volume: u8) -> Result<Self, AudioError> {
        Self::start(Origin::Path(path.to_owned()), start, volume, Wait::Opened)
    }

    /// Starts playing a file while it downloads, from `start`. It returns
    /// at once: the duration is zero until the file's header arrives, and a
    /// file without sound plays nothing.
    ///
    /// # Errors
    ///
    /// When the decoder thread or the output cannot start.
    pub fn open_stream(stream: Stream, start: Duration, volume: u8) -> Result<Self, AudioError> {
        Self::start(Origin::Stream(stream), start, volume, Wait::No)
    }

    /// Whether the decoder waits for bytes still downloading.
    pub fn is_buffering(&self) -> bool {
        self.signal.as_ref().is_some_and(Signal::is_waiting)
    }

    fn start(origin: Origin, start: Duration, volume: u8, wait: Wait) -> Result<Self, AudioError> {
        let output = Output::open();
        let (rate, channels) = output.format();
        let shared = Arc::new(Shared::new(rate, channels, start, volume));
        let (opened, is_open) = mpsc::sync_channel(1);
        let decoding = Arc::clone(&shared);
        let signal = origin.signal();
        thread::Builder::new()
            .name("audio decoder".to_owned())
            .spawn(move || decode(origin, &decoding, &opened))
            .map_err(AudioError::Thread)?;
        // Dropped on an error below, it stops the decoder.
        let mut player = Self {
            shared: Arc::clone(&shared),
            signal,
            _sink: Sink::Clock,
        };
        if wait == Wait::Opened {
            is_open.recv().map_err(|_| AudioError::Stopped)??;
        }
        player._sink = output.start(&shared)?;
        Ok(player)
    }

    /// Zero until a streamed file's header arrives.
    pub fn duration(&self) -> Duration {
        Duration::from_micros(self.shared.duration.load(Ordering::Relaxed))
    }

    pub fn position(&self) -> Duration {
        let duration = self.duration();
        let position = self.shared.position();
        if duration.is_zero() {
            position
        } else {
            position.min(duration)
        }
    }

    /// The audio clock for an accompanying video. During a seek, the old
    /// output position is stale. After audio ends, video can finish alone.
    pub fn sync_position(&self) -> Option<Duration> {
        if self.shared.seeking.load(Ordering::Acquire) || self.is_finished() {
            return None;
        }
        Some(self.position())
    }

    /// Played to the end of the file.
    pub fn is_finished(&self) -> bool {
        self.shared.is_drained.load(Ordering::Acquire) && self.shared.buffer().samples.is_empty()
    }

    /// Whether decoding reached a normal EOF rather than stopping on an error.
    pub fn reached_end(&self) -> bool {
        self.shared.reached_end.load(Ordering::Relaxed)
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

    /// Plays `speed` times as fast, from the next output block.
    pub fn set_speed(&self, speed: f32) {
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        self.shared.speed.store(speed.to_bits(), Ordering::Relaxed);
    }

    /// Sets output level as a percentage, leaving the playback clock running.
    pub fn set_volume(&self, percent: u8) {
        self.shared
            .gain
            .store(gain(percent).to_bits(), Ordering::Relaxed);
    }

    /// Plays on from `to`; the decoder starts over there.
    pub fn seek(&self, to: Duration) {
        // Change the wait predicate under the buffer mutex so a sleeping
        // decoder cannot miss the notification between checking and parking.
        let _buffer = self.shared.buffer();
        let mut seek = self.shared.seek.lock().expect("audio seek lock poisoned");
        self.shared.seeking.store(true, Ordering::Release);
        *seek = Some(to);
        drop(seek);
        self.shared.space.notify_all();
    }
}

fn gain(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        {
            let _buffer = self.shared.buffer();
            self.shared.is_closed.store(true, Ordering::Relaxed);
            self.shared.space.notify_all();
        }
        if let Some(signal) = &self.signal {
            signal.close();
        }
    }
}

/// Whether opening waits for the decoder to read the file's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    Opened,
    No,
}

/// The output, picked before the decoder starts so it resamples to it.
enum Output {
    Device {
        device: cpal::Device,
        config: cpal::SupportedStreamConfig,
    },
    Silent,
}

impl Output {
    fn open() -> Self {
        if output_is_silent() {
            return Self::Silent;
        }
        let device = crate::devices::device(crate::devices::Direction::Output);
        match device.map(|device| (device.default_output_config(), device)) {
            Some((Ok(config), device)) => Self::Device { device, config },
            Some((Err(error), _)) => {
                tracing::warn!(%error, "no audio output format: playing silently");
                Self::Silent
            }
            None => {
                tracing::warn!("no audio output: playing silently");
                Self::Silent
            }
        }
    }

    fn format(&self) -> (u32, u16) {
        match self {
            Self::Device { config, .. } => (config.sample_rate(), config.channels().max(1)),
            Self::Silent => (SILENT_RATE, SILENT_CHANNELS),
        }
    }

    fn start(self, shared: &Arc<Shared>) -> Result<Sink, AudioError> {
        if let Self::Device { device, config } = self {
            let pulling = Arc::clone(shared);
            let render = move |data: &mut [f32]| pulling.pull(data);
            match output_stream(&device, &config.config(), config.sample_format(), render)
                .and_then(|stream| stream.play().map(|()| stream).map_err(Into::into))
            {
                Ok(stream) => return Ok(Sink::Device { _stream: stream }),
                Err(error) => tracing::warn!(%error, "the audio output failed: playing silently"),
            }
        }
        let pulling = Arc::clone(shared);
        thread::Builder::new()
            .name("audio clock".to_owned())
            .spawn(move || keep_time(&pulling))
            .map_err(AudioError::Thread)?;
        Ok(Sink::Clock)
    }
}

/// The silent output: takes a tick's samples every tick until closed.
fn keep_time(shared: &Shared) {
    let frames =
        u64::from(shared.rate) * u64::try_from(SILENT_TICK.as_millis()).unwrap_or(10) / 1000;
    let mut scratch = vec![0.0; usize::try_from(frames).unwrap_or(0) * shared.channels];
    while !shared.is_closed.load(Ordering::Relaxed) {
        shared.pull(&mut scratch);
        #[cfg(test)]
        {
            *shared.ticks.0.lock().expect("silent clock lock") += 1;
            shared.ticks.1.notify_all();
        }
        thread::sleep(SILENT_TICK);
    }
}

/// The decoder thread: opens the file, says how long it is, then decodes
/// until the player closes.
fn decode(origin: Origin, shared: &Shared, opened: &SyncSender<Result<(), AudioError>>) {
    let (mut source, duration_us) = match Source::open(origin, shared) {
        Ok(source) => source,
        Err(error) => {
            if !matches!(error, AudioError::NoAudio) {
                tracing::warn!(%error, "the sound cannot open");
            }
            shared.is_drained.store(true, Ordering::Relaxed);
            // Nobody waits for a stream; it ends silent.
            let _ = opened.send(Err(error));
            return;
        }
    };
    shared.duration.store(duration_us, Ordering::Relaxed);
    let _ = opened.send(Ok(()));
    if let Err(error) = source.play(shared) {
        tracing::warn!(%error, "the sound stopped");
    }
    shared.is_drained.store(true, Ordering::Relaxed);
}

struct Source {
    input: ffmpeg::format::context::Input,
    index: usize,
    decoder: ffmpeg::decoder::Audio,
    resampler: Option<(resampling::Context, (Sample, ChannelLayout, u32))>,
    target: ChannelLayout,
}

impl Source {
    fn open(origin: Origin, shared: &Shared) -> Result<(Self, u64), AudioError> {
        ffmpeg::init().map_err(AudioError::Open)?;
        ffmpeg::log::set_level(ffmpeg::log::Level::Quiet);
        let input = origin.open().map_err(AudioError::Open)?;
        let stream = input
            .streams()
            .best(media::Type::Audio)
            .ok_or(AudioError::NoAudio)?;
        let index = stream.index();
        let decoder = codec::Context::from_parameters(stream.parameters())
            .and_then(|context| context.decoder().audio())
            .map_err(AudioError::Open)?;
        let duration_us = u64::try_from(input.duration()).unwrap_or(0);
        let channels = i32::try_from(shared.channels).unwrap_or(2);
        Ok((
            Self {
                input,
                index,
                decoder,
                resampler: None,
                target: ChannelLayout::default(channels),
            },
            duration_us,
        ))
    }

    /// Decodes into the buffer until the end or the player closes.
    fn play(&mut self, shared: &Shared) -> Result<(), ffmpeg::Error> {
        loop {
            if shared.is_closed.load(Ordering::Relaxed) {
                return Ok(());
            }
            self.seek_if_asked(shared)?;
            let mut packet = Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.index => {
                    self.decoder.send_packet(&packet)?;
                    self.drain(shared)?;
                }
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => {
                    self.decoder.send_eof()?;
                    self.drain(shared)?;
                    shared.reached_end.store(true, Ordering::Relaxed);
                    shared.is_drained.store(true, Ordering::Release);
                    // A seek may still come back from the end.
                    if !self.wait_at_end(shared) {
                        return Ok(());
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// Waits for a seek or the close at the end; true on a seek.
    fn wait_at_end(&self, shared: &Shared) -> bool {
        let mut buffer = shared.buffer();
        loop {
            if shared.is_closed.load(Ordering::Relaxed) {
                return false;
            }
            if shared
                .seek
                .lock()
                .expect("audio seek lock poisoned")
                .is_some()
            {
                shared.reached_end.store(false, Ordering::Relaxed);
                shared.is_drained.store(false, Ordering::Relaxed);
                return true;
            }
            buffer = shared
                .space
                .wait(buffer)
                .expect("audio buffer lock poisoned");
        }
    }

    fn seek_if_asked(&mut self, shared: &Shared) -> Result<(), ffmpeg::Error> {
        let request = shared.seek.lock().expect("audio seek lock poisoned").take();
        let Some(to) = request else {
            return Ok(());
        };
        let micros = i64::try_from(to.as_micros()).unwrap_or(i64::MAX);
        self.input.seek(micros, ..micros)?;
        self.decoder.flush();
        let mut buffer = shared.buffer();
        buffer.clear();
        shared.played.store(0, Ordering::Relaxed);
        shared
            .base
            .store(u64::try_from(micros).unwrap_or(0), Ordering::Relaxed);
        if shared
            .seek
            .lock()
            .expect("audio seek lock poisoned")
            .is_none()
        {
            shared.seeking.store(false, Ordering::Release);
        }
        Ok(())
    }

    fn drain(&mut self, shared: &Shared) -> Result<(), ffmpeg::Error> {
        let mut decoded = frame::Audio::empty();
        while crate::input::frame_ready(self.decoder.receive_frame(&mut decoded))? {
            let samples = self.resample(&decoded, shared.rate)?;
            push(shared, &samples);
            if shared.is_closed.load(Ordering::Relaxed) {
                break;
            }
        }
        Ok(())
    }

    /// `decoded` as interleaved f32 in the output's layout and rate.
    fn resample(&mut self, decoded: &frame::Audio, rate: u32) -> Result<Vec<f32>, ffmpeg::Error> {
        let layout = if decoded.channel_layout().is_empty() {
            ChannelLayout::default(i32::from(decoded.channels()))
        } else {
            decoded.channel_layout()
        };
        let key = (decoded.format(), layout, decoded.rate());
        let resampler = match self.resampler.take() {
            Some((context, was)) if was == key => (context, was),
            _ => (
                resampling::Context::get(
                    key.0,
                    key.1,
                    key.2,
                    Sample::F32(Type::Packed),
                    self.target,
                    rate,
                )?,
                key,
            ),
        };
        let (context, _) = self.resampler.insert(resampler);
        let mut out = frame::Audio::empty();
        context.run(decoded, &mut out)?;
        let length = out.samples() * usize::from(out.channels()) * 4;
        Ok(out.data(0)[..length.min(out.data(0).len())]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_ne_bytes(*bytes))
            .collect())
    }
}

/// Adds `samples` to the buffer, waiting while it holds enough; a seek or
/// the close drops them.
fn push(shared: &Shared, samples: &[f32]) {
    let ahead = shared.ahead();
    let mut buffer = shared.buffer();
    while buffer.samples.len() >= ahead {
        let is_moving = shared.is_closed.load(Ordering::Relaxed)
            || shared
                .seek
                .lock()
                .expect("audio seek lock poisoned")
                .is_some();
        if is_moving {
            return;
        }
        buffer = shared
            .space
            .wait(buffer)
            .expect("audio buffer lock poisoned");
    }
    buffer.samples.extend(samples);
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/tone.m4a");
    const CLIP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/clip.mp4");

    fn silent(path: &str, start: Duration) -> AudioPlayer {
        crate::silence_output();
        AudioPlayer::open(Path::new(path), start, 100).expect("the tone opens")
    }

    fn wait_until(player: &AudioPlayer, what: &str, done: impl Fn() -> bool) {
        let (ticks, wake) = &player.shared.ticks;
        let guard = ticks.lock().unwrap();
        let start = *guard;
        let (_guard, timeout) = wake
            .wait_timeout_while(guard, Duration::from_secs(10), |tick| {
                *tick == start || !done()
            })
            .unwrap();
        assert!(!timeout.timed_out(), "{what} never came");
    }

    fn assert_paused(player: &AudioPlayer) {
        player.pause();
        // Drain the in-flight callback and initial seek before comparing positions.
        wait_until(player, "paused seek", || player.sync_position().is_some());
        let held = player.position();
        wait_until(player, "paused callback", || true);
        assert_eq!(player.position(), held);
    }

    #[test]
    fn a_tone_plays_to_its_end_on_the_silent_clock() {
        let player = silent(TONE, Duration::ZERO);
        assert!((player.duration().as_secs_f32() - 1.0).abs() < 0.05);
        wait_until(&player, "the end", || player.is_finished());
        assert!(player.reached_end());
        assert!(player.position() >= Duration::from_millis(900));
    }

    #[test]
    fn a_paused_player_holds_its_place_and_a_seek_moves_it() {
        let player = silent(TONE, Duration::from_millis(500));
        assert_paused(&player);
        let held = player.position();
        assert!(held >= Duration::from_millis(400), "{held:?}");
        player.seek(Duration::from_millis(100));
        player.resume();
        wait_until(&player, "the seek", || {
            player.position() < Duration::from_millis(400)
        });
    }

    #[test]
    fn gain_scales_output_and_muting_advances_playback() {
        let player = AudioPlayer {
            shared: Arc::new(Shared::new(10, 1, Duration::ZERO, 50)),
            signal: None,
            _sink: Sink::Clock,
        };
        player
            .shared
            .buffer()
            .samples
            .extend([1.0, -0.5, 1.0, -0.5]);
        let mut output = [0.0; 2];
        player.shared.pull(&mut output);
        assert_eq!(output, [0.5, -0.25]);
        player.set_volume(0);
        player.shared.pull(&mut output);
        assert_eq!(output, [0.0, 0.0]);
        assert_eq!(player.position(), Duration::from_millis(400));
    }

    #[test]
    fn clearing_the_queue_discards_the_partial_grain_on_seek() {
        let shared = Shared::new(48000, 1, Duration::ZERO, 100);
        shared.speed.store(2_f32.to_bits(), Ordering::Relaxed);
        shared.is_drained.store(true, Ordering::Release);
        shared.buffer().samples.extend([1.; 4096]);
        let mut output = [0.; 128];
        shared.pull(&mut output);
        assert_eq!(output, [1.; 128]);
        shared.buffer().clear();
        shared.buffer().samples.extend([0.; 4096]);
        shared.pull(&mut output);
        assert_eq!(output, [0.; 128]);
    }

    #[test]
    fn accelerated_stream_preserves_pitch_across_device_blocks() {
        let shared = Shared::new(48000, 1, Duration::ZERO, 100);
        shared.speed.store(2_f32.to_bits(), Ordering::Relaxed);
        shared
            .buffer()
            .samples
            .extend((0..48000).map(|i| (i as f32 * std::f32::consts::TAU * 233. / 48000.).sin()));
        shared.is_drained.store(true, Ordering::Release);
        let mut output = vec![0.; 24000];
        for block in output.chunks_mut(256) {
            shared.pull(block);
        }
        assert_eq!(shared.position(), Duration::from_secs(1));
        assert!(shared.buffer().samples.is_empty());
        let cycles = output
            .windows(2)
            .filter(|w| w[0] <= 0. && w[1] > 0.)
            .count();
        assert!(
            cycles.abs_diff(117) <= 2,
            "{cycles} cycles in half a second"
        );
    }

    #[test]
    fn round_clock_follows_played_frames_and_releases_at_eof() {
        let player = AudioPlayer {
            shared: Arc::new(Shared::new(48000, 1, Duration::ZERO, 100)),
            signal: None,
            _sink: Sink::Clock,
        };
        let mut output = [0.; 480];
        player.shared.pull(&mut output);
        assert_eq!(player.sync_position(), Some(Duration::ZERO));
        player.shared.buffer().samples.extend([0.; 960]);
        player.shared.pull(&mut output);
        assert_eq!(player.sync_position(), Some(Duration::from_millis(10)));
        player.shared.is_drained.store(true, Ordering::Release);
        player.shared.pull(&mut output);
        assert_eq!(player.sync_position(), None);
        player.shared.is_drained.store(false, Ordering::Release);
        player.seek(Duration::ZERO);
        assert_eq!(player.sync_position(), None);
    }

    #[test]
    fn a_fast_player_advances_twice_as_far_for_the_same_output() {
        let player = AudioPlayer {
            shared: Arc::new(Shared::new(10, 1, Duration::ZERO, 100)),
            signal: None,
            _sink: Sink::Clock,
        };
        player.shared.buffer().samples.extend([0.25; 12]);
        let mut output = [0.0; 2];
        player.shared.pull(&mut output);
        assert_eq!(player.position(), Duration::from_millis(200));

        player.set_speed(2.0);
        player.shared.pull(&mut output);
        assert_eq!(player.position(), Duration::from_millis(600));
    }

    #[test]
    #[ignore = "offline benchmark; set OXIGRAM_LONG_OPUS to a synthetic clip"]
    fn offline_long_opus_buffered_playback() {
        let path = std::env::var_os("OXIGRAM_LONG_OPUS").expect("path to the Ogg Opus fixture");
        crate::silence_output();
        let player = AudioPlayer::open(Path::new(&path), Duration::ZERO, 100)
            .expect("stream the local Opus fixture");
        let duration = player.duration();
        assert!(duration > Duration::from_secs(60));
        wait_until(&player, "first audio", || {
            player.position() > Duration::ZERO
        });
        assert_paused(&player);
        let capacity = player.shared.buffer().samples.capacity() * std::mem::size_of::<f32>();
        assert!(capacity < 1_000_000, "{capacity} bytes");
        player.set_speed(2.0);
        player.seek(duration - Duration::from_secs(1));
        player.resume();
        wait_until(&player, "seek near end", || {
            player.position() >= duration - Duration::from_secs(2)
        });
        wait_until(&player, "decoder EOF", || player.is_finished());
        assert!(player.reached_end());
        eprintln!("long Opus: decoded PCM queue capacity {capacity} bytes");
    }

    #[test]
    fn a_file_without_sound_says_so() {
        crate::silence_output();
        let error = AudioPlayer::open(Path::new(CLIP), Duration::ZERO, 100).expect_err("no sound");
        assert!(matches!(error, AudioError::NoAudio), "{error:?}");
    }
}
