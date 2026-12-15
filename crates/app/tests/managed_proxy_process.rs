//! Exercise the real child process without credentials or Telegram traffic.

use std::io::{BufRead as _, BufReader};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_oxigram");
const PROXY_EXE: &str = env!("CARGO_BIN_EXE_oxigram-proxy");
const TIMEOUT: Duration = Duration::from_secs(8);

struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn launch() -> (Guard, SocketAddrV4, String) {
    let mut command = Command::new(PROXY_EXE);
    command
        .arg("check")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Mirror the parent's sanitized process environment. Keep runtime loaders
    // working when cargo test is invoked with a developer dependency path.
    for name in ["LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "SystemRoot", "PATH"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let child = command.spawn().expect("start the Rust helper");
    let mut child = Guard(child);
    let output = child.0.stdout.take().expect("valid helper test fixture");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(output).read_line(&mut line).map(|_| line);
        let _ = tx.send(result);
    });
    let line = rx
        .recv_timeout(TIMEOUT)
        .expect("helper readiness deadline")
        .expect("valid helper test fixture");
    let mut fields = line.split_ascii_whitespace();
    assert_eq!(fields.next(), Some("READY"));
    let port = fields
        .next()
        .expect("valid helper test fixture")
        .parse::<u16>()
        .expect("valid helper test fixture");
    let secret = fields.next().expect("valid helper test fixture").to_owned();
    assert_eq!(fields.next(), None);
    assert_eq!(secret.len(), 34);
    assert!(secret.starts_with("dd") && secret.bytes().all(|byte| byte.is_ascii_hexdigit()));
    (child, SocketAddrV4::new(Ipv4Addr::LOCALHOST, port), secret)
}

#[test]
fn helper_binds_on_loopback_and_exits_when_parent_pipe_closes() {
    let (mut child, endpoint, secret) = launch();
    let (second, other, other_secret) = launch();
    assert_ne!(other, endpoint);
    assert!(other_secret != secret, "proxy reused the startup secret");
    drop(TcpStream::connect_timeout(&endpoint.into(), TIMEOUT).expect("connect to loopback"));
    drop(child.0.stdin.take());
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.0.try_wait().expect("valid helper test fixture") {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "helper did not exit after EOF");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(TcpStream::connect_timeout(&endpoint.into(), Duration::from_millis(100)).is_err());
    drop(second);
}

#[test]
fn public_health_check_needs_no_proxy_configuration() {
    let mut child = Guard(
        Command::new(EXE)
            .arg("--check-tg-ws-proxy")
            .env("TG_PORT", "not-a-port")
            .env("NO_PROXY", "malformed:proxy:env:entry")
            .env_remove("OXIGRAM_TG_WS_PROXY")
            .env_remove("OXIGRAM_API_ID")
            .env_remove("OXIGRAM_API_HASH")
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the public health check"),
    );
    let output = child.0.stdout.take().expect("valid helper test fixture");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(output).read_line(&mut line).map(|_| line);
        let _ = tx.send(result);
    });
    let line = rx
        .recv_timeout(TIMEOUT + Duration::from_secs(2))
        .expect("valid helper test fixture")
        .expect("valid helper test fixture");
    assert!(line.starts_with("tg-ws-proxy listened on 127.0.0.1:"));
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(status) = child.0.try_wait().expect("valid helper test fixture") {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < deadline, "health check did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
}
