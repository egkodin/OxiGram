// One capture session supplies both tracks on the same clock. Only the
// preview can skip frames when the UI isn't ready to consume the pipe.
import AVFoundation
import Accelerate
import CoreImage
import Foundation
import OSLog

private let side = 384
private let limit = CMTime(seconds: 60, preferredTimescale: 600)
private let captureQueue = DispatchQueue(label: "org.oxigram.capture", qos: .userInitiated)

private final class Preview {
    private let queue = DispatchQueue(label: "org.oxigram.preview", qos: .userInitiated)
    private let free = DispatchSemaphore(value: 1)

    func display(_ frame: CVPixelBuffer) {
        guard free.wait(timeout: .now()) == .success else { return }
        guard CVPixelBufferLockBaseAddress(frame, .readOnly) == kCVReturnSuccess else {
            free.signal()
            return
        }
        defer { CVPixelBufferUnlockBaseAddress(frame, .readOnly) }
        let n = vImagePixelCount(side)
        var source = vImage_Buffer(data: CVPixelBufferGetBaseAddress(frame), height: n, width: n,
                                  rowBytes: CVPixelBufferGetBytesPerRow(frame))
        var pixels = Data(count: side * side * 4)
        let result = pixels.withUnsafeMutableBytes { bytes in
            var dest = vImage_Buffer(data: bytes.baseAddress, height: n, width: n, rowBytes: side * 4)
            return vImageHorizontalReflect_ARGB8888(&source, &dest, 0)
        }
        queue.async { [free, pixels] in
            defer { free.signal() }
            if result == kvImageNoError { FileHandle.standardOutput.write(pixels) }
        }
    }
}

private let log = Logger(subsystem: "org.oxigram.client", category: "round-capture")

// Device clocks can rebase during startup. Preserve the shared capture
// timeline while it is valid, correcting only a discontinuous track.
private struct TrackClock {
    private var offset = CMTime.zero
    private var last: CMTime?
    private var next = CMTime.zero

    mutating func position(_ source: CMTime, origin: CMTime, elapsed: CMTime,
                           duration: CMTime) -> CMTime? {
        let relative = source - origin
        var position = relative + offset
        // A busy capture queue can deliver a continuous stream late. Rebasing
        // it to callback time would insert an artificial gap in the file.
        let continuous = last != nil && abs((position - next).seconds) < 0.25
        if !continuous && abs((position - elapsed).seconds) > 0.5 {
            position = abs((next - elapsed).seconds) < 0.25 ? next : elapsed
            offset = position - relative
            log.notice("Rebased discontinuous input clock")
        }
        guard position >= .zero, last.map({ position > $0 }) ?? true else { return nil }
        last = position
        next = position + duration
        return position
    }
}

// AVCaptureAudioDataOutput supplies uniform, uncompressed PCM samples.
// Keep the per-sample duration and move the packet to the same zero-based
// timeline as the pixel buffer adaptor.
private func timedAudio(_ sample: CMSampleBuffer, at position: CMTime) -> CMSampleBuffer? {
    var timing = CMSampleTimingInfo()
    guard CMSampleBufferGetSampleTimingInfo(sample, at: 0, timingInfoOut: &timing) == noErr else {
        return nil
    }
    timing.presentationTimeStamp = position
    timing.decodeTimeStamp = .invalid
    var adjusted: CMSampleBuffer?
    let status = CMSampleBufferCreateCopyWithNewTiming(allocator: kCFAllocatorDefault,
        sampleBuffer: sample, sampleTimingEntryCount: 1, sampleTimingArray: &timing,
        sampleBufferOut: &adjusted)
    return status == noErr ? adjusted : nil
}

