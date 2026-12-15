//! Owns the native loopback MTProto proxy and its private process handshake.

use std::io::{self, BufRead as _, BufReader, Read as _};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use model::Environment;
use model::proxies::{Proxy, ProxyKind};

const ENABLE_VAR: &str = "OXIGRAM_TG_WS_PROXY";

pub(crate) fn enabled() -> bool {
    matches!(std::env::var(ENABLE_VAR).as_deref(), Ok("1" | "true"))
}

const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_REPLY_BYTES: u64 = 64;

/// Keeps the child alive until the app exits. The child also watches stdin
/// for EOF, so it exits if macOS quits GPUI without dropping Rust values.
pub(crate) struct RunningProxy(Child);

pub(crate) fn launch(environment: Environment) -> io::Result<(RunningProxy, Proxy)> {
    let mode = match environment {
        Environment::Production => "production",
        Environment::Test => "test-dc",
    };
    RunningProxy::start(&helper_path()?, mode)
}

/// Verify only the local listener, with off-machine connections disabled.
pub(crate) fn check() -> io::Result<SocketAddrV4> {
    let (_process, endpoint) = RunningProxy::start(&helper_path()?, "check")?;
    Ok(SocketAddrV4::new(LOOPBACK, endpoint.port))
}

fn helper_path() -> io::Result<std::path::PathBuf> {
    let executable = std::env::current_exe()?;
    // The launcher extracts both executables side by side; a macOS bundle
    // includes both under Contents/MacOS. Never look up a bare name on PATH.
    let helper =
        executable.with_file_name(format!("oxigram-proxy{}", std::env::consts::EXE_SUFFIX));
    if !helper.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "oxigram-proxy must be installed beside OxiGram",
        ));
    }
    Ok(helper)
}

impl RunningProxy {
    pub(crate) fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        self.0.try_wait()
    }

    fn start(executable: &Path, mode: &'static str) -> io::Result<(Self, Proxy)> {
        let mut command = Command::new(executable);
        command
            .arg(mode)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // Keep only OS loader settings, never Telegram credentials or proxy config.
        #[cfg(target_os = "linux")]
        if let Some(paths) = std::env::var_os("LD_LIBRARY_PATH") {
            command.env("LD_LIBRARY_PATH", paths);
        }
        #[cfg(target_os = "macos")]
        if let Some(paths) = std::env::var_os("DYLD_LIBRARY_PATH") {
            command.env("DYLD_LIBRARY_PATH", paths);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;

            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
            for name in ["SystemRoot", "PATH"] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
        }
        let mut running = Self(command.spawn()?);
        let stdout = running
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("missing tg-ws-proxy startup pipe"))?;
        let (reply, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("tg-ws-proxy startup".into())
            .spawn(move || {
                let mut line = String::new();
                let response = BufReader::new(stdout.take(MAX_REPLY_BYTES))
                    .read_line(&mut line)
                    .and_then(|_| parse_ready(&line));
                let _ = reply.send(response);
            })?;
        let (port, secret) = result.recv_timeout(STARTUP_TIMEOUT).map_err(|error| {
            io::Error::other(format!("waiting for tg-ws-proxy startup: {error}"))
        })??;
        TcpStream::connect_timeout(
            &SocketAddrV4::new(LOOPBACK, port).into(),
            Duration::from_secs(1),
        )?;
        let endpoint = Proxy {
            server: LOOPBACK.to_string(),
            port,
            kind: ProxyKind::Mtproto { secret },
        };
        Ok((running, endpoint))
    }
}

impl Drop for RunningProxy {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn parse_ready(line: &str) -> io::Result<(u16, String)> {
    let Some((port, secret)) = line
        .strip_prefix("READY ")
        .and_then(|line| line.strip_suffix('\n'))
        .and_then(|line| line.split_once(' '))
    else {
        return Err(io::Error::other(
            "the native local proxy did not report readiness",
        ));
    };
    let port = port
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| io::Error::other("tg-ws-proxy returned an invalid port"))?;
    if secret.len() != 34
        || !secret.starts_with("dd")
        || !secret.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(io::Error::other("tg-ws-proxy returned an invalid secret"));
    }
    Ok((port, secret.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_a_complete_loopback_endpoint_reply() {
        let secret = "dd00000000000000000000000000000000";
        assert_eq!(
            parse_ready(&format!("READY 12345 {secret}\n")).expect("valid endpoint"),
            (12345, secret.to_owned())
        );
        for line in [
            format!("READY 0 {secret}\n"),
            format!("READY 65536 {secret}\n"),
            format!("READY 12345 {secret}"),
            "READY 12345 ddnot-hex\n".to_owned(),
            String::new(),
        ] {
            assert!(parse_ready(&line).is_err());
        }
    }
}
