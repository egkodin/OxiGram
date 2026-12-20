//! Stages replacements beside the running package so installation can rename
//! the application on the same volume after shutdown.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context as _, ensure};
use semver::Version;
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;

use super::{quiet_command, releases::Update};

const MARKER_MAGIC: &str = "OxiGram package 1";
const MAX_MARKER: u64 = 256_000;

#[derive(Clone, Copy)]
enum Layout {
    Mac,
    Linux,
    Windows,
}

impl Layout {
    fn current() -> Option<Self> {
        match std::env::consts::OS {
            "macos" => Some(Self::Mac),
            "linux" => Some(Self::Linux),
            "windows" if std::env::consts::ARCH == "x86_64" => Some(Self::Windows),
            _ => None,
        }
    }

    fn zip_suffix(self, arch: &str, launched: bool) -> Option<&'static str> {
        match (self, arch, launched) {
            (Self::Mac, "aarch64", false) => Some("macos-arm64-app.zip"),
            (Self::Linux, "x86_64", true) => Some("linux-x86_64.zip"),
            (Self::Windows, "x86_64", true) => Some("windows-x86_64.zip"),
            // Never install a single executable over a directory or vice versa.
            _ => None,
        }
    }

    fn launcher_entry(self, version: &Version) -> Option<String> {
        match self {
            Self::Linux => Some(format!("OxiGram-{version}-linux-x86_64")),
            Self::Windows => Some(format!("OxiGram-{version}-windows-x86_64.exe")),
            Self::Mac => None,
        }
    }

    fn marker(self) -> &'static str {
        match self {
            Self::Mac => "Contents/Resources/OxiGram.package",
            Self::Linux | Self::Windows => "OxiGram.package",
        }
    }

    fn executable(self) -> &'static str {
        match self {
            Self::Mac => "Contents/MacOS/OxiGram",
            Self::Linux => "oxigram",
            Self::Windows => "oxigram.exe",
        }
    }

    fn package_root(self, exe: &Path) -> Option<&Path> {
        let root = exe
            .ancestors()
            .nth(if matches!(self, Self::Mac) { 3 } else { 1 })?;
        (exe == root.join(self.executable())).then_some(root)
    }
}

#[derive(Clone)]
struct Launcher {
    path: PathBuf,
    pid: u32,
}

impl Launcher {
    fn current() -> Option<Self> {
        let path = PathBuf::from(std::env::var_os(oxigram_package::LAUNCHER_PATH)?);
        let pid = std::env::var(oxigram_package::LAUNCHER_PID)
            .ok()?
            .parse()
            .ok()?;
        let file = fs::symlink_metadata(&path).ok()?;
        (path.is_absolute() && file.is_file() && pid != 0).then_some(Self { path, pid })
    }
}

#[derive(Clone)]
pub(super) struct Package {
    root: PathBuf,
    layout: Layout,
    launcher: Option<Launcher>,
    pub(super) version: Version,
}

impl Package {
    pub(super) fn current() -> Option<Self> {
        let layout = Layout::current()?;
        let exe = std::env::current_exe().ok()?;
        let root = layout.package_root(&exe)?;
        if root.parent().is_none() || (matches!(layout, Layout::Mac) && !root.is_dir()) {
            return None;
        }
        let version = Version::parse(env!("CARGO_PKG_VERSION")).ok()?;
        let marker = read_marker(layout, root).ok()?;
        (marker.lines().nth(1)? == version.to_string()).then_some(Self {
            root: root.to_owned(),
            layout,
            launcher: Launcher::current(),
            version,
        })
    }

