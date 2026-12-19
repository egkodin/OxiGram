use td_api::enums::SpeechRecognitionResult as Speech;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Transcript {
    Pending(String),
    Ready(String),
    Empty,
    Failed(SpeechError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechError {
    TooLong,
    RateLimited,
    Premium,
    Unavailable,
    Temporary,
    Other(i32),
}

impl From<crate::RequestError> for SpeechError {
    fn from(error: crate::RequestError) -> Self {
        error
            .td_error()
            .map_or(Self::Unavailable, |(code, message)| {
                Self::from_td(code, message)
            })
    }
}

impl SpeechError {
    fn from_td(code: i32, message: &str) -> Self {
        match message {
            "MSG_VOICE_TOO_LONG" => Self::TooLong,
            "PREMIUM_ACCOUNT_REQUIRED" | "PREMIUM_REQUIRED" => Self::Premium,
            _ if code == 429 || message.starts_with("FLOOD_WAIT_") => Self::RateLimited,
            "Message can't be transcribed" | "Message not found" => Self::Unavailable,
            _ if matches!(code, 500 | 502..=504) => Self::Temporary,
            _ => Self::Other(code),
        }
    }
}

impl super::Content {
    /// Repair a missed final update without reverting playback state or an edited caption.
    #[must_use]
    pub fn with_completed_transcript(&self, result: Transcript) -> Option<Self> {
        if matches!(result, Transcript::Pending(_))
            || (matches!(self.transcript(), Some(Transcript::Empty))
                && matches!(result, Transcript::Failed(_)))
            || matches!(self.transcript(), Some(Transcript::Ready(_)))
            || self.transcript() == Some(&result)
        {
            return None;
        }
        let mut content = self.clone();
        match &mut content {
            Self::Voice { note, .. } => note.transcript = Some(result),
            Self::VideoNote { transcript, .. } => *transcript = Some(result),
            _ => return None,
        }
        Some(content)
    }
}

impl Transcript {
    #[must_use]
    pub fn can_retry(&self) -> bool {
        matches!(self, Self::Failed(error) if *error != SpeechError::TooLong)
    }
}

impl From<Speech> for Transcript {
    fn from(result: Speech) -> Self {
        match result {
            Speech::Pending(value) => Self::Pending(value.partial_text),
            Speech::Text(value) if !value.text.trim().is_empty() => Self::Ready(value.text),
            // TDLib caches even an empty final result. A new request would return it unchanged.
            Speech::Text(_) => Self::Empty,
            Speech::Error(value) => {
                Self::Failed(SpeechError::from_td(value.error.code, &value.error.message))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_repairs_a_failed_round_without_reverting_playback_or_overwriting_newer_text() {
        use super::super::Content;
        let round = Content::VideoNote {
            media: Box::default(),
            is_viewed: true,
            transcript: Some(Transcript::Failed(SpeechError::Temporary)),
        };
        let text = Transcript::Ready("Example".into());
        let fixed = round
            .with_completed_transcript(text.clone())
            .expect("final result");
        assert_eq!(fixed.transcript(), Some(&text));
        assert!(matches!(
            fixed,
            Content::VideoNote {
                is_viewed: true,
                ..
            }
        ));
        assert!(fixed.with_completed_transcript(Transcript::Empty).is_none());
        assert!(
            round
                .with_completed_transcript(Transcript::Pending(String::new()))
                .is_none()
        );
    }

    #[test]
    fn lost_update_reconciles_terminal_error_but_not_over_a_newer_success() {
        let pending = super::super::Content::VideoNote {
            media: Box::default(),
            is_viewed: true,
            transcript: Some(Transcript::Pending("part".into())),
        };
        let failure = Transcript::Failed(SpeechError::Temporary);
        assert_eq!(
            pending
                .with_completed_transcript(failure.clone())
                .unwrap()
                .transcript(),
            Some(&failure)
        );
        for success in [Transcript::Empty, Transcript::Ready("done".into())] {
            let fresh = pending.with_completed_transcript(success).unwrap();
            assert!(fresh.with_completed_transcript(failure.clone()).is_none());
        }
    }

    #[test]
    fn distinguishes_recognition_errors_from_empty_finals() {
        for (code, message, expected) in [
            (500, "Timeout expired", SpeechError::Temporary),
            (429, "Too Many Requests", SpeechError::RateLimited),
            (400, "MSG_VOICE_TOO_LONG", SpeechError::TooLong),
            (400, "PREMIUM_ACCOUNT_REQUIRED", SpeechError::Premium),
            (400, "unknown", SpeechError::Other(400)),
        ] {
            let result: Speech = serde_json::from_value(serde_json::json!({
                "@type": "speechRecognitionResultError",
                "error": {"@type": "error", "code": code, "message": message}
            }))
            .expect("valid TDLib error");
            assert_eq!(Transcript::from(result), Transcript::Failed(expected));
        }
        assert!(!Transcript::Empty.can_retry());
        assert!(!Transcript::Failed(SpeechError::TooLong).can_retry());
    }
}
