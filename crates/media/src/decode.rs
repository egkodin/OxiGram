//! An OGG Opus voice file to 48 kHz mono samples, the way voice messages
//! are sent; tdesktop decodes them with FFmpeg (`Media::Audio`).

use std::io::{Read, Seek};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::encode::RATE;

/// Opus's largest frame: 120 ms at 48 kHz.
const MAX_FRAME: usize = 5760;
/// Maximum seconds of voice PCM ever decoded into memory. Longer clips
/// use the bounded audio decoder.
pub const PREDECODE_VOICE_SECONDS: i32 = 60;
const MAX_SAMPLES: usize = PREDECODE_VOICE_SECONDS as usize * RATE as usize;
/// Bounds Ogg packet assembly before a packet reaches the Opus decoder.
const MAX_VOICE_BYTES: u64 = 128 << 20;

#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("reading the voice file")]
    Io(#[from] std::io::Error),
    #[error("reading the OGG stream")]
    Ogg(#[from] ogg::OggReadError),
    #[error("opus decoder")]
    Opus(#[from] opus::Error),
    #[error("the file is not OGG Opus")]
    NotOpus,
    #[error("the voice is too long to decode into memory")]
    TooLong,
    #[error("the voice file is too large to decode into memory")]
    TooLarge,
}

/// A voice message's samples, ready to play.
#[derive(Debug, Clone)]
pub struct Decoded {
    pub(crate) samples: Arc<Box<[i16]>>,
}

impl Decoded {
    pub fn duration(&self) -> Duration {
        let samples = u64::try_from(self.samples.len()).unwrap_or(u64::MAX);
        Duration::from_micros(samples * 1_000_000 / u64::from(RATE))
    }
}

/// Decodes a short voice file. The actual PCM limit still applies if the
/// duration in the message metadata is missing or incorrect.
///
/// # Errors
///
/// When the file cannot be read, is not OGG Opus (some apps send MP3 or
/// M4A voices), or exceeds the short-voice limit.
pub fn decode(path: &Path) -> Result<Decoded, DecodeError> {
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > MAX_VOICE_BYTES {
        return Err(DecodeError::TooLarge);
    }
    decode_from(std::io::BufReader::new(file.take(size)), MAX_SAMPLES)
}

/// The channel count and pre-skip from the `OpusHead` packet.
fn head(packet: &[u8]) -> Result<(usize, usize), DecodeError> {
    if packet.len() < 19 || &packet[..8] != b"OpusHead" {
        return Err(DecodeError::NotOpus);
    }
    let channels = usize::from(packet[9]);
    let pre_skip = usize::from(u16::from_le_bytes([packet[10], packet[11]]));
    if !(1..=2).contains(&channels) {
        return Err(DecodeError::NotOpus);
    }
    Ok((channels, pre_skip))
}

fn decode_from<R: Read + Seek>(reader: R, max_samples: usize) -> Result<Decoded, DecodeError> {
    let mut reader = ogg::PacketReader::new(reader);
    let first = reader.read_packet()?.ok_or(DecodeError::NotOpus)?;
    let (channels, pre_skip) = head(&first.data)?;
    let layout = if channels == 2 {
        opus::Channels::Stereo
    } else {
        opus::Channels::Mono
    };
    let mut decoder = opus::Decoder::new(RATE, layout)?;
    let mut frame = vec![0_i16; MAX_FRAME * channels];
    let mut samples: Vec<i16> = Vec::new();
    let mut end = None;
    // The second packet holds the tags.
    let _ = reader.read_packet()?;
    while let Some(packet) = reader.read_packet()? {
        let count = decoder.decode(&packet.data, &mut frame, false)?;
        samples.extend(
            frame[..count * channels]
                .chunks_exact(channels)
                .map(|pair| {
                    let sum: i32 = pair.iter().map(|&sample| i32::from(sample)).sum();
                    let mean = sum / i32::try_from(channels).unwrap_or(1);
                    i16::try_from(mean).unwrap_or(0)
                }),
        );
        if samples.len() > max_samples.saturating_add(pre_skip) {
            return Err(DecodeError::TooLong);
        }
        if packet.last_in_page() {
            end = usize::try_from(packet.absgp_page()).ok();
        }
    }
    // The last granule says where the sound ends, past the encoder's padding.
    if let Some(end) = end.filter(|&end| end < samples.len()) {
        samples.truncate(end);
    }
    // Trim in place, then share the boxed allocation without copying it into an Arc slice.
    samples.drain(..pre_skip.min(samples.len()));
    Ok(Decoded {
        samples: Arc::new(samples.into_boxed_slice()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::VoiceWriter;

    /// Two seconds of a 440 Hz tone as a voice file, and its sample count.
    fn two_seconds() -> (Vec<u8>, u64) {
        let tone: Vec<f32> = (0..96_000_u32)
            .map(|index| {
                #[expect(clippy::cast_precision_loss, reason = "a test tone")]
                let time = index as f32 / 48_000.0;
                (time * 440.0 * std::f32::consts::TAU).sin() * 0.5
            })
            .collect();
        let mut writer = VoiceWriter::new(Vec::new()).expect("the encoder opens");
        writer.push(&tone).expect("writing to memory");
        let (bytes, encoded) = writer
            .finish()
            .expect("writing to memory")
            .expect("long enough");
        (bytes, encoded.samples)
    }

    #[test]
    #[ignore = "offline benchmark; set OXIGRAM_LONG_OPUS to a synthetic clip"]
    fn offline_long_opus_whole_decode() {
        let path = std::env::var_os("OXIGRAM_LONG_OPUS").expect("path to the Ogg Opus fixture");
        let file = std::fs::File::open(&path).expect("open fixture");
        let decoded = decode_from(std::io::BufReader::new(file), 100 * 60 * RATE as usize)
            .expect("decode with the previous limit");
        assert!(decoded.duration() > Duration::from_secs(60));
        let bytes = decoded.samples.len() * std::mem::size_of::<i16>();
        eprintln!("previous whole-voice PCM: {bytes} bytes");
        std::hint::black_box(decoded);
    }

    #[test]
    fn oversized_voice_files_are_rejected_before_packet_assembly() {
        let path = std::env::temp_dir().join(format!("oxigram-large-voice-{}", std::process::id()));
        let file = std::fs::File::create_new(&path).unwrap();
        file.set_len(MAX_VOICE_BYTES + 1).unwrap();
        drop(file);
        let result = decode(&path);
        std::fs::remove_file(path).unwrap();
        assert!(matches!(result, Err(DecodeError::TooLarge)));
    }

    #[test]
    fn a_voice_over_the_cap_is_too_long() {
        let (bytes, _) = two_seconds();
        let error = decode_from(std::io::Cursor::new(bytes), 48_000).expect_err("over the cap");
        assert!(matches!(error, DecodeError::TooLong), "{error}");
    }

    #[test]
    fn a_recording_decodes_to_its_length() {
        let (bytes, encoded) = two_seconds();
        let decoded =
            decode_from(std::io::Cursor::new(bytes), MAX_SAMPLES).expect("our own file decodes");
        // The encoder's 6.5 ms lookahead is not flushed at the end.
        let missing = encoded - decoded.samples.len() as u64;
        assert!(missing <= 960, "{missing} samples short");
        assert!(decoded.duration() > Duration::from_millis(1980));
        // Past the silent start the tone is there.
        let loudest = decoded.samples[48_000..]
            .iter()
            .map(|s| s.unsigned_abs())
            .max();
        assert!(loudest > Some(8_000), "{loudest:?}");
    }

    #[test]
    fn other_files_are_not_opus() {
        let error = decode_from(
            std::io::Cursor::new(b"ID3 not an ogg".to_vec()),
            MAX_SAMPLES,
        );
        assert!(error.is_err());
        assert!(matches!(head(b"OpusHead"), Err(DecodeError::NotOpus)));
    }
}
