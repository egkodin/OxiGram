#!/usr/bin/env bash
# No hardware or Telegram account needed. The capture device is separately checked.
set -euo pipefail
ffmpeg="${1:?path to packaged ffmpeg.exe required}"
if [[ "${2:-}" == packaged ]]; then
    # DLL discovery must succeed from the package, not the build machine's vcpkg.
    export PATH='/usr/bin:/c/Windows/System32:/c/Windows'
fi
devices="$("$ffmpeg" -hide_banner -devices 2>&1)"
[[ "$devices" == *dshow* ]]
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
"$ffmpeg" -hide_banner -loglevel error -f lavfi -i testsrc2=s=384x384:r=30 \
  -f lavfi -i sine -t 1 -vf "format=yuv420p,geq=lum='lum(X,Y)':cb='cb(X,Y)':cr='cr(X,Y)'" \
  -c:v libopenh264 -b:v 650k -c:a aac -ac 1 -movflags +faststart "$work/round.mp4"
"$ffmpeg" -hide_banner -loglevel error -i "$work/round.mp4" -map 0:v -map 0:a -f null -
