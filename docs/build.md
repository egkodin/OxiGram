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

## Package a release

Maintainers can select **Actions → CI → Run workflow** to build one
executable per platform. CI loads the app's Telegram configuration from
repository secrets and runs an offline launch check before uploading each file.

| Platform | GitHub release ZIP | Single top-level item |
| --- | --- | --- |
| Linux x86-64 | `OxiGram-<version>-linux-x86_64.zip` | `OxiGram-<version>-linux-x86_64` |
| Windows x86-64 | `OxiGram-<version>-windows-x86_64.zip` | `OxiGram-<version>-windows-x86_64.exe` |
| macOS Apple silicon | `OxiGram-<version>-macos-arm64-app.zip` | `OxiGram.app` |

Attach the three ZIPs to the release. Preserve executable permissions and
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

Release builds check GitHub Releases about 20 seconds after launch and once a day while running. **Update and Restart** verifies the release ZIP before replacing the local app or executable. Install into a writable directory. On Linux, updates use system `curl` for HTTPS. If your installation predates ZIP updates or uses a different package layout, install the latest ZIP manually. Set `OXIGRAM_DISABLE_UPDATES=1` to disable checks.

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
