//! oxigram: startup, the main window, and feature composition. No logic lives here.

mod client;
mod credentials;
mod database;
mod desktop;
mod device;
mod notifications;
mod paths;
mod shutdown;
mod tg_ws_proxy;
mod updates;

// TDLib permits one receiver per process, including in parallel test runs.
#[cfg(test)]
static TDLIB_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

use anyhow::Context as _;
use gpui::{App, QuitMode, SharedString};
use model::{Environment, Parameters, Secret};
use td_api::enums::{LogStream, OptionValue};
use td_api::functions::{GetOption, SetLogStream};
use td_api::types::LogStreamEmpty;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

const TEST_DC_VAR: &str = "OXIGRAM_TEST_DC";
/// `OXIGRAM_WITHHOLD_VIEWS=1` browses without reading messages, for checks on
/// a real account.
const WITHHOLD_VIEWS_VAR: &str = "OXIGRAM_WITHHOLD_VIEWS";
/// `OXIGRAM_SILENT=1` plays nothing aloud, for live checks of the players.
const SILENT_VAR: &str = "OXIGRAM_SILENT";
const SETTINGS_FILE: &str = "settings.json";

fn main() -> anyhow::Result<()> {
    install_panic_hook();
    let mut args = std::env::args().skip(1);
    let command = args.next();
    if command.as_deref() == Some("--check-tg-ws-proxy") {
        let address = tg_ws_proxy::check()?;
        println!("tg-ws-proxy listened on {address}");
        return Ok(());
    }
    init_logging()?;
    tg::execute(&SetLogStream {
        log_stream: Box::new(LogStream::Empty(LogStreamEmpty {})),
    })
    .context("disabling TDLib's native log")?;
    match command.as_deref() {
        Some("--version") => return print_version(),
        Some("--check-release-configuration") => {
            if let Some(expected) = args.next() {
                anyhow::ensure!(
                    expected == env!("CARGO_PKG_VERSION"),
                    "unexpected packaged version"
                );
            }
            return credentials::check_release_configuration()
                .map_err(|_| anyhow::anyhow!("Missing or invalid bundled Telegram configuration"));
        }
        _ => {}
    }

    if matches!(std::env::var(SILENT_VAR).as_deref(), Ok("1" | "true")) {
        media::silence_output();
    }
    let environment = environment();
    let forced_proxy = command.as_deref() == Some("--managed-proxy") || tg_ws_proxy::enabled();
    let startup = paths::data_root().and_then(|base| {
        let marker = paths::managed_proxy_preference(&base, environment);
        let preference = features::managed_proxy::Preference::read(marker, forced_proxy)
            .context("reading the built-in proxy preference")?;
        let data = paths::profile_dir(base, environment, preference.enabled());
        Ok((data, preference))
    });
    let (data, proxy_preference) = match startup {
        Ok((data, preference)) => (Ok(data), Some(preference)),
        Err(error) => (Err(SharedString::from(format!("{error:#}"))), None),
    };
    let use_managed_proxy = proxy_preference
        .as_ref()
        .is_some_and(features::managed_proxy::Preference::enabled);
    let settings = data.as_ref().ok().map(|dir| dir.join(SETTINGS_FILE));
    let profile = data.as_ref().ok().cloned();
    let app = gpui_platform::application().with_quit_mode(QuitMode::Explicit);
    app.on_reopen(desktop::show);
    app.run(move |cx: &mut App| {
        cx.set_app_identity("OxiGram.Desktop", features::APP_NAME);
        if let Err(error) = ui::init(cx) {
            tracing::error!("{error:#}");
            cx.quit();
            return;
        }
        features::init(cx);
        if let Some(preference) = proxy_preference {
            preference.install(cx);
        }
        match settings {
            Some(path) => features::load_profile(path, cx),
            None => tracing::warn!("settings unavailable because the data directory is unusable"),
        }
        // Before the window opens: windows read the zoom as they are made.
        #[cfg(target_os = "macos")]
        gpui_macos::set_interface_zoom(features::settings::interface_zoom(cx));
        shutdown::init(cx, None);
        let connecting = features::lang::tr(cx, i18n::key::lng_connecting);
        if let Err(error) = desktop::init(cx, desktop::Content::Notice(connecting)) {
            tracing::error!("{error:#}");
            shutdown::quit(cx);
            return;
        }
        cx.activate(true);
        updates::schedule(cx, profile);
        let background = cx.background_executor().clone();
        cx.spawn(async move |cx| {
            let ready = background
                .spawn(async move {
                    let credentials = credentials::from_env().map_err(|error| error.to_string())?;
                    let data = data.map_err(|error| error.to_string())?;
                    let parameters = parameters(credentials, environment, &data)
                        .map_err(|error| format!("{error:#}"))?;
                    // A configured helper must be ready before starting TDLib.
                    let proxy = use_managed_proxy
                        .then(|| tg_ws_proxy::launch(environment))
                        .transpose()
                        .map_err(|error| format!("Cannot start tg-ws-proxy: {error}"))?;
                    Ok::<_, String>((parameters, data, proxy))
                })
                .await;
            cx.update(move |cx| {
                if shutdown::is_quitting(cx) {
                    // The preparation worker may finish after Quit. Reap any
                    // helper off the UI thread, without starting a client.
                    cx.background_executor()
                        .spawn(async move { drop(ready) })
                        .detach();
                    return;
                }
                let content = match ready.and_then(|(parameters, data, proxy)| {
                    tg::Runtime::start()
                        .map(|runtime| (runtime, parameters, data, proxy))
                        .map_err(|error| format!("Cannot start TDLib: {error:#}"))
                }) {
                    Ok((runtime, mut parameters, data, proxy)) => {
                        if let Some(device_model) = features::settings::custom_device_model(cx) {
                            parameters.device_model = device_model;
                        }
                        let proxy = proxy.map(|(process, endpoint)| {
                            client::watch_proxy(process, cx);
                            endpoint
                        });
                        desktop::Content::Signed(client::start(
                            runtime, parameters, data, proxy, cx,
                        ))
                    }
                    Err(notice) => {
                        tracing::error!("cannot start a Telegram connection");
                        desktop::Content::Notice(notice.into())
                    }
                };
                desktop::set_content(cx, content);
            });
        })
        .detach();
    });
    Ok(())
}

