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

## Video messages

On macOS, the build uses `xcrun swiftc` to compile the native `oxigram-camera` helper. Keep it beside the client executable. AVFoundation opens the default camera and microphone only after the hold gesture. Grant both permissions when prompted. The recording timer starts with the first preview frame.

On Windows the release includes FFmpeg and OpenH264. Holding the camera button detects the first video and audio devices reported by DirectShow. No terminal, extra download or environment variables are required. On a PC with multiple devices, an optional `OXIGRAM_DSHOW_INPUT=video=CAMERA_NAME:audio=MICROPHONE_NAME` selects a pair. Developers may point `OXIGRAM_FFMPEG_BIN` to an absolute, trusted FFmpeg executable with libx264 and AAC; overrides retain their original codec behavior.

Linux uses a trusted FFmpeg executable with libx264 and AAC. By default capture uses V4L2 at `/dev/video0` and the default PulseAudio input. Set `OXIGRAM_FFMPEG_BIN` to an absolute path if FFmpeg is not in `/usr/local/bin` or `/usr/bin`.

If capture fails, check camera and microphone permissions and close other camera apps. Switch back to audio with a click. A recording must contain at least one second of media. Recording ends at 60 seconds. Release outside the field before locking to discard the clip. When locked, use Cancel or Send.

The preview is mirrored locally. The encoded 384 × 384 MP4 masks the corners before upload. Cancelled or rejected recordings are removed. A submitted video is staged in the account's private `round-outbox` until TDLib confirms it has imported every byte into its own managed cache. Closing the chat does not cancel the handoff; interrupted imports can use the same source after restart. Telegram uploads and retries use the managed cache after import. Explicit sign-out discards any still-staged imports for that account; simply quitting does not. There is no permanent successful-send copy in the system temp directory. The account's staging and media cache are not encrypted by this change.

On macOS, `bash scripts/test-round-macos.sh` exercises the native writer offline with Python 3, FFmpeg and ffprobe. It checks generated media with normal timestamps and with simulated camera and microphone clock jumps. First-frame timings exclude device startup. Run `cargo test -p features synthetic_round -- --ignored` with FFmpeg installed to check encoding, preview, masking and cancellation using generated inputs without a camera or Telegram account.

## Optional native Telegram proxy

