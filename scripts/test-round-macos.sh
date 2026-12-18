#!/bin/bash
# Feed the native writer offline. No capture devices or Telegram session.
set -euo pipefail
cd "$(dirname "$0")/.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
ffmpeg -v error -f lavfi -i color=white:size=1280x720:rate=30:duration=2 \
  -f lavfi -i sine=frequency=217:duration=2:sample_rate=48000 \
  -c:v libx264 -preset ultrafast -c:a pcm_s16le "$work/input.mov"
cat crates/app/macos/RoundCapture.swift > "$work/main.swift"
cat >> "$work/main.swift" <<'SWIFT'
let asset = AVURLAsset(url: URL(fileURLWithPath: CommandLine.arguments[1]))
let reader = try AVAssetReader(asset: asset)
let videoIn = AVAssetReaderTrackOutput(track: asset.tracks(withMediaType: .video)[0],
    outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
let audioIn = AVAssetReaderTrackOutput(track: asset.tracks(withMediaType: .audio)[0],
    outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM])
reader.add(videoIn)
reader.add(audioIn)
guard reader.startReading() else { exit(2) }
private let test = try Recorder(url: URL(fileURLWithPath: CommandLine.arguments[2]))
// Simulate a device clock reset after the first frame and a microphone
// running in another clock domain. Neither jump is elapsed recording time.
private func shifted(_ sample: CMSampleBuffer, seconds: Int64) -> CMSampleBuffer {
    var timing = CMSampleTimingInfo()
    precondition(CMSampleBufferGetSampleTimingInfo(sample, at: 0, timingInfoOut: &timing) == noErr)
    timing.presentationTimeStamp = timing.presentationTimeStamp + CMTime(value: seconds, timescale: 1)
    var copy: CMSampleBuffer?
    let status = CMSampleBufferCreateCopyWithNewTiming(allocator: kCFAllocatorDefault,
        sampleBuffer: sample, sampleTimingEntryCount: 1, sampleTimingArray: &timing,
        sampleBufferOut: &copy)
    guard status == noErr, let copy else { exit(3) }
    return copy
}
let jump = CommandLine.arguments.contains("--jump")
captureQueue.async {
    var video = videoIn.copyNextSampleBuffer()
    var audio = audioIn.copyNextSampleBuffer()
    var stalled = false
    while video != nil || audio != nil {
        if let frame = video, frame.presentationTimeStamp <= (audio?.presentationTimeStamp ?? .positiveInfinity) {
            // Delay both callbacks without changing the source timestamps.
            if jump && !stalled && frame.presentationTimeStamp.seconds >= 0.5 {
                usleep(600000)
                stalled = true
            }
            let reset = jump && frame.presentationTimeStamp > .zero
            test.append(reset ? shifted(frame, seconds: 3600) : frame, isVideo: true)
            video = videoIn.copyNextSampleBuffer()
            usleep(33333)
        } else if let sample = audio {
            test.append(jump ? shifted(sample, seconds: 7200) : sample, isVideo: false)
            audio = audioIn.copyNextSampleBuffer()
        }
    }
    test.finish()
}
dispatchMain()
SWIFT
xcrun swiftc -O -target "$(uname -m)-apple-macosx12.0" -module-cache-path "$work/cache" \
    -D OFFLINE_TEST "$work/main.swift" -o "$work/offline"
python3 - "$work" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
import time

root = Path(sys.argv[1])
for args in ([], ['--jump']):
    output = root / 'round.mp4'
    start = time.monotonic()
    with subprocess.Popen([root / 'offline', root / 'input.mov', output, *args], stdout=subprocess.PIPE) as proc:
        frame_size = 384 * 384 * 4
        first = proc.stdout.read(frame_size)
        delay = time.monotonic() - start
        rest, _ = proc.communicate(timeout=10)
        assert proc.returncode == 0
        assert len(first) == frame_size and len(rest) >= 50 * frame_size
        assert max(first[:3]) < 10 and first[(192 * 384 + 192) * 4] > 240
    tracks = json.loads(subprocess.check_output([
        'ffprobe', '-v', 'error', '-of', 'json', '-show_streams', '-show_packets', output]))
    video, audio = tracks['streams']
    assert video['codec_name'] == 'h264' and int(video['nb_frames']) == 60
    assert audio['codec_name'] == 'aac'
    for track in (video, audio):
        assert abs(float(track['start_time'])) < 0.025
        assert abs(float(track['duration']) - 2) < 0.035, (args, track['codec_name'], track['duration'])
    assert all(float(p['duration_time']) < 0.023 for p in tracks['packets'] if p['codec_type'] == 'audio')
    print(f"Native round OK. Offline first frame after {delay:.3f}s, {1 + len(rest)//frame_size} previews.")
    output.unlink()
PY