/// `OXIGRAM_TEST_DC=1` uses Telegram's test servers (separate accounts).
fn environment() -> Environment {
    match std::env::var(TEST_DC_VAR).as_deref() {
        Ok("1" | "true") => Environment::Test,
        _ => Environment::Production,
    }
}

fn parameters(
    credentials: credentials::ApiCredentials,
    environment: Environment,
    data: &std::path::Path,
) -> anyhow::Result<Parameters> {
    paths::create_private(data)
        .with_context(|| format!("creating the data directory {}", data.display()))?;
    let path = |name: &str| data.join(name).to_string_lossy().into_owned();
    let (device_model, system_version) = device::describe();
    Ok(Parameters {
        environment,
        database_directory: path(paths::DATABASE_DIR),
        files_directory: path(paths::FILES_DIR),
        language_pack_database: path(paths::LANGUAGE_PACKS),
        api_id: credentials.id,
        api_hash: Secret::new(credentials.hash),
        system_language: paths::system_language(),
        device_model,
        system_version,
        application_version: env!("CARGO_PKG_VERSION").to_owned(),
        views: match std::env::var(WITHHOLD_VIEWS_VAR).as_deref() {
            Ok("1" | "true") => model::Views::Withhold,
            _ => model::Views::Report,
        },
    })
}

/// Prints the oxigram and TDLib versions; launching the binary directly checks
/// that it finds `libtdjson` on its own.
fn print_version() -> anyhow::Result<()> {
    let version = tg::execute(&GetOption {
        name: "version".to_owned(),
    })
    .context("reading TDLib's version")?;
    let OptionValue::String(version) = version else {
        anyhow::bail!("TDLib returned a non-string version");
    };
    println!(
        "OxiGram {} (TDLib {})",
        env!("CARGO_PKG_VERSION"),
        version.value
    );
    Ok(())
}

fn install_panic_hook() {
    // A panic payload or thread name can contain message text or a local path.
    std::panic::set_hook(Box::new(|info| {
        use std::io::Write as _;
        let mut stderr = std::io::stderr().lock();
        if let Some(location) = info.location() {
            let name = location
                .file()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("unknown");
            let _ = writeln!(stderr, "OxiGram panicked at {name}:{}", location.line());
        } else {
            let _ = writeln!(stderr, "OxiGram panicked");
        }
    }));
}

fn init_logging() -> anyhow::Result<()> {
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .with_env_var("OXIGRAM_LOG")
        .from_env_lossy();
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(|error| anyhow::anyhow!(error))
        .context("initializing logging")
}

#[cfg(test)]
mod panic_tests {
    #[test]
    fn diagnostic_omits_panic_payload() {
        const CHILD: &str = "OXIGRAM_PANIC_HOOK_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            super::install_panic_hook();
            panic!("private fixture payload");
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "panic_tests::diagnostic_omits_panic_payload",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("OxiGram panicked at main.rs:"));
        assert!(!stderr.contains("private fixture payload"));
        assert!(!stderr.contains(env!("CARGO_MANIFEST_DIR")));
    }
}
