//! Native capture on macOS and FFmpeg on other platforms. Both send
//! mirrored BGRA previews and write a masked square H.264/AAC video.
use std::io::{self, Read, Write};
#[cfg(any(test, not(target_os = "macos")))]
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(any(windows, test))]
mod dshow;

pub(super) const LIMIT: Duration = Duration::from_secs(60);

// TDLib requires the encoded MP4 itself to contain no picture outside the
// visible circle. Mask both luma and chroma before compression.
const ROUND_FILTER: &str = concat!(
    "scale=384:384:force_original_aspect_ratio=increase,crop=384:384,setsar=1,fps=30,format=yuv420p,",
    "geq=lum='if(lte(hypot(X-W/2,Y-H/2),W/2-2),lum(X,Y),16)':",
    "cb='if(lte(hypot(X-W/2,Y-H/2),W/2-1),cb(X,Y),128)':",
    "cr='if(lte(hypot(X-W/2,Y-H/2),W/2-1),cr(X,Y),128)'",
);

pub(super) struct Camera {
    process: Process,
    directory: tempfile::TempDir,
    preview: Arc<Mutex<Option<image::RgbaImage>>>,
}

struct Process(Child);

#[cfg(any(test, not(target_os = "macos")))]
fn executable() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os("OXIGRAM_FFMPEG_BIN") {
        let path = PathBuf::from(path);
        if path.is_absolute() && path.is_file() {
            return Ok(path);
        }
        return Err(io::ErrorKind::NotFound.into());
    }
    #[cfg(windows)]
    {
        let sibling = std::env::current_exe()?.with_file_name("ffmpeg.exe");
        sibling
            .is_file()
            .then_some(sibling)
            .ok_or(io::ErrorKind::NotFound.into())
    }
    #[cfg(not(windows))]
    [
        "/opt/homebrew/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
        "/usr/bin/ffmpeg",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .ok_or(io::ErrorKind::NotFound.into())
}

#[cfg(not(target_os = "macos"))]
fn capture_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
        .env_remove("OXIGRAM_API_ID")
        .env_remove("OXIGRAM_API_HASH")
        .env_remove("FFREPORT");
    command
}

#[cfg(not(target_os = "macos"))]
fn inputs(command: &mut Command) -> io::Result<()> {
    if cfg!(target_os = "linux") {
        command.args([
            "-f",
            "v4l2",
            "-i",
            "/dev/video0",
            "-f",
            "pulse",
            "-i",
            "default",
        ]);
    } else {
        #[cfg(windows)]
        {
            let device = match std::env::var_os("OXIGRAM_DSHOW_INPUT") {
                Some(device) => device,
                None => {
                    let devices = capture_command(command.get_program())
                        .args([
                            "-hide_banner",
                            "-list_devices",
                            "true",
                            "-f",
                            "dshow",
                            "-i",
                            "dummy",
                        ])
                        .stdin(Stdio::null())
                        .output()?;
                    // DirectShow returns a nonzero status even for a successful listing.
                    dshow::input(&String::from_utf8_lossy(&devices.stderr))
                        .ok_or(io::ErrorKind::NotFound)?
                        .into()
                }
            };
            command.args(["-f", "dshow", "-i"]).arg(device);
        }
        #[cfg(not(windows))]
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(())
}

fn encoder() -> &'static [&'static str] {
    if cfg!(windows) && std::env::var_os("OXIGRAM_FFMPEG_BIN").is_none() {
        &["-c:v", "libopenh264", "-b:v", "650k"]
    } else {
        &[
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-tune",
            "zerolatency",
            "-crf",
            "23",
        ]
    }
}

/// Prepare the native encoder while the button is down. Clicking to
/// change mode drops this task without ever asking for sensor access.
pub(super) struct Pending {
    #[cfg(target_os = "macos")]
    prepared: io::Result<Camera>,
}

impl Pending {
    pub(super) fn prepare() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            prepared: std::env::current_exe().and_then(|exe| {
                Camera::spawn(Command::new(exe.with_file_name("oxigram-camera")), None)
            }),
        }
    }

    pub(super) fn begin(self) -> io::Result<Camera> {
        #[cfg(target_os = "macos")]
        {
            self.prepared?.begin_recording()
        }
        #[cfg(not(target_os = "macos"))]
        Camera::start()
    }
}