    pub(super) fn suffix(&self) -> Option<&'static str> {
        self.layout
            .zip_suffix(std::env::consts::ARCH, self.launcher.is_some())
    }

    pub(super) fn prepare(
        &self,
        update: &Update,
        profile: Option<&Path>,
        report: impl FnMut(features::update_ui::Phase),
    ) -> anyhow::Result<Prepared> {
        let replaced = self
            .launcher
            .as_ref()
            .map_or(self.root.as_path(), |launcher| &launcher.path);
        let fingerprint = if self.launcher.is_some() {
            ensure!(
                fs::symlink_metadata(replaced)?.is_file(),
                "the installed executable was moved"
            );
            let mut hash = Sha256::new();
            std::io::copy(&mut fs::File::open(replaced)?, &mut hash)?;
            Some(format!("{:x}", hash.finalize()))
        } else {
            validate(self.layout, &self.root, &self.version)?;
            None
        };
        if let Some(profile) = profile {
            let profile = profile
                .canonicalize()
                .unwrap_or_else(|_| profile.to_owned());
            ensure!(
                !profile.starts_with(self.root.canonicalize()?),
                "the account profile is inside the application folder"
            );
        }
        let parent = replaced
            .parent()
            .context("the installation has no parent directory")?;
        let temporary = tempfile::Builder::new()
            .prefix(".oxigram-update-")
            .tempdir_in(parent)
            .context("creating a staging folder beside OxiGram")?;
        let staging = temporary.path();
        let archive_path = staging.join("download.zip");
        let archive = update.download(&archive_path, report)?;
        let (incoming, executable) = if self.launcher.is_some() {
            let name = self
                .layout
                .launcher_entry(&update.version)
                .context("expected a standalone ZIP for this platform")?;
            let path = staging.join(if cfg!(windows) {
                "incoming.exe"
            } else {
                "incoming"
            });
            oxigram_package::unpack_launcher(archive, &name, &path)?;
            (path.clone(), path)
        } else {
            ensure!(
                matches!(self.layout, Layout::Mac),
                "expected a macOS application ZIP"
            );
            oxigram_package::unpack(archive, staging, "OxiGram.app", true)?;
            let incoming = staging.join("OxiGram.app");
            validate(self.layout, &incoming, &update.version)?;
            let executable = incoming.join(self.layout.executable());
            (incoming, executable)
        };
        fs::remove_file(archive_path)?;

        #[cfg(target_os = "macos")]
        {
            let mut verify = quiet_command("/usr/bin/codesign");
            verify.args(["--verify", "--deep", "--strict"]);
            if let Some(team) = option_env!("OXIGRAM_MACOS_TEAM_ID").filter(|id| !id.is_empty()) {
                ensure!(
                    team.len() == 10
                        && team
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
                    "invalid macOS publisher team"
                );
                verify.arg(format!(
                    r#"-R=anchor apple generic and certificate leaf[subject.OU] = "{team}""#
                ));
            }
            ensure!(
                verify
                    .arg(&incoming)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()?
                    .success(),
                "the downloaded app failed its code-signature check"
            );
        }

        ensure!(
            quiet_command(executable)
                .current_dir(staging)
                .env_remove("OXIGRAM_API_ID")
                .env_remove("OXIGRAM_API_HASH")
                .env_remove("DYLD_LIBRARY_PATH")
                .env_remove("LD_LIBRARY_PATH")
                .arg("--check-release-configuration")
                .arg(update.version.to_string())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?
                .success(),
            "the downloaded app failed its launch check"
        );
        Ok(Prepared {
            temporary,
            incoming,
            package: self.clone(),
            fingerprint,
        })
    }
}

pub(super) struct Prepared {
    temporary: TempDir,
    incoming: PathBuf,
    package: Package,
    fingerprint: Option<String>,
}