private final class Recorder: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate,
                              AVCaptureAudioDataOutputSampleBufferDelegate {
    private let writer: AVAssetWriter
    private let video: AVAssetWriterInput
    private let audio: AVAssetWriterInput
    private let frames: AVAssetWriterInputPixelBufferAdaptor
    private let preview = Preview()
    private let context = CIContext(options: [.cacheIntermediates: false])
    private let bounds = CGRect(x: 0, y: 0, width: side, height: side)
    private let mask: CIImage
    private var start: (source: CMTime, host: CMTime)?
    private var videoClock = TrackClock()
    private var audioClock = TrackClock()
    private var finishing = false
    private var hasAudio = false

    init(url: URL) throws {
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        writer.shouldOptimizeForNetworkUse = true
        video = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: side, AVVideoHeightKey: side,
            AVVideoCompressionPropertiesKey: [
                AVVideoAverageBitRateKey: 900000, AVVideoAllowFrameReorderingKey: false,
                AVVideoMaxKeyFrameIntervalKey: 30
            ]
        ])
        audio = AVAssetWriterInput(mediaType: .audio, outputSettings: [
            AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 48000,
            AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 64000
        ])
        frames = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: video,
            sourcePixelBufferAttributes: [
                kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
                kCVPixelBufferWidthKey as String: side, kCVPixelBufferHeightKey as String: side,
                kCVPixelBufferIOSurfacePropertiesKey as String: [:]
            ])
        let radius = CGFloat(side) / 2
        guard let circle = CIFilter(name: "CIRadialGradient", parameters: [
            "inputCenter": CIVector(x: radius, y: radius),
            "inputRadius0": radius - 2, "inputRadius1": radius - 1,
            "inputColor0": CIColor.white, "inputColor1": CIColor.black
        ])?.outputImage else { throw CocoaError(.featureUnsupported) }
        mask = circle.cropped(to: bounds)
        super.init()
        for input in [video, audio] {
            input.expectsMediaDataInRealTime = true
            guard writer.canAdd(input) else { throw CocoaError(.featureUnsupported) }
            writer.add(input)
        }
        guard writer.startWriting() else { throw CocoaError(.fileWriteUnknown) }
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sample: CMSampleBuffer,
                       from connection: AVCaptureConnection) {
        append(sample, isVideo: output is AVCaptureVideoDataOutput)
    }

    func append(_ sample: CMSampleBuffer, isVideo: Bool) {
        guard !finishing, CMSampleBufferDataIsReady(sample) else { return }
        let stamp = CMSampleBufferGetPresentationTimeStamp(sample)
        guard stamp.isNumeric, CMSampleBufferGetNumSamples(sample) > 0 else { return }
        // Format changes and discontinuity notices are not video frames.
        if isVideo && CMSampleBufferGetImageBuffer(sample) == nil { return }
        let sourceTime = CMTime(value: stamp.value, timescale: stamp.timescale)
        let hostTime = CMClockGetTime(CMClockGetHostTimeClock())
        if start == nil && isVideo {
            start = (sourceTime, hostTime)
            writer.startSession(atSourceTime: .zero)
        }
        guard let origin = start else { return }
        let elapsed = hostTime - origin.host
        guard elapsed < limit else { finish(); return }
        let rawDuration = CMSampleBufferGetDuration(sample)
        let duration = rawDuration.isNumeric && rawDuration > .zero
            ? rawDuration : CMTime(value: 1, timescale: isVideo ? 30 : 100)
        let position = isVideo
            ? videoClock.position(sourceTime, origin: origin.source, elapsed: elapsed, duration: duration)
            : audioClock.position(sourceTime, origin: origin.source, elapsed: elapsed, duration: duration)
        guard let time = position, time < limit else { return }
        guard writer.status == .writing else { log.error("Writer stopped"); exit(1) }
        if !isVideo {
            guard let packet = timedAudio(sample, at: time) else {
                log.error("Invalid microphone sample timing")
                exit(1)
            }
            // A transient full encoder queue must not terminate recording.
            guard audio.isReadyForMoreMediaData else { return }
            guard audio.append(packet) else { log.error("Audio encoding failed"); exit(1) }
            hasAudio = true
            return
        }
        guard video.isReadyForMoreMediaData, let pool = frames.pixelBufferPool,
              let source = CMSampleBufferGetImageBuffer(sample) else { return }
        var pixelBuffer: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &pixelBuffer) == kCVReturnSuccess,
              let output = pixelBuffer else { return }
        let image = CIImage(cvPixelBuffer: source)
        let size = min(image.extent.width, image.extent.height)
        let scale = CGFloat(side) / size
        let square = image.transformed(by: CGAffineTransform(
            translationX: size / 2 - image.extent.midX, y: size / 2 - image.extent.midY))
            .transformed(by: CGAffineTransform(scaleX: scale, y: scale))
            .cropped(to: bounds)
        let round = square.applyingFilter("CIBlendWithMask", parameters: [
            kCIInputMaskImageKey: mask,
            kCIInputBackgroundImageKey: CIImage(color: .black).cropped(to: bounds)
        ])
        context.render(round, to: output)
        preview.display(output)
        guard frames.append(output, withPresentationTime: time) else { log.error("Video encoding failed"); exit(1) }
    }

    func finish() {
        guard !finishing else { return }
        finishing = true
        guard start != nil, hasAudio else { log.error("Recording ended without both tracks"); exit(1) }
        video.markAsFinished()
        audio.markAsFinished()
        let done = DispatchSemaphore(value: 0)
        writer.finishWriting { done.signal() }
        guard done.wait(timeout: .now() + 4) == .success else { exit(1) }
        exit(writer.status == .completed ? 0 : 1)
    }
}

private func runCamera(_ recorder: Recorder) throws -> AVCaptureSession {
    let session = AVCaptureSession()
    session.beginConfiguration()
    if session.canSetSessionPreset(.hd1280x720) { session.sessionPreset = .hd1280x720 }
    for type in [AVMediaType.video, .audio] {
        guard let device = AVCaptureDevice.default(for: type) else { throw CocoaError(.featureUnsupported) }
        let input = try AVCaptureDeviceInput(device: device)
        guard session.canAddInput(input) else { throw CocoaError(.featureUnsupported) }
        session.addInput(input)
    }
    let camera = AVCaptureVideoDataOutput()
    camera.alwaysDiscardsLateVideoFrames = true
    let mic = AVCaptureAudioDataOutput()
    guard session.canAddOutput(camera) else { throw CocoaError(.featureUnsupported) }
    session.addOutput(camera)
    guard session.canAddOutput(mic) else { throw CocoaError(.featureUnsupported) }
    session.addOutput(mic)
    camera.setSampleBufferDelegate(recorder, queue: captureQueue)
    mic.setSampleBufferDelegate(recorder, queue: captureQueue)
    session.commitConfiguration()
    session.startRunning()
    guard session.isRunning else { throw CocoaError(.featureUnsupported) }
    return session
}

#if !OFFLINE_TEST
guard CommandLine.arguments.count == 2 else { exit(1) }
do {
    let recorder = try Recorder(url: URL(fileURLWithPath: CommandLine.arguments[1]))
    // The parent can prepare the encoder during the hold gesture. No
    // device is opened until the gesture is confirmed.
    guard readLine() == "record" else { exit(1) }
    DispatchQueue.global().async {
        guard readLine() == "q" else { exit(1) }
        captureQueue.async { recorder.finish() }
    }
    let session = try runCamera(recorder)
    withExtendedLifetime((session, recorder)) { dispatchMain() }
} catch {
    log.error("Capture setup failed, error code \((error as NSError).code, privacy: .public)")
    exit(1)
}
#endif
