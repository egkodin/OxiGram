# Build and release

## Build from source

Install Rust with [rustup](https://rustup.rs/) and run the commands below from
the repository root. The TDLib and FFmpeg scripts build the pinned dependencies
for your platform.

### Linux

Ubuntu 24.04 example:

```bash
sudo apt update
sudo apt install build-essential clang libclang-dev cmake ninja-build gperf \
  zlib1g-dev libssl-dev libasound2-dev libfontconfig-dev libglib2.0-dev \
  libva-dev libvulkan1 libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev \
  libzstd-dev meson nasm pkg-config curl
bash scripts/build-tdlib.sh
ffmpeg_dir="$HOME/.cache/oxigram-ffmpeg"
bash scripts/build-ffmpeg.sh "$ffmpeg_dir"
export PKG_CONFIG_PATH="$ffmpeg_dir/lib/pkgconfig"
```

### Windows

Use the x64 MSVC Rust toolchain and Visual Studio Build Tools with the C++
workload and Windows SDK. Install CMake, LLVM, vcpkg, and MSYS2. Run MSYS2 Bash
from the x64 Visual Studio developer environment with the MSVC tools on
`PATH`. The FFmpeg build also needs Meson, Ninja, NASM, Make, and pkg-config.

```bash
export VCPKG_ROOT="<path to vcpkg>"
"$VCPKG_ROOT/vcpkg.exe" install gperf:x64-windows openssl:x64-windows zlib:x64-windows
export OXIGRAM_TDLIB_DIR="$(cygpath -m "$HOME/.cache/oxigram-tdlib")"
bash scripts/build-tdlib.sh "$OXIGRAM_TDLIB_DIR"
ffmpeg_dir="$(cygpath -m "$HOME/.cache/oxigram-ffmpeg")"
bash scripts/build-ffmpeg.sh "$ffmpeg_dir"
export PKG_CONFIG_PATH="$ffmpeg_dir/lib/pkgconfig"
```

### macOS

Install the Xcode command-line tools and use [Homebrew](https://brew.sh/) for
the native dependencies:

```bash
xcode-select --install
brew install cmake ninja gperf openssl@3 meson pkgconf
bash scripts/build-tdlib.sh
ffmpeg_dir="$HOME/.cache/oxigram-ffmpeg"
bash scripts/build-ffmpeg.sh "$ffmpeg_dir"
export PKG_CONFIG_PATH="$ffmpeg_dir/lib/pkgconfig"
```

For a local `.app`, install the Metal Toolchain with
`xcodebuild -downloadComponent MetalToolchain` and run
`OXIGRAM_FFMPEG_DIR="$ffmpeg_dir" bash scripts/build-macos-app.sh`. Move any
existing `target/OxiGram.app` before packaging. Linux and Windows releases ship as ZIPs.

## Run from source

Obtain an API ID and hash from [Telegram's developer portal](https://my.telegram.org/).
Put these assignments in a local `.env` at the repository root and replace
the placeholders. Git ignores this file.

```dotenv
OXIGRAM_API_ID=your_numeric_api_id
OXIGRAM_API_HASH=your_api_hash
```

In the same shell you used to set up the native dependencies, load the
credentials and start the client:

```bash
(
  set -a
  . ./.env
  set +a
  cargo run --locked -p oxigram --features runtime-shaders,media/static-ffmpeg
)
```

## Optional local tg-ws-proxy

OxiGram can launch [Flowseal tg-ws-proxy](https://github.com/Flowseal/tg-ws-proxy)
and configure TDLib for each account. This is a separate Python process.
The adapter uses internal APIs from version 1.12.0, so install the pinned
commit in a virtual environment. For macOS, use Python 3.13 and the build
environment above.

```bash
venv="$HOME/.venvs/oxigram-tg-ws-proxy"
python3.13 -m venv "$venv"
"$venv/bin/python" -m pip install \
  'tg-ws-proxy @ git+https://github.com/Flowseal/tg-ws-proxy.git@3fc8b9ee984fc36f52d59b2323735dc8d681864d'
export OXIGRAM_TG_WS_PROXY_PYTHON="$venv/bin/python"
cargo run --locked -p oxigram --features runtime-shaders,media/static-ffmpeg -- --check-tg-ws-proxy
```

The check opens a temporary loopback listener, prints its address and exits.
It needs no API credentials and does not test connectivity to Telegram.
If startup fails, check the absolute Python path and the installed version.

With the variable exported, repeat [Run from source](#run-from-source).
The managed profile lives under `tg-ws-proxy/` in the data directory,
including when you set `OXIGRAM_DATA_DIR`. Sign in and configure the local
passcode separately for that profile. TDLib remembers its selected proxy,
so this keeps the regular profile's proxy settings intact.

Each launch uses a new local port and secret. The helper connects to
Telegram over WebSocket with TCP fallback. Public Cloudflare fallback and
domain refresh are disabled. `OXIGRAM_TEST_DC=1` uses test servers via TCP.
Changing proxy settings manually can change the active route until the next
startup. Release checks and downloads use their existing network path.

Closing the window can leave the helper running in the tray. If the helper
stops, the next active window offers to restart OxiGram. Quit OxiGram and
run `unset OXIGRAM_TG_WS_PROXY_PYTHON` before restarting to use the regular
profile again.

Run the additional loopback and disposable database tests sequentially
because TDLib has one receiver per process.

```bash
cargo test --locked -p oxigram --bin oxigram --features runtime-shaders,media/static-ffmpeg -- --ignored --test-threads=1
```

## Local profiles and lock

Each account needs access to its system credential store (macOS Keychain,
Windows Credential Manager or an unlocked Secret Service on Linux). OxiGram
stores a random lookup ID alongside the account and a separate 32-byte TDLib
database key in that store. When migrating a legacy profile, the client tries
the new key first. Only the pending migration may retry the old empty key.
It changes the key once authorized, before displaying the signed-in view.
A pending marker survives interruption, so the next start tries the saved key
first again. Keep the profile, its marker and its credential together. A lost
key cannot be regenerated from the account folder. If opening fails, check
the vault and permissions, then restart. Preserve the old directory if a new
login in an empty profile becomes necessary.

To enable the local screen lock, open **Settings → Privacy and Security →
Local Passcode**. Enter at least eight characters twice. This protects the UI
at startup, on window close and after five minutes without keyboard, click or
scroll activity. It hides names and previews on new notifications. Use the same
setting and the current code to disable it. The code verifier lives in
`local-lock` and is separate from the key in the system store. The client can
still sync while locked. The lock does not defend against someone with write
access to the profile. Use OS disk encryption for downloaded media, settings,
local backups and other files outside TDLib's database encryption.

## Package a release

Maintainers can select **Actions → CI → Run workflow** to build one
executable per platform. CI loads the app's Telegram configuration from
repository secrets and runs an offline launch check before uploading each file.

| Platform | GitHub release ZIP | Single top-level item |
| --- | --- | --- |
| Linux x86-64 | `OxiGram-<version>-linux-x86_64.zip` | `OxiGram-<version>-linux-x86_64` |
| Windows x86-64 | `OxiGram-<version>-windows-x86_64.zip` | `OxiGram-<version>-windows-x86_64.exe` |
| macOS Apple silicon | `OxiGram-<version>-macos-arm64-app.zip` | `OxiGram.app` |

Attach the three ZIPs and their matching detached signatures to the release. Preserve executable permissions and
use the signed `OxiGram.app` bundle from the macOS release build, not its
outer launcher. Use a tag of the form `v<version>` that matches the version in `Cargo.toml`. macOS builds are ad-hoc signed. The Windows and Linux
launchers unpack bundled libraries to a private temporary directory and
remove them when the app exits normally.

For a local build on the target OS, run `bash scripts/build-release.sh`.
The script uses the existing git-ignored `.env` and writes the executable to
`target/dist/`.

## Native release smoke tests

Use unpacked release ZIPs on Windows x64, macOS Apple Silicon, and Linux x64.
Do not use a production Telegram profile for this checklist.

- **Updater:** Copy the previous release to a writable test directory and
  preserve a disposable profile. Accept the update, check the installed
  version after restart, and confirm the same profile was reopened. On a
  candidate build, force a recoverable download failure after the offer
  appears; restore connectivity and choose **Retry** without restarting.
  Also check that cancelling leaves the existing install untouched.
- **Background:** Close the last window and confirm the tray icon stays.
  Reopen from the icon, then quit from the tray and confirm the process exits.
  On Linux also check the minimize fallback without a tray host.
- **Notifications:** With system notifications allowed and Focus/Do Not
  Disturb off, receive a message, mention and reaction with the window shut.
  Read one item in OxiGram or on another device; only that item's notification
  should disappear. Keep two accounts signed in for the inactive-account case:
  leave A active, send to B, switch to B, and read the message to clear B's
  notification.

CI's offline package launch check is separate from this checklist. Review the
dependency policy and vulnerability audit jobs independently; a successful
platform package does not imply either dependency check passed.

## Background mode

Close the main window to keep OxiGram running. Use the tray or macOS menu bar icon to reopen it or quit. On Linux, this needs a StatusNotifierItem-compatible panel (for example KDE Plasma or GNOME with an AppIndicator extension); without one, closing minimizes the window so it remains accessible. Desktop notifications also need the operating system's notification service and permission. macOS notifications require the packaged `OxiGram.app`.

## Updates

### Publisher setup

Use OpenSSL 3 on an offline signing machine. Keep the signing key and backup
outside the checkout. Generate it once in a new private directory and export
only the public key to the build environment.

```bash
umask 077
openssl genpkey -algorithm ED25519 -aes-256-cbc -out publisher.pem
openssl pkey -in publisher.pem -pubout -outform DER | tail -c 32 | xxd -p -c 64
```

Set `OXIGRAM_UPDATE_PUBLIC_KEYS` at build time to the printed hex value or a
comma-separated list. The manual CI build reads this repository variable.
No key disables automatic updates. For rotation, ship a transition release
containing both public keys, signed by the old one. After clients migrate,
sign with the new key and retire the old pin. Clients that skip the transition
may need a manual install. For Developer ID builds, set the build variable
`OXIGRAM_MACOS_TEAM_ID` to the expected ten-character Apple team ID and sign the
app with that identity before archiving it. This additional check rejects ad hoc
signatures. Leave the team variable unset for the default ad hoc build.

Run the signer once per final archive, using the exact names above.

```bash
bash scripts/sign-update.sh OxiGram-1.2.3-linux-x86_64.zip /private/path/publisher.pem
```

The neighboring `.zip.sig` holds the raw Ed25519 signature over the release
URL (including tag, target and filename), byte count and SHA-256 digest.
Changing or repacking a ZIP requires a new signature. Upload matching pairs
before publishing. A missing or invalid signature prevents installation.
The embedded publishing key is independent of the GitHub release feed.

### Client behavior

Release builds with a publisher key check GitHub Releases about 20 seconds after launch and once a day while running. **Update and Restart** verifies the release ZIP before replacing the local app or executable. Install into a writable directory. On Linux, updates use system `curl` for HTTPS. If your installation predates ZIP updates or uses a different package layout, install the latest ZIP manually. Set `OXIGRAM_DISABLE_UPDATES=1` to disable checks.

## Development

- `crates/app`, `crates/features`, `crates/ui`, `crates/style` and
  `crates/i18n` cover application startup, UI and localization.
- `crates/model`, `crates/tg`, `crates/td-api` and `crates/td-sys` handle
  account state and TDLib. `crates/media` handles decoding and playback.
- `scripts/` builds native dependencies and packages macOS. `tools/`
  contains style, language and code generation tools.

```bash
cargo fmt --all -- --check
cargo test --locked --workspace --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

Update `docs/parity.md` when a feature's status changes, then run
`scripts/update-roadmap.sh` to regenerate the checklist.

## Local deleted messages

Open a chat’s top-right menu and choose **Deleted messages → Save in this chat**.
This is off by default. It covers the whole chat, including topics. The list
shows the latest observed text, sender and original time after TDLib reports
a permanent deletion. It cannot retrieve messages the client never saw or
tell who deleted them. Anyone with access to the unlocked profile can read
the list. Respect other participants’ expectations and review the
[Telegram API terms](https://core.telegram.org/api/terms) before distribution.

The client keeps up to 512 eligible incoming texts in memory across watched
chats per account. Restarting drops these candidates. Messages loaded again
can qualify again. Secret chats, protected content, timers, outgoing messages,
media, cache evictions and text over 16 KiB are excluded. The newest 256
deleted copies per account and the chat choices are encrypted locally with
XChaCha20-Poly1305. The key derives from the profile credential and account ID.
The account directory contains `deleted-messages-<user-id>.bin`. The filename
reveals the numeric ID. Regular and managed proxy profiles have separate files.
The client leaves an unreadable archive untouched. Restore the matching profile
credential and file to reopen it. Old plaintext files are never imported.

**Stop saving** discards pending candidates for this chat. **Clear archive**
permanently removes its saved copies after confirmation and leaves the
saving preference unchanged. Use both to stop and erase local history.
Neither action sends a request to Telegram.

Run the offline archive checks from the configured build environment.

```bash
cargo test --locked -p features --features media/static-ffmpeg archive
cargo test --locked -p model event::tests
```
