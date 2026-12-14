//! Owns the local Flowseal subprocess and its private startup handshake.

use std::io::{self, BufRead as _, BufReader, Read as _};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use model::Environment;
use model::proxies::{Proxy, ProxyKind};

pub(crate) const PYTHON_VAR: &str = "OXIGRAM_TG_WS_PROXY_PYTHON";
const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_REPLY_BYTES: u64 = 64;

/// Keeps the child alive until the app exits. The child also watches stdin
/// for EOF, so it exits if macOS quits GPUI without dropping Rust values.
pub(crate) struct RunningProxy(Child);

pub(crate) fn launch(python: &Path, environment: Environment) -> io::Result<(RunningProxy, Proxy)> {
    let mode = match environment {
        Environment::Production => "production",
        Environment::Test => "test-dc",
    };
    RunningProxy::start(python, mode)
}

/// Verify only the local listener, with outgoing connections disabled.
pub(crate) fn check(python: &Path) -> io::Result<SocketAddrV4> {
    let (_process, endpoint) = RunningProxy::start(python, "check")?;
    Ok(SocketAddrV4::new(LOOPBACK, endpoint.port))
}

impl RunningProxy {
    pub(crate) fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        self.0.try_wait()
    }

    fn start(python: &Path, mode: &str) -> io::Result<(Self, Proxy)> {
        if !python.is_absolute() || !python.is_file() {
            return Err(io::Error::other(format!(
                "{PYTHON_VAR} must point to an absolute path to the Python executable in the proxy virtual environment"
            )));
        }
        let mut command = Command::new(python);
        command
            .args(["-I", "-B", "-c", include_str!("tg_ws_proxy.py"), mode])
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;

            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
            if let Some(root) = std::env::var_os("SystemRoot") {
                command.env("SystemRoot", root);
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
            "tg-ws-proxy did not start. Check the Python path and install the pinned tg-ws-proxy version",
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
    fn rejects_relative_executables_before_spawning() {
        assert!(launch(Path::new("python"), Environment::Production).is_err());
    }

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

    #[test]
    #[ignore = "requires the pinned Flowseal package in OXIGRAM_TG_WS_PROXY_PYTHON"]
    fn starts_the_pinned_proxy_and_closes_it_with_the_parent_pipe() {
        let python = std::env::var_os(PYTHON_VAR).expect("set the proxy Python executable");
        let (mut first, first_endpoint) =
            RunningProxy::start(python.as_ref(), "check").expect("first proxy starts");
        let (second, second_endpoint) =
            RunningProxy::start(python.as_ref(), "check").expect("second proxy starts");
        assert_ne!(first_endpoint.port, second_endpoint.port);
        assert!(
            first_endpoint.kind != second_endpoint.kind,
            "expected independent secrets"
        );

        drop(first.0.stdin.take());
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(status) = first.try_wait().expect("querying the child works") {
                assert!(status.success());
                break;
            }
            assert!(std::time::Instant::now() < deadline, "proxy still running");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(second);

        for port in [first_endpoint.port, second_endpoint.port] {
            assert!(TcpStream::connect(SocketAddrV4::new(LOOPBACK, port)).is_err());
        }
    }
}
