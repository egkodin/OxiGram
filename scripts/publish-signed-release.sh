#!/usr/bin/env bash
set -euo pipefail
umask 077
dist=${1:?ZIP directory required}
[[ ${GITHUB_REPOSITORY:-} == egkodin/OxiGram && ${GITHUB_REF:-} == refs/heads/main ]]
[[ ${GITHUB_EVENT_NAME:-} == workflow_dispatch && ${GITHUB_ACTOR:-} == egkodin && ${GITHUB_TRIGGERING_ACTOR:-} == egkodin ]]
[[ ${GITHUB_SHA:-} =~ ^[0-9a-f]{40}$ && ${PUBLISHER_PUBLIC_KEY:-} =~ ^[0-9a-f]{64}$ ]]
[[ $(gh api "repos/$GITHUB_REPOSITORY/git/ref/heads/main" --jq .object.sha) == "$GITHUB_SHA" ]]
version=$(awk -F'"' '/^version = "/ { print $2; exit }' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
tag=v$version
# Fail closed on existing tags and on lookup errors.
existing_tag=$(git ls-remote --tags origin "refs/tags/$tag")
[[ -z "$existing_tag" ]]
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
printf '%s\n' "${PUBLISHER_PRIVATE_KEY:?Missing signing key}" > "$work/key.pem"
unset PUBLISHER_PRIVATE_KEY
openssl pkey -in "$work/key.pem" -pubout -out "$work/public.pem"
actual=$(openssl pkey -pubin -in "$work/public.pem" -outform DER | tail -c 32 | od -An -v -tx1 | tr -d '[:space:]')
[[ "$actual" == "$PUBLISHER_PUBLIC_KEY" ]]
assets=()
for platform in linux-x86_64 windows-x86_64 macos-arm64-app; do
  name=OxiGram-$version-$platform.zip
  archive=$dist/$name
  unzip -tq "$archive"
  bash scripts/sign-update.sh "$archive" "$work/key.pem"
  hash=$(sha256sum < "$archive" | cut -d' ' -f1)
  size=$(wc -c < "$archive" | tr -d '[:space:]')
  printf 'OxiGram-update-v1\nhttps://github.com/egkodin/OxiGram/releases/download/%s/%s\n%s\n%s\n' "$tag" "$name" "$size" "$hash" > "$work/message"
  openssl pkeyutl -verify -pubin -inkey "$work/public.pem" -rawin -in "$work/message" -sigfile "$archive.sig"
  assets+=("$archive" "$archive.sig")
done
rm -- "$work/key.pem"
notes=()
if [[ $version == 0.1.13 ]]; then
  notes=(--notes $'**One-time manual installation required.** The update signing key changed. Install this version from the ZIP for your operating system; earlier versions cannot verify this release automatically. Future updates will use the new key.\n\n- Choose whether to send media or the original file.\n- Transcribe voice messages and round videos.\n- Improved narrow chat layout and read tracking.')
else
  notes=(--generate-notes)
fi
gh release create "$tag" --repo "$GITHUB_REPOSITORY" --target "$GITHUB_SHA" --draft --title "$version" "${notes[@]}" "${assets[@]}"
release_id=$(gh release view "$tag" --repo "$GITHUB_REPOSITORY" --json apiUrl --jq '.apiUrl | split("/") | last')
[[ $release_id =~ ^[0-9]+$ ]]
gh api --paginate "repos/$GITHUB_REPOSITORY/releases/$release_id/assets" --jq '.[] | select(.state=="uploaded") | [.name,.digest] | @tsv' > "$work/uploaded"
[[ $(wc -l < "$work/uploaded") -eq 6 ]]
for asset in "${assets[@]}"; do
  hash=$(sha256sum < "$asset" | cut -d' ' -f1)
  grep -Fxq -- "$(basename "$asset")"$'\t'"sha256:$hash" "$work/uploaded"
done
gh release edit "$tag" --repo "$GITHUB_REPOSITORY" --draft=false --latest
