//! FFmpeg DirectShow lists each friendly name and then an alternate device path.
//! Prefer the path: it is unambiguous when two devices share a friendly name.
pub(super) fn input(listing: &str) -> Option<String> {
    let (mut video, mut audio) = (None, None);
    let mut previous = None;
    for line in listing.lines() {
        let Some((_, entry)) = line.split_once("] ") else {
            continue;
        };
        let entry = entry.trim();
        if let Some(name) = entry.strip_prefix("Alternative name ").and_then(quoted) {
            if let Some(kind) = previous.take() {
                let slot = if kind { &mut video } else { &mut audio };
                if !name.contains(':') {
                    *slot = Some(name);
                }
            }
        } else {
            previous = None;
            for (suffix, is_video) in [(" (video)", true), (" (audio)", false)] {
                let Some(name) = entry.strip_suffix(suffix).and_then(quoted) else {
                    continue;
                };
                let slot = if is_video { &mut video } else { &mut audio };
                if slot.is_none() {
                    if !name.contains(':') {
                        *slot = Some(name);
                    }
                    previous = Some(is_video);
                }
            }
        }
    }
    Some(format!("video={}:audio={}", video?, audio?))
}

fn quoted(value: &str) -> Option<&str> {
    value
        .strip_prefix('"')?
        .strip_suffix('"')
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pairs_devices_without_taking_a_second_or_unsupported_device() {
        let list = r#"[dshow @ 00] "USB: Cam" (video)
[dshow @ 00]   Alternative name "@device_pnp_cam"
[dshow @ 00] "USB: Cam" (video)
[dshow @ 00]   Alternative name "@device_pnp_other"
[dshow @ 00] "Микрофон (USB)" (audio)
[dshow @ 00] "unknown" (none)"#;
        assert_eq!(
            input(list).as_deref(),
            Some("video=@device_pnp_cam:audio=Микрофон (USB)")
        );
        assert_eq!(input(r#"[dshow @ 00] "Camera" (video)"#), None);
    }
}
