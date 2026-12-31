import AVFoundation
import CBirdcam
import Photos
import SwiftUI

/// Turns the stream's callbacks into sample buffers for the hardware decoder.
/// Used from the stream's thread only, apart from `layer`.
final class VideoSink: @unchecked Sendable {
    let layer = AVSampleBufferDisplayLayer()
    var onFailure: ((String) -> Void)?
    private var format: CMVideoFormatDescription?
    private var needKeyframe = true
    /// Guards everything below, shared with the main thread.
    private let lock = NSLock()
    /// Frames since the last keyframe, enough to decode the newest one.
    private var group: [CMSampleBuffer] = []
    private var recorder: Recorder?
    /// Camera time of the newest frame, in 1/90000 s.
    private var clock: Int64 = 0

    init() { layer.videoGravity = .resizeAspect }

    func handle(kind: Int32, data: UnsafeBufferPointer<UInt8>, a: Int32, b: Int32) {
        switch Int(kind) {
        case BIRDCAM_FORMAT:
            let fresh = makeFormat(avcc: Data(buffer: data), width: a, height: b)
            lock.lock()
            format = fresh
            group = []
            lock.unlock()
        case BIRDCAM_FRAME:
            clock += Int64(b)
            show(data, keyframe: a != 0)
        default:
            onFailure?(String(decoding: data, as: UTF8.self))
        }
    }

    private func makeFormat(avcc: Data, width: Int32, height: Int32) -> CMVideoFormatDescription? {
        let extensions = [
            kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: ["avcC": avcc],
        ] as CFDictionary
        var format: CMVideoFormatDescription?
        CMVideoFormatDescriptionCreate(
            allocator: nil, codecType: kCMVideoCodecType_H264, width: width, height: height,
            extensions: extensions, formatDescriptionOut: &format)
        return format
    }

    private func show(_ data: UnsafeBufferPointer<UInt8>, keyframe: Bool) {
        if layer.status == .failed {
            layer.flush()
            needKeyframe = true
        }
        guard let format, let bytes = data.baseAddress, !needKeyframe || keyframe else { return }
        needKeyframe = false

        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(
            allocator: nil, memoryBlock: nil, blockLength: data.count, blockAllocator: nil,
            customBlockSource: nil, offsetToData: 0, dataLength: data.count,
            flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &block) == noErr,
            let block,
            CMBlockBufferReplaceDataBytes(
                with: bytes, blockBuffer: block, offsetIntoDestination: 0, dataLength: data.count) == noErr
        else { return }

        var sample: CMSampleBuffer?
        var size = data.count
        var timing = CMSampleTimingInfo(
            duration: .invalid, presentationTimeStamp: CMTime(value: clock, timescale: 90000),
            decodeTimeStamp: .invalid)
        guard CMSampleBufferCreateReady(
            allocator: nil, dataBuffer: block, formatDescription: format, sampleCount: 1,
            sampleTimingEntryCount: 1, sampleTimingArray: &timing, sampleSizeEntryCount: 1,
            sampleSizeArray: &size, sampleBufferOut: &sample) == noErr, let sample
        else { return }

        // Live view: show each picture as soon as it arrives.
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true) {
            let first = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                first,
                Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque())
        }
        layer.enqueue(sample)

        lock.lock()
        defer { lock.unlock() }
        if keyframe || group.count > 300 { group = [] }
        if keyframe || !group.isEmpty { group.append(sample) }
        recorder?.append(sample, keyframe: keyframe)
    }

    func startRecording(_ info: CaptureInfo) throws {
        lock.lock()
        defer { lock.unlock() }
        guard let format else { throw CameraError(message: "Wait for the picture to appear.") }
        if recorder == nil { recorder = try Recorder(format: format, info: info) }
    }

    /// The recording in progress, which gets no more frames.
    func takeRecorder() -> Recorder? {
        lock.lock()
        defer { lock.unlock() }
        let taken = recorder
        recorder = nil
        return taken
    }

    func snapshot() -> UIImage? {
        lock.lock()
        let (samples, format) = (group, self.format)
        lock.unlock()
        guard let format, !samples.isEmpty else { return nil }
        return decodeLast(samples, format: format)
    }
}

private let streamCallback: @convention(c) (
    UnsafeMutableRawPointer?, Int32, UnsafePointer<UInt8>?, Int, Int32, Int32
) -> Void = { context, kind, data, length, a, b in
    guard let context else { return }
    let sink = Unmanaged<VideoSink>.fromOpaque(context).takeUnretainedValue()
    sink.handle(kind: kind, data: UnsafeBufferPointer(start: data, count: length), a: a, b: b)
}

/// A running Rust stream. Stopping it closes the camera's session.
private struct Running {
    let stream: OpaquePointer
    let sink: Unmanaged<VideoSink>

    func stop() {
        // Blocks while the session closes, so not on the main thread.
        DispatchQueue.global().async {
            birdcam_stream_stop(stream)
            sink.release()
        }
    }
}

@MainActor
final class LivePlayer: ObservableObject {
    @Published private(set) var sink: VideoSink?
    @Published private(set) var error: String?
    @Published private(set) var reconnecting = false
    /// When the recording to the phone began.
    @Published private(set) var recordingSince: Date?
    /// Outcome of the last photo or video.
    @Published private(set) var saved = ""
    private var running: Running?
    /// Drops in a row, to give up on a camera that will not stream.
    private var drops = 0
    private var openedAt = Date()
    /// Changes on every start and stop, to drop late results.
    private var generation = 0

    func start(_ camera: Camera) {
        stop()
        drops = 0
        open(camera)
    }

