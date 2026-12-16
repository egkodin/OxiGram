//! Lightweight proxy subprocess; it does not link GPUI, FFmpeg or TDLib.

use std::fmt::Write as _;
use std::io::{self, Read as _, Write as _};
use tg_ws_proxy_rs::{config::Config, server};

#[derive(Clone, Copy)]
enum Mode {
    Production,
    TestDc,
    Check,
}

impl Mode {
    fn from_argument(value: Option<&str>) -> io::Result<Self> {
        match value {
            Some("production") => Ok(Self::Production),
            Some("test-dc") => Ok(Self::TestDc),
            Some("check") => Ok(Self::Check),
            _ => Err(io::Error::other("invalid local proxy launch mode")),
        }
    }

    fn config(self, secret: &str) -> io::Result<Config> {
        // Only the two official Telegram transports are configured. No
        // third-party route, domain fronting, or certificate bypass.
        let route = match self {
            Self::Production => "--pinned-upstream ws,tcp",
            Self::TestDc => concat!(
                "--pinned-upstream tcp ",
                "--dc-ip 10001:149.154.175.10 --dc-ip 10002:149.154.167.40 ",
                "--dc-ip 10003:149.154.175.117",
            ),
            // Health checks share the real listener, with WebSocket's only
            // configured destination limited to loopback and no warmup.
            Self::Check => "--pinned-upstream ws --dc-ip 2:127.0.0.1",
        };
        Config::try_from_cli_line(&format!(
            "--host 127.0.0.1 --link-ip 127.0.0.1 --port 0 --secret {secret}              --pool-size 0 --max-connections 128 --quiet {route}"
        ))
        // Do not surface clap's command/config dump: it can include the secret.
        .map_err(|_| io::Error::other("invalid local proxy configuration"))
    }
}

fn main() -> io::Result<()> {
    let mode = Mode::from_argument(std::env::args().nth(1).as_deref())?;
    let mut random = [0; 16];
    getrandom::fill(&mut random)
        .map_err(|_| io::Error::other("proxy secret could not be generated"))?;
    let mut secret = String::with_capacity(34);
    secret.push_str("dd");
    for byte in random {
        write!(secret, "{byte:02x}").expect("writing to a String does not fail");
    }
    let config = mode.config(&secret)?;
    let (parent_done, shutdown) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("local proxy lifetime".into())
        .spawn(move || {
            // The desktop never writes to the pipe. EOF (including an
            // abrupt parent exit) terminates the child even without Drop.
            let _ = io::stdin().read(&mut [0; 1]);
            let _ = parent_done.send(());
        })?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(server::run_with_listen(
            config,
            async move {
                let _ = shutdown.await;
            },
            move |info| {
                let mut stdout = io::stdout().lock();
                let result = writeln!(stdout, "READY {} {secret}", info.addr.port())
                    .and_then(|()| stdout.flush());
                if result.is_err() {
                    // The parent's read side is gone. Nothing can use this listener.
                    std::process::exit(1);
                }
            },
        ))
        .map_err(|error| io::Error::other(format!("local proxy server: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_production_mode_can_try_websocket_and_tcp() {
        use tg_ws_proxy_rs::config::UpstreamTier;
        let secret = "dd00000000000000000000000000000000";
        let production = Mode::Production.config(secret).unwrap();
        assert_eq!(
            production.pinned_upstreams,
            [UpstreamTier::Ws, UpstreamTier::Tcp]
        );
        assert!(!production.skip_tls_verify && !production.default_domains);
        let test = Mode::TestDc.config(secret).unwrap();
        assert_eq!(test.pinned_upstreams, [UpstreamTier::Tcp]);
        assert!(test.dc_target_ip(10002).is_some());
        assert!(test.dc_target_ip(2).is_none());
        let check = Mode::Check.config(secret).unwrap();
        assert_eq!(check.pinned_upstreams, [UpstreamTier::Ws]);
        assert_eq!(check.dc_target_ip(2), Some("127.0.0.1"));
        assert_eq!(check.pool_size, 0);
    }
}