OxiGram includes a local MTProto-to-WebSocket helper based on
[tg-ws-proxy-rs](https://github.com/valnesfjord/tg-ws-proxy-rs), the Rust port of
Flowseal. The existing installers bundle a lightweight Rust helper in a
separate process, so no Python installation or separate download is needed.
The proxy is off by default. From source, run a normal package build (without
`--bin`) so both executables are built before starting the managed profile.

In the app, open **Settings → Advanced → Connection type**, and tick
**Use built-in Telegram proxy**. Quit OxiGram completely, then open it again;
closing the window only leaves it in the tray. Uncheck the same option and
reopen OxiGram normally to go back to your usual profile. The preference is
shared between the two profiles, but the accounts and databases stay separate.
**Proxy settings** on the sign-in screen can change the same option.

Quit any running OxiGram before switching modes. Start it with
`--managed-proxy` (or set `OXIGRAM_TG_WS_PROXY=1` for the process):

- Windows PowerShell: `& ".\OxiGram.exe" --managed-proxy`
- macOS Terminal: `open -a OxiGram --args --managed-proxy`
- Linux shell: `./OxiGram --managed-proxy`

The window opens while the helper starts. If startup fails, OxiGram shows an
error and TDLib does not fall back to a direct connection. The managed profile
lives in `tg-ws-proxy/` beneath the OxiGram data directory, including when
`OXIGRAM_DATA_DIR` is set. Its sign-in, local passcode and proxy choices are
separate from the regular profile. Each launch binds to loopback with a new
port and random secret. The helper uses ordinary certificate-verified WebSocket
connections to Telegram with Telegram TCP fallback; no third-party relays or
external route lists are configured. App update traffic is unchanged.
The test data-centre mode uses TCP.

Closing the window to the tray keeps the helper running. If the helper stops,
OxiGram offers a restart when the window is active. Quit and remove the flag
or environment variable to use the normal profile again.

For an offline check, run the same executable with `--check-tg-ws-proxy`.
It verifies the real helper and its loopback listener without credentials or
a connection to Telegram. The existing CI matrix builds and runs the
`managed_proxy_process` integration tests on Windows, macOS and Linux:

```bash
cargo test --locked -p oxigram --features runtime-shaders --test managed_proxy_process
```

Add `media/static-ffmpeg` where required by the native build setup above.

## Local profiles and lock

For new profiles, OxiGram stores a random 32-byte key as Base64 in `database-key` beside each
account's `tdata` directory. The same key protects the local deleted-message
archive. Anyone who copies the entire profile can obtain the key. Protect the
profile and backups using disk encryption and private account permissions.
Unencrypted legacy databases migrate after authorization.

### Upgrading an encrypted profile

Quit OxiGram and back up the original profile before upgrading. In 0.1.15,
older encrypted accounts could not start without a manual key transfer.
The compatibility fix lets you keep the original account in place instead.
For an account with an old lookup marker and no local key file, choose
**Use existing protection** to open its database and archive using the original
system credential. Only the lookup ID is saved as consent, never the secret.
The choice is remembered per account; the OS can still request permission.
New profiles and accounts that already use a local key never query the store.

For a 0.1.15 local-key profile, restore the original private `database-key`
from that same account’s backup if missing or damaged; ensure only your OS
account can read it (mode 600 on Unix). A different account’s file or a newly
generated key cannot unlock the existing database.

Choosing **Quit** leaves the profile and credential untouched. If the original
credential is locked or missing, unlock or restore the original system store
and restart. Do not remove the account folder or replace a missing credential:
logging in again does not restore a local-only archive. Do not send secrets to
anyone or put them in logs. To withdraw remembered permission, quit and remove
only the non-secret `database-key-store-approved` flag from that account.

To enable the local screen lock, open **Settings → Privacy and Security →
Local Passcode**. Enter at least eight characters twice. This protects the UI
at startup, on window close and after five minutes without keyboard, click or
scroll activity. It hides names and previews on new notifications. Use the same
setting and the current code to disable it. The code verifier lives in
`local-lock` and is separate from the database key file. The client can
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
This is off by default and works in every chat, including secret chats. It
covers the whole chat, including topics. The list shows the sender, original
time and a summary of the latest observed content after TDLib reports a
permanent deletion: text, media captions, file names, contacts, locations,
polls, checklists, calls and service messages. Media files themselves are not
stored. It cannot retrieve messages the client never saw or tell who deleted
them. Anyone with access to the unlocked profile can read the list. Respect
other participants’ expectations and review the
[Telegram API terms](https://core.telegram.org/api/terms) before distribution.

The client keeps up to 512 eligible incoming messages in memory across watched
chats per account, capped at 1 MiB of stored text and metadata. Restarting
drops these candidates. Messages loaded again can qualify. One-time and
self-destructing content is saved while its content is available; an expired
placeholder never replaces a copy that was already observed. Outgoing and
scheduled messages, cache evictions and entries whose stored text and metadata
exceed 16 KiB are skipped.
The newest 256 deleted copies per account have a separate 1 MiB stored-data
limit. Saved copies and chat choices are encrypted locally with
XChaCha20-Poly1305. The key derives from the local database key and account ID.
The account directory contains `deleted-messages-<user-id>.bin`. The filename
reveals the numeric ID. Regular and managed proxy profiles have separate files.
The client leaves an unreadable archive untouched. Restore the matching profile
database key and file to reopen it. Existing archives with plain-text copies keep
loading. Old plaintext files are never imported.

A chat’s copy protection or auto-delete settings do not switch off the local
archive or remove previously retained copies. The archive still depends on
TDLib reporting a permanent deletion for a message that the client observed.

**Stop saving** discards pending candidates immediately. Wait for the change
to save before quitting; if the write fails, retry it in the archive window.
**Clear archive** permanently removes saved copies after confirmation and
leaves the saving preference unchanged. Use both to stop and erase local history.
Neither action sends a request to Telegram.

Run the offline archive checks from the configured build environment.

```bash
cargo test --locked -p features --features media/static-ffmpeg archive
cargo test --locked -p model event::tests
```
