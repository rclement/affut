import AVFoundation
import CoreImage
import Photos
import UIKit
import VideoToolbox

/// Writes the camera's compressed frames into a movie as they are, so recording
/// costs no quality and little battery. Not thread-safe: the owner locks.
final class Recorder {
    let url = FileManager.default.temporaryDirectory
        .appendingPathComponent("birdcam-\(UUID().uuidString).mov")
    private let writer: AVAssetWriter
    private let input: AVAssetWriterInput
    private var started = false

    /// When and where it was made.
    let info: CaptureInfo

    init(format: CMVideoFormatDescription, info: CaptureInfo) throws {
        self.info = info
        writer = try AVAssetWriter(outputURL: url, fileType: .mov)
        writer.metadata = info.movie
        input = AVAssetWriterInput(mediaType: .video, outputSettings: nil, sourceFormatHint: format)
        input.expectsMediaDataInRealTime = true
        writer.add(input)
        guard writer.startWriting() else {
            throw writer.error ?? CameraError(message: "Cannot record.")
        }
    }

    func append(_ sample: CMSampleBuffer, keyframe: Bool) {
        if !started {
            // A video has to begin with a whole picture.
            guard keyframe else { return }
            writer.startSession(atSourceTime: CMSampleBufferGetPresentationTimeStamp(sample))
            started = true
        }
        if input.isReadyForMoreMediaData { input.append(sample) }
    }

    /// `done` gets the file, or nil if nothing usable was recorded.
    func finish(_ done: @escaping (URL?) -> Void) {
        guard started else {
            writer.cancelWriting()
            done(nil)
            return
        }
        input.markAsFinished()
        writer.finishWriting { [writer, url] in
            done(writer.status == .completed ? url : nil)
        }
    }
}

/// Decode the frames since the last keyframe and return the newest picture.
func decodeLast(_ samples: [CMSampleBuffer], format: CMVideoFormatDescription) -> UIImage? {
    var session: VTDecompressionSession?
    let attributes = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA] as CFDictionary
    guard VTDecompressionSessionCreate(
        allocator: nil, formatDescription: format, decoderSpecification: nil,
        imageBufferAttributes: attributes, outputCallback: nil,
        decompressionSessionOut: &session) == noErr, let session
    else { return nil }
    defer { VTDecompressionSessionInvalidate(session) }

    var newest: CVImageBuffer?
    for sample in samples {
        // Without the asynchronous flag the handler runs before this returns.
        VTDecompressionSessionDecodeFrame(session, sampleBuffer: sample, flags: [], infoFlagsOut: nil) {
            status, _, image, _, _ in
            if status == noErr, let image { newest = image }
        }
    }
    guard let newest else { return nil }
    let picture = CIImage(cvImageBuffer: newest)
    guard let image = CIContext().createCGImage(picture, from: picture.extent) else { return nil }
    return UIImage(cgImage: image)
}

/// Add to the photo library, asking for permission to add only.
func saveToPhotos(_ change: @escaping () -> Void) async throws {
    let status = await PHPhotoLibrary.requestAuthorization(for: .addOnly)
    guard status == .authorized || status == .limited else {
        throw CameraError(message: "Allow Birdcam to add photos in Settings.")
    }
    try await PHPhotoLibrary.shared().performChanges(change)
}
