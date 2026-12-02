//! Account preferences for voice, music and video playback.

use serde::{Deserialize, Serialize};

/// `kSpedUpDefault`: the faster speed before one is chosen.
const SPED_UP_DEFAULT: f32 = 1.7;

/// What a speed belongs to (`voicePlaybackSpeed`, `audioPlaybackSpeed`,
/// `videoPlaybackSpeed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Voices and round videos.
    Voice,
    /// Songs.
    Audio,
    /// Videos in the viewer.
    Video,
}

/// A kind's speed: normal, or the faster one it keeps for the toggle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Speed {
    sped_up: f32,
    is_sped_up: bool,
}

impl Default for Speed {
    fn default() -> Self {
        Self {
            sped_up: SPED_UP_DEFAULT,
            is_sped_up: false,
        }
    }
}

impl Speed {
    pub(crate) fn value(self) -> f32 {
        if self.is_sped_up { self.sped_up } else { 1.0 }
    }

    /// A click on the button: normal and the faster speed swap.
    #[must_use]
    pub(crate) fn toggled(self) -> Self {
        Self {
            is_sped_up: !self.is_sped_up,
            ..self
        }
    }

    /// `speed` picked from the menu; normal keeps the faster one for later.
    #[must_use]
    pub(crate) fn chosen(self, speed: f32) -> Self {
        if is_normal(speed) {
            return Self {
                is_sped_up: false,
                ..self
            };
        }
        Self {
            sped_up: speed.clamp(media::MIN_SPEED, media::MAX_SPEED),
            is_sped_up: true,
        }
    }
}

/// `EqualSpeeds` with 1: the same to a tenth.
pub(crate) fn is_normal(speed: f32) -> bool {
    tenths(speed) == 10
}

#[expect(clippy::cast_possible_truncation, reason = "speeds are small")]
pub(crate) fn tenths(speed: f32) -> i32 {
    (speed * 10.0).round() as i32
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Repeat {
    #[default]
    Off,
    One,
    All,
}

impl Repeat {
    pub(crate) fn cycle(self) -> Self {
        match self {
            Self::Off => Self::One,
            Self::One => Self::All,
            Self::All => Self::Off,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Order {
    #[default]
    Normal,
    Reverse,
    Shuffle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toggle_keeps_the_faster_speed() {
        let speed = Speed::default();
        assert!((speed.value() - 1.0).abs() < f32::EPSILON);
        assert!((speed.toggled().value() - SPED_UP_DEFAULT).abs() < f32::EPSILON);
        let fast = speed.chosen(2.0);
        assert!((fast.value() - 2.0).abs() < f32::EPSILON);
        let normal = fast.chosen(1.0);
        assert!((normal.value() - 1.0).abs() < f32::EPSILON);
        assert!((normal.toggled().value() - 2.0).abs() < f32::EPSILON);
    }
}
