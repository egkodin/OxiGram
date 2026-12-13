#!/usr/bin/env bash
# Offline signing with OpenSSL 3. Keep the private key outside this checkout.
set -euo pipefail
archive=${1:?usage: sign-update.sh archive.zip private-key.pem}
key=${2:?missing private key}
name=$(basename "$archive")
[[ $name =~ ^OxiGram-([0-9]+\.[0-9]+\.[0-9]+[A-Za-z0-9.+-]*)-(macos|windows|linux)-[A-Za-z0-9_-]+\.zip$ ]] || exit 2
version=${BASH_REMATCH[1]}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
hash=$(openssl dgst -sha256 -r < "$archive" | awk '{print $1}')
size=$(wc -c < "$archive" | tr -d '[:space:]')
printf 'OxiGram-update-v1\nhttps://github.com/egkodin/OxiGram/releases/download/v%s/%s\n%s\n%s\n' "$version" "$name" "$size" "$hash" > "$work/data"
openssl pkeyutl -sign -inkey "$key" -rawin -in "$work/data" -out "$work/sig"
[[ $(wc -c < "$work/sig") -eq 64 ]]
cp "$work/sig" "$archive.sig"