    private func open(_ camera: Camera) {
        error = nil
        openedAt = Date()
        let wanted = generation
        Task { [self] in
            do {
                let links: LiveLinks = try await camera.call("live_links")
                guard wanted == generation else { return }
                let sink = VideoSink()
                sink.onFailure = { [weak self] reason in
                    DispatchQueue.main.async {
                        guard let self, wanted == self.generation else { return }
                        self.dropped(camera, reason)
                    }
                }
                let context = Unmanaged.passRetained(sink)
                guard let stream = birdcam_stream_start(links.video, streamCallback, context.toOpaque()) else {
                    context.release()
                    throw CameraError(message: "Could not start the stream.")
                }
                running = Running(stream: stream, sink: context)
                self.sink = sink
                reconnecting = false
            } catch {
                if wanted == generation { dropped(camera, error.localizedDescription) }
            }
        }
    }

    /// Try again a few times, further apart each time, before showing why.
    private func dropped(_ camera: Camera, _ reason: String) {
        // A stream that had been running well starts the count again.
        if sink != nil && Date().timeIntervalSince(openedAt) > 60 { drops = 0 }
        stop()
        guard drops < 3 else {
            error = reason
            return
        }
        drops += 1
        reconnecting = true
        let wanted = generation
        let pause = UInt64(1) << (drops - 1)
        Task { [self] in
            try? await Task.sleep(nanoseconds: pause * 1_000_000_000)
            if wanted == generation { open(camera) }
        }
    }

    func savePhoto(camera: String) {
        guard let sink else { return }
        // So that the same outcome twice is still announced.
        saved = ""
        Task {
            let info = CaptureInfo(camera: camera)
            guard let image = sink.snapshot(), let data = info.jpeg(image) else {
                saved = "No picture yet."
                return
            }
            do {
                try await saveToPhotos {
                    let request = PHAssetCreationRequest.forAsset()
                    request.addResource(with: .photo, data: data, options: nil)
                    request.creationDate = info.date
                    request.location = info.location
                }
                saved = "Photo saved to Photos."
            } catch {
                saved = error.localizedDescription
            }
        }
    }

    func startRecording(camera: String) {
        do {
            try sink?.startRecording(CaptureInfo(camera: camera))
            recordingSince = Date()
            saved = ""
        } catch {
            saved = error.localizedDescription
        }
    }

    func stopRecording() {
        recordingSince = nil
        guard let recorder = sink?.takeRecorder() else { return }
        // Finish writing even if the app is being left.
        let background = UIApplication.shared.beginBackgroundTask()
        saved = "Saving…"
        recorder.finish { url in
            Task { @MainActor in
                defer { UIApplication.shared.endBackgroundTask(background) }
                guard let url else {
                    self.saved = "Nothing was recorded."
                    return
                }
                do {
                    try await saveToPhotos {
                        let request = PHAssetChangeRequest.creationRequestForAssetFromVideo(atFileURL: url)
                        request?.creationDate = recorder.info.date
                        request?.location = recorder.info.location
                    }
                    self.saved = "Video saved to Photos."
                    try? FileManager.default.removeItem(at: url)
                } catch {
                    self.saved = error.localizedDescription
                }
            }
        }
    }

    func stop() {
        // Whatever was recorded is kept, however the stream ends.
        stopRecording()
        generation += 1
        reconnecting = false
        running?.stop()
        running = nil
        sink = nil
    }
}

/// The live picture. Pinch to zoom, double tap to zoom in or back out.
struct VideoView: UIViewRepresentable {
    final class Host: UIView {
        var video: CALayer? {
            didSet {
                oldValue?.removeFromSuperlayer()
                if let video { layer.addSublayer(video) }
                setNeedsLayout()
            }
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            video?.frame = bounds
        }
    }

    final class Zoom: UIScrollView, UIScrollViewDelegate {
        let host = Host()
        var onTap: () -> Void = {}

        init() {
            super.init(frame: .zero)
            delegate = self
            maximumZoomScale = 5
            showsVerticalScrollIndicator = false
            showsHorizontalScrollIndicator = false
            contentInsetAdjustmentBehavior = .never
            addSubview(host)
            let tap = UITapGestureRecognizer(target: self, action: #selector(doubleTap))
            tap.numberOfTapsRequired = 2
            addGestureRecognizer(tap)
            let single = UITapGestureRecognizer(target: self, action: #selector(singleTap))
            single.require(toFail: tap)
            addGestureRecognizer(single)
        }

        required init?(coder: NSCoder) { fatalError("not used from a storyboard") }

        override func layoutSubviews() {
            super.layoutSubviews()
            // Start over after a rotation.
            if host.bounds.size != bounds.size {
                zoomScale = 1
                host.frame = CGRect(origin: .zero, size: bounds.size)
                contentSize = bounds.size
            }
        }

        func viewForZooming(in scrollView: UIScrollView) -> UIView? { host }

        @objc private func singleTap() { onTap() }

        @objc private func doubleTap(_ tap: UITapGestureRecognizer) {
            if zoomScale > 1 {
                setZoomScale(1, animated: true)
            } else {
                let at = tap.location(in: host)
                let size = CGSize(width: bounds.width / 2.5, height: bounds.height / 2.5)
                zoom(to: CGRect(x: at.x - size.width / 2, y: at.y - size.height / 2,
                                width: size.width, height: size.height), animated: true)
            }
        }
    }

    let layer: CALayer
    var onTap: () -> Void = {}

    func makeUIView(context: Context) -> Zoom { Zoom() }

    func updateUIView(_ view: Zoom, context: Context) {
        view.onTap = onTap
        if view.host.video !== layer { view.host.video = layer }
    }
}
