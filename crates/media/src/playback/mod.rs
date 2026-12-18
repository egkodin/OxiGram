//! Streamed and predecoded audio share the same pitch-preserving tempo processor.
mod audio;
mod player;
mod tempo;

pub use audio::{AudioError, AudioPlayer};
pub use player::Player;