impl Camera {
    #[cfg(target_os = "macos")]
    fn begin_recording(mut self) -> io::Result<Self> {
        self.process
            .0
            .stdin
            .as_mut()
            .ok_or(io::ErrorKind::BrokenPipe)?
            .write_all(b"record\n")?;
        Ok(self)
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn start() -> io::Result<Self> {
        let mut command = capture_command(executable()?);
        inputs(&mut command)?;
        let audio = if cfg!(target_os = "linux") {
            "1:a:0"
        } else {
            "0:a:0"
        };
        Self::spawn(command, Some(audio))
    }

    fn spawn(mut command: Command, ffmpeg_audio: Option<&str>) -> io::Result<Self> {
        // AVAssetWriter creates the output itself. A private directory
        // prevents another process substituting a file before it opens.
        let mut builder = tempfile::Builder::new();
        builder.prefix("oxigram-round-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let directory = builder.tempdir()?;
        let file = directory.path().join("round.mp4");
        if let Some(audio) = ffmpeg_audio {
            command
                .args([
                    "-map",
                    "0:v:0",
                    "-map",
                    audio,
                    "-t",
                    "60",
                    "-vf",
                    ROUND_FILTER,
                ])
                .args(encoder())
                .args([
                    "-af",
                    "aresample=async=1:first_pts=0",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-ac",
                    "1",
                    "-b:a",
                    "64k",
                    "-movflags",
                    "+faststart",
                    "-y",
                ])
                .arg(&file)
                // Keep only the most recent preview frame.
                .args([
                    "-map",
                    "0:v:0",
                    "-an",
                    "-t",
                    "60",
                    "-vf",
                    "fps=30,scale=384:384:force_original_aspect_ratio=increase,crop=384:384,hflip",
                    "-pix_fmt",
                    "bgra",
                    "-f",
                    "rawvideo",
                    "-threads:v",
                    "1",
                    "-flush_packets",
                    "1",
                    "pipe:1",
                ]);
        } else {
            command.arg(&file);
        }
        let child = command
            .env_remove("OXIGRAM_API_ID")
            .env_remove("OXIGRAM_API_HASH")
            .env_remove("FFREPORT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut process = Process(child);
        let mut pipe = process.0.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let preview = Arc::new(Mutex::new(None));
        let latest = Arc::clone(&preview);
        // Keep draining even when the window is hidden so the encoder never
        // waits for a UI frame. Closing the process also closes this pipe.
        std::thread::Builder::new()
            .name("round-preview".into())
            .spawn(move || {
                loop {
                    let mut frame = image::RgbaImage::new(384, 384);
                    if pipe.read_exact(frame.as_mut()).is_err() {
                        break;
                    }
                    if let Ok(mut slot) = latest.lock() {
                        *slot = Some(frame);
                    }
                }
            })?;
        Ok(Self {
            process,
            directory,
            preview,
        })
    }

    pub(super) fn take_frame(&self) -> Option<image::RgbaImage> {
        self.preview.try_lock().ok()?.take()
    }

    pub(super) fn failed(&mut self) -> bool {
        match self.process.0.try_wait() {
            Ok(None) => false,
            Ok(Some(status)) => !status.success(),
            Err(_) => true,
        }
    }

    pub(super) fn finish(mut self) -> io::Result<(tempfile::TempDir, Duration)> {
        if let Some(mut stdin) = self.process.0.stdin.take() {
            let _ = stdin.write_all(b"q\n");
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.process.0.try_wait()? {
                if !status.success() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                break;
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let duration = media::round_duration(&self.directory.path().join("round.mp4"))
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok((self.directory, duration))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires FFmpeg with lavfi and libx264"]
    fn synthetic_round_cancel() -> io::Result<()> {
        let mut command = Command::new(executable()?);
        command.args([
            "-re",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x480:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=217",
        ]);
        let camera = Camera::spawn(command, Some("1:a:0"))?;
        let path = camera.directory.path().to_path_buf();
        drop(camera);
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    #[ignore = "requires FFmpeg with lavfi and libx264"]
    fn synthetic_round() -> io::Result<()> {
        let mut command = Command::new(executable()?);
        command.args([
            "-f",
            "lavfi",
            "-i",
            "color=white:size=640x480:rate=30:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=217:duration=2",
        ]);
        let mut camera = Camera::spawn(command, Some("1:a:0"))?;
        assert!(camera.process.0.wait()?.success());
        assert_eq!(
            camera.take_frame().map(|frame| frame.dimensions()),
            Some((384, 384))
        );
        let (file, duration) = camera.finish()?;
        assert_eq!(duration.as_secs(), 2);
        let frame = Command::new(executable()?)
            .args(["-loglevel", "error", "-i"])
            .arg(file.path().join("round.mp4"))
            .args([
                "-frames:v",
                "1",
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                "-threads:v",
                "1",
                "-flush_packets",
                "1",
                "pipe:1",
            ])
            .output()?;
        assert!(frame.status.success());
        assert_eq!(frame.stdout.len(), 384 * 384);
        assert!(frame.stdout[192 * 384 + 192] > 240);
        for index in [0, 383, 383 * 384, 384 * 384 - 1] {
            assert!(frame.stdout[index] < 10);
        }
        let path = file.path().to_path_buf();
        drop(file);
        assert!(!path.exists());
        Ok(())
    }
}
