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

    func startRecording() throws {
        lock.lock()
        defer { lock.unlock() }
        guard let format else { throw CameraError(message: "Wait for the picture to appear.") }
        if recorder == nil { recorder = try Recorder(format: format) }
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
    /// When the recording to the phone began.
    @Published private(set) var recordingSince: Date?
    /// Outcome of the last photo or video.
    @Published private(set) var saved = ""
    private var running: Running?
    /// Changes on every start and stop, to drop late results.
    private var generation = 0

    func start(_ camera: Camera) {
        stop()
        error = nil
        let wanted = generation
        Task { [self] in
            do {
                let links: LiveLinks = try await camera.call("live_links")
                guard wanted == generation else { return }
                let sink = VideoSink()
                sink.onFailure = { [weak self] reason in
                    DispatchQueue.main.async {
                        guard let self, wanted == self.generation else { return }
                        self.stop()
                        self.error = reason
                    }
                }
                let context = Unmanaged.passRetained(sink)
                guard let stream = birdcam_stream_start(links.video, streamCallback, context.toOpaque()) else {
                    context.release()
                    throw CameraError(message: "Could not start the stream.")
                }
                running = Running(stream: stream, sink: context)
                self.sink = sink
            } catch {
                if wanted == generation { self.error = error.localizedDescription }
            }
        }
    }

    func savePhoto() {
        guard let sink else { return }
        Task {
            guard let image = sink.snapshot() else {
                saved = "No picture yet."
                return
            }
            do {
                try await saveToPhotos { PHAssetChangeRequest.creationRequestForAsset(from: image) }
                saved = "Photo saved to Photos."
            } catch {
                saved = error.localizedDescription
            }
        }
    }

    func startRecording() {
        do {
            try sink?.startRecording()
            recordingSince = Date()
            saved = ""
            // A locked screen would end the recording.
            UIApplication.shared.isIdleTimerDisabled = true
        } catch {
            saved = error.localizedDescription
        }
    }

    func stopRecording() {
        recordingSince = nil
        UIApplication.shared.isIdleTimerDisabled = false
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
                    try await saveToPhotos { PHAssetChangeRequest.creationRequestForAssetFromVideo(atFileURL: url) }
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
        running?.stop()
        running = nil
        sink = nil
    }
}

private struct VideoView: UIViewRepresentable {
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

    let layer: CALayer

    func makeUIView(context: Context) -> Host { Host() }

    func updateUIView(_ view: Host, context: Context) {
        if view.video !== layer { view.video = layer }
    }
}

struct LiveScreen: View {
    @EnvironmentObject var state: AppState
    @Environment(\.scenePhase) private var phase
    @StateObject private var player = LivePlayer()
    @State private var recording = false

    private var hasCard: Bool { state.info?.cardState != 0 }

    var body: some View {
        VStack(spacing: 16) {
            ZStack {
                Color.black
                if let sink = player.sink {
                    VideoView(layer: sink.layer)
                } else {
                    Text(player.error ?? "Stopped").foregroundColor(.gray).padding()
                }
            }
            .aspectRatio(16 / 9, contentMode: .fit)

            Button(player.sink == nil ? "Start live view" : "Stop live view") {
                if player.sink == nil, let camera = state.camera {
                    player.start(camera)
                } else {
                    player.stop()
                }
            }
            HStack(spacing: 24) {
                Button { player.savePhoto() } label: { Label("Photo", systemImage: "camera") }
                if let since = player.recordingSince {
                    Button { player.stopRecording() } label: {
                        Label { Text(since, style: .timer) } icon: { Image(systemName: "stop.circle.fill") }
                    }
                    .foregroundColor(.red)
                } else {
                    Button { player.startRecording() } label: { Label("Video", systemImage: "record.circle") }
                }
            }
            .disabled(player.sink == nil)
            Text(player.saved.isEmpty ? "Saved on this iPhone, from the live picture." : player.saved)
                .font(.footnote).foregroundColor(.secondary)

            Divider()
            Text(hasCard ? "On the camera's card" : "No card in the camera")
                .font(.footnote).foregroundColor(.secondary)
            HStack(spacing: 24) {
                Button("Take photo") { state.run { try await $0.send("take_photo") } }
                Button(recording ? "Stop recording" : "Record") {
                    let on = !recording
                    state.run {
                        try await $0.send("record", ["on": on])
                        await MainActor.run { recording = on }
                    }
                }
            }
            .disabled(!hasCard)
            Spacer()
        }
        .navigationTitle("Live")
        .onDisappear { player.stop() }
        .onChange(of: phase) { if $0 != .active { player.stop() } }
    }
}
