#!/usr/bin/env bash
set -euo pipefail
dist=${1:?standalone directory required}
out=${2:?ZIP output directory required}
[[ ${PUBLISHER_PUBLIC_KEY:-} =~ ^[0-9a-f]{64}$ ]]
version=$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
case "$RUNNER_OS" in
  macOS)
    app="$work/OxiGram.app"
    # The standalone launcher embeds the original, already ad-hoc-signed bundle.
    python3 scripts/extract-release-app.py "$dist/OxiGram-$version-macos-arm64" "$work"
    grep -aFq -- "$PUBLISHER_PUBLIC_KEY" "$app/Contents/MacOS/OxiGram"
    codesign --verify --deep --strict "$app"
    ditto -c -k --keepParent "$app" "$out/OxiGram-$version-macos-arm64-app.zip"
    ;;
  Linux|Windows)
    if [[ $RUNNER_OS == Linux ]]; then
      platform=linux; item=OxiGram; suffix=
      exe=target/release/oxigram
    else
      platform=windows; item=OxiGram.exe; suffix=.exe
      exe=target/release/oxigram.exe
    fi
    grep -aFq -- "$PUBLISHER_PUBLIC_KEY" "$exe"
    install -m 755 "$dist/OxiGram-$version-$platform-x86_64$suffix" "$work/$item"
    (cd "$work" && python -m zipfile -c "$out/OxiGram-$version-$platform-x86_64.zip" "$item")
    ;;
  *) exit 2 ;;
esac