impl Prepared {
    pub(super) fn launch(self) -> anyhow::Result<()> {
        let stage = self.temporary.path();
        let mut installer = installer_command();
        let (root, exe) = if let Some(launcher) = &self.package.launcher {
            installer
                .env("OXIGRAM_UPDATE_LAUNCHER_PID", launcher.pid.to_string())
                .env(
                    "OXIGRAM_UPDATE_FINGERPRINT",
                    self.fingerprint.as_deref().unwrap_or_default(),
                );
            (launcher.path.as_path(), launcher.path.as_path())
        } else {
            installer.env_remove("OXIGRAM_UPDATE_LAUNCHER_PID");
            (
                &*self.package.root,
                Path::new(self.package.layout.executable()),
            )
        };
        installer
            .current_dir(root.parent().context("the installation has no parent")?)
            .env("OXIGRAM_UPDATE_PID", std::process::id().to_string())
            .env("OXIGRAM_UPDATE_ROOT", root)
            .env("OXIGRAM_UPDATE_INCOMING", &self.incoming)
            .env("OXIGRAM_UPDATE_STAGE", stage)
            .env("OXIGRAM_UPDATE_MARKER", self.package.layout.marker())
            .env("OXIGRAM_UPDATE_FROM", self.package.version.to_string())
            .env("OXIGRAM_UPDATE_EXE", exe)
            .env("OXIGRAM_UPDATE_WORKDIR", std::env::current_dir()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("starting the installer")?;
        // The installer owns the stage once it has started.
        let _ = self.temporary.keep();
        Ok(())
    }
}

#[cfg(unix)]
fn installer_command() -> std::process::Command {
    let mut command = quiet_command("/bin/sh");
    command.args(["-c", include_str!("install.sh")]);
    command
}

#[cfg(windows)]
fn installer_command() -> std::process::Command {
    use base64::Engine as _;

    let text: Vec<u8> = include_str!("install.ps1")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut command = quiet_command("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(base64::engine::general_purpose::STANDARD.encode(text));
    command
}

fn read_marker(layout: Layout, root: &Path) -> anyhow::Result<String> {
    let marker = root.join(layout.marker());
    let md = fs::symlink_metadata(&marker)?;
    ensure!(
        md.is_file() && md.len() <= MAX_MARKER,
        "invalid package marker"
    );
    let text = fs::read_to_string(marker)?;
    ensure!(
        text.lines().next() == Some(MARKER_MAGIC),
        "unexpected package marker"
    );
    Ok(text)
}

fn validate(layout: Layout, root: &Path, expected: &Version) -> anyhow::Result<()> {
    ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        "installation is not a real directory"
    );
    let marker = read_marker(layout, root)?;
    let mut lines = marker.lines().skip(1);
    let version = expected.to_string();
    ensure!(
        lines.next() == Some(version.as_str()),
        "unexpected packaged version"
    );
    ensure!(
        fs::symlink_metadata(root.join(layout.executable()))?.is_file(),
        "package executable is missing"
    );
    if !matches!(layout, Layout::Mac) {
        let expected_files: BTreeSet<&str> = lines.collect();
        ensure!(!expected_files.is_empty(), "package inventory is missing");
        let mut actual = BTreeSet::new();
        inventory(root, root, &mut actual)?;
        ensure!(
            actual.iter().map(String::as_str).eq(expected_files),
            "the portable folder contains modified or additional files"
        );
    }
    Ok(())
}

fn inventory(root: &Path, dir: &Path, paths: &mut BTreeSet<String>) -> anyhow::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        ensure!(
            file_type.is_file() || file_type.is_dir(),
            "unexpected package entry"
        );
        ensure!(
            paths.len() < oxigram_package::MAX_ENTRIES,
            "too many entries in the package"
        );
        let relative = path
            .strip_prefix(root)?
            .to_str()
            .context("invalid local path")?;
        paths.insert(format!("./{}", relative.replace('\\', "/")));
        if file_type.is_dir() {
            inventory(root, &path, paths)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_updates_keep_the_installation_type() {
        assert_eq!(
            Layout::Mac.zip_suffix("aarch64", false),
            Some("macos-arm64-app.zip")
        );
        assert_eq!(
            Layout::Linux.zip_suffix("x86_64", true),
            Some("linux-x86_64.zip")
        );
        assert_eq!(
            Layout::Windows.zip_suffix("x86_64", true),
            Some("windows-x86_64.zip")
        );
        assert!(Layout::Mac.zip_suffix("aarch64", true).is_none());
        assert!(Layout::Linux.zip_suffix("x86_64", false).is_none());
        assert!(Layout::Windows.zip_suffix("x86_64", false).is_none());
        assert!(Layout::Mac.zip_suffix("x86_64", false).is_none());
        let version = Version::new(0, 1, 3);
        assert_eq!(
            Layout::Linux.launcher_entry(&version).as_deref(),
            Some("OxiGram-0.1.3-linux-x86_64")
        );
        assert_eq!(
            Layout::Windows.launcher_entry(&version).as_deref(),
            Some("OxiGram-0.1.3-windows-x86_64.exe")
        );
    }

    #[test]
    fn a_portable_package_is_only_replaced_if_its_inventory_matches() {
        let temp = tempfile::tempdir().unwrap();
        let version = Version::new(1, 2, 3);
        fs::write(temp.path().join("oxigram"), "").unwrap();
        fs::write(
            temp.path().join("OxiGram.package"),
            format!("{MARKER_MAGIC}\n{version}\n./OxiGram.package\n./oxigram\n"),
        )
        .unwrap();
        assert!(validate(Layout::Linux, temp.path(), &version).is_ok());
        fs::write(temp.path().join("personal.txt"), "preserve me").unwrap();
        assert!(validate(Layout::Linux, temp.path(), &version).is_err());
        assert!(temp.path().join("personal.txt").is_file());
    }
    #[cfg(unix)]
    #[test]
    fn standalone_update_preserves_neighbors_and_rolls_back_on_launch_failure() {
        use std::os::unix::fs::PermissionsExt as _;
        use std::process::Command;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("OxiGram with spaces");
        let neighbor = directory.path().join("personal.txt");
        let previous = b"#!/bin/sh\nexit 0\n";
        let updated = b"#!/bin/sh\nsleep 0.7\n: > \"$OXIGRAM_UPDATE_READY\"\nsleep 1\n";
        fs::write(&neighbor, "keep").unwrap();

        for (candidate, fingerprint, expected) in [
            (&b"#!/bin/sh\nexit 1\n"[..], true, &previous[..]),
            (&updated[..], false, &previous[..]),
            (&updated[..], true, &updated[..]),
        ] {
            fs::write(&root, previous).unwrap();
            fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
            let stage = directory.path().join("stage");
            fs::create_dir(&stage).unwrap();
            let incoming = stage.join("incoming");
            fs::write(&incoming, candidate).unwrap();
            fs::set_permissions(&incoming, fs::Permissions::from_mode(0o755)).unwrap();

            let mut exited = Command::new("true").spawn().unwrap();
            assert!(exited.wait().unwrap().success());
            let pid = exited.id().to_string();
            let fingerprint = if fingerprint {
                format!("{:x}", Sha256::digest(previous))
            } else {
                String::new()
            };
            let status = installer_command()
                .env("OXIGRAM_UPDATE_ROOT", &root)
                .env("OXIGRAM_UPDATE_EXE", &root)
                .env("OXIGRAM_UPDATE_STAGE", &stage)
                .env("OXIGRAM_UPDATE_INCOMING", &incoming)
                .env("OXIGRAM_UPDATE_PID", &pid)
                .env("OXIGRAM_UPDATE_LAUNCHER_PID", &pid)
                .env("OXIGRAM_UPDATE_FINGERPRINT", &fingerprint)
                .env("OXIGRAM_UPDATE_WORKDIR", directory.path())
                .env("OXIGRAM_UPDATE_MARKER", "OxiGram.package")
                .status()
                .unwrap();
            assert_eq!(status.success(), fingerprint.len() == 64);
            assert_eq!(fs::read(&root).unwrap(), expected);
            assert_eq!(fs::read_to_string(&neighbor).unwrap(), "keep");
            assert!(!stage.exists());
        }
    }
}
