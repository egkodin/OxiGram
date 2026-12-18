#!/usr/bin/env bash
# Produce one standalone executable from a native release build.
set -euo pipefail

build_dir="${1:?release build directory required}"
out="${2:?output directory required}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
stage="$work/OxiGram"
mkdir -p "$stage"
cp LICENSE NOTICE.md "$stage/"
tdlib_version="$(tr -d '[:space:]' < tdlib/VERSION)"
version="$(awk -F'"' '/^version = "/ {print $2; exit}' Cargo.toml)"
bundle_version="${version%%[-+]*}"
arch="$(uname -m)"
if [[ "$arch" == aarch64 ]]; then arch=arm64; fi

smoke_test() {
    env -u OXIGRAM_API_ID -u OXIGRAM_API_HASH -u DYLD_LIBRARY_PATH -u LD_LIBRARY_PATH \
        "$@"
}

write_update_marker() {
    local directory="$1" path="$2"
    (
        cd "$directory"
        printf '%s\n%s\n' 'OxiGram package 1' "$version" > "$path"
        if [[ "$path" == OxiGram.package ]]; then
            LC_ALL=C find . -mindepth 1 -print | LC_ALL=C sort >> "$path"
        fi
    )
}

case "$(uname -s)" in
    Darwin)
        app="$work/OxiGram.app"
        mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
        cp "$build_dir/oxigram" "$app/Contents/MacOS/OxiGram"
        cp "$build_dir/oxigram-proxy" "$app/Contents/MacOS/oxigram-proxy"
        cp "$build_dir/oxigram-camera" "$app/Contents/MacOS/oxigram-camera"
        cp resources/OxiGram.icns "$app/Contents/Resources/OxiGram.icns"
        mv "$stage/LICENSE" "$stage/NOTICE.md" "$app/Contents/Resources/"
        dylib="libtdjson.$tdlib_version.dylib"
        cp "$build_dir/$dylib" "$app/Contents/MacOS/"
        cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>OxiGram</string>
<key>CFBundleIdentifier</key><string>org.oxigram.client</string>
<key>CFBundleIconFile</key><string>OxiGram.icns</string>
<key>CFBundleExecutable</key><string>OxiGram</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$bundle_version</string>
<key>CFBundleVersion</key><string>$bundle_version</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSCameraUsageDescription</key><string>OxiGram uses the camera to record video messages.</string>
<key>NSMicrophoneUsageDescription</key><string>OxiGram uses the microphone to record voice messages.</string>
</dict></plist>
PLIST
        write_update_marker "$app" Contents/Resources/OxiGram.package
        plutil -lint "$app/Contents/Info.plist"
        codesign --force --sign - "$app/Contents/MacOS/$dylib"
        codesign --force --sign - "$app/Contents/MacOS/oxigram-proxy"
        codesign --force --sign - "$app/Contents/MacOS/oxigram-camera"
        codesign --force --sign - "$app"
        codesign --verify --deep --strict "$app"
        payload_root=OxiGram.app
        name="OxiGram-$version-macos-$arch"
        launcher=oxigram-launcher
        ;;
    Linux)
        cp "$build_dir/oxigram" "$build_dir/oxigram-proxy" "$build_dir/libtdjson.so.$tdlib_version" "$stage/"
        write_update_marker "$stage" OxiGram.package
        payload_root=OxiGram
        name="OxiGram-$version-linux-$arch"
        launcher=oxigram-launcher
        ;;
    MINGW*|MSYS*|CYGWIN*)
        cp "$build_dir/oxigram.exe" "$build_dir/oxigram-proxy.exe" "$build_dir/"*.dll "$stage/"
        triplet="${VCPKG_ROOT:?VCPKG_ROOT must point to vcpkg}/installed/x64-windows"
        cp "$triplet/bin/"*.dll "$stage/"
        cp "$triplet/tools/ffmpeg/ffmpeg.exe" "$stage/ffmpeg.exe"
        # Run next to the exact DLLs the standalone launcher will extract.
        bash scripts/check-windows-round.sh "$stage/ffmpeg.exe" packaged
        mkdir -p "$stage/licenses"
        for copyright in "$triplet/share/"*/copyright; do
            library="$(basename "$(dirname "$copyright")")"
            cp "$copyright" "$stage/licenses/$library.txt"
            if [[ -f "${copyright%/*}/vcpkg.spdx.json" ]]; then
                cp "${copyright%/*}/vcpkg.spdx.json" "$stage/licenses/$library.spdx.json"
            fi
        done
        write_update_marker "$stage" OxiGram.package
        payload_root=OxiGram
        name="OxiGram-$version-windows-x86_64.exe"
        launcher=oxigram-launcher.exe
        ;;
    *)
        echo "Unsupported packaging platform: $(uname -s)" >&2
        exit 1
        ;;
esac

payload="$work/payload.tar.gz"
launcher_target="$work/launcher"
COPYFILE_DISABLE=1 tar -czf "$payload" -C "$work" "$payload_root"
if [[ "$launcher" == *.exe ]]; then
    payload="$(cygpath -m "$payload")"
    launcher_target="$(cygpath -m "$launcher_target")"
fi
OXIGRAM_PAYLOAD="$payload" cargo build --locked --release --target-dir "$launcher_target" \
    -p oxigram-package --bin oxigram-launcher

candidate="$work/$name"
cp "$launcher_target/release/$launcher" "$candidate"
if [[ "$payload_root" == OxiGram.app ]]; then
    codesign --force --sign - "$candidate"
    codesign --verify --strict "$candidate"
fi

# Exercise the published entry point with no developer credentials or DLL search paths.
mkdir "$work/smoke"
(
    cd "$work/smoke"
    if [[ "$launcher" == *.exe ]]; then
        export PATH="/usr/bin:/c/Windows/System32:/c/Windows"
        export TMP="$(cygpath -m "$PWD")" TEMP="$(cygpath -m "$PWD")"
    else
        export TMPDIR="$PWD"
    fi
    smoke_test "$candidate" --check-release-configuration "$version"
    smoke_test "$candidate" --check-tg-ws-proxy
    if [[ -n "$(find . -mindepth 1 -print -quit)" ]]; then
        echo "OxiGram left temporary files after the release check" >&2
        exit 1
    fi
)
mv -f -- "$candidate" "$out/$name"
printf 'Standalone release: %s\n' "$out/$name"
