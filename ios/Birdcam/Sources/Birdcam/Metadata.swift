import AVFoundation
import CoreLocation
import ImageIO
import UIKit

/// The phone's position for captures, only while you have asked for it.
final class Tagger: NSObject, ObservableObject, CLLocationManagerDelegate {
    static let shared = Tagger()

    @Published private(set) var enabled = UserDefaults.standard.bool(forKey: "tagLocation")
    /// Asked for, but iOS does not allow it.
    @Published private(set) var denied = false
    private let manager = CLLocationManager()

    override init() {
        super.init()
        manager.desiredAccuracy = kCLLocationAccuracyNearestTenMeters
        manager.delegate = self
    }

    func enable(_ on: Bool) {
        enabled = on
        UserDefaults.standard.set(on, forKey: "tagLocation")
        refresh()
    }

    /// Get a fresh position ready before the next capture.
    func refresh() {
        let status = manager.authorizationStatus
        denied = enabled && (status == .denied || status == .restricted)
        guard enabled, !denied else { return }
        if status == .notDetermined {
            manager.requestWhenInUseAuthorization()
        } else {
            manager.requestLocation()
        }
    }

    /// Nil when switched off, or when nothing recent is known.
    var location: CLLocation? {
        guard enabled, let known = manager.location, -known.timestamp.timeIntervalSinceNow < 600
        else { return nil }
        return known
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) { refresh() }
    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {}
    func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {}
}

/// What is true of a capture. The live feed says nothing of aperture, shutter
/// speed or ISO, so none is written.
struct CaptureInfo {
    let camera: String
    let date = Date()
    let location = Tagger.shared.location

    /// The picture as a JPEG carrying this information.
    func jpeg(_ image: UIImage) -> Data? {
        guard let picture = image.cgImage else { return nil }
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(
            data, "public.jpeg" as CFString, 1, nil)
        else { return nil }

        let taken = format("yyyy:MM:dd HH:mm:ss")
        let offset = format("xxx")
        var properties: [CFString: Any] = [
            kCGImageDestinationLossyCompressionQuality: 0.95,
            kCGImagePropertyExifDictionary: [
                kCGImagePropertyExifDateTimeOriginal: taken,
                kCGImagePropertyExifDateTimeDigitized: taken,
                kCGImagePropertyExifOffsetTimeOriginal: offset,
                kCGImagePropertyExifOffsetTimeDigitized: offset,
            ],
            kCGImagePropertyTIFFDictionary: [
                kCGImagePropertyTIFFModel: camera,
                kCGImagePropertyTIFFSoftware: "Birdcam",
                kCGImagePropertyTIFFDateTime: taken,
            ],
        ]
        if let location {
            let position = location.coordinate
            properties[kCGImagePropertyGPSDictionary] = [
                kCGImagePropertyGPSLatitude: abs(position.latitude),
                kCGImagePropertyGPSLatitudeRef: position.latitude >= 0 ? "N" : "S",
                kCGImagePropertyGPSLongitude: abs(position.longitude),
                kCGImagePropertyGPSLongitudeRef: position.longitude >= 0 ? "E" : "W",
                kCGImagePropertyGPSAltitude: abs(location.altitude),
                kCGImagePropertyGPSAltitudeRef: location.altitude >= 0 ? 0 : 1,
            ] as [CFString: Any]
        }
        CGImageDestinationAddImage(destination, picture, properties as CFDictionary)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    /// The same for a QuickTime movie.
    var movie: [AVMetadataItem] {
        func item(_ identifier: AVMetadataIdentifier, _ value: String) -> AVMetadataItem {
            let item = AVMutableMetadataItem()
            item.identifier = identifier
            item.value = value as NSString
            return item
        }
        var items = [
            item(.quickTimeMetadataCreationDate, format("yyyy-MM-dd'T'HH:mm:ssxx")),
            item(.quickTimeMetadataModel, camera),
            item(.quickTimeMetadataSoftware, "Birdcam"),
        ]
        if let position = location?.coordinate {
            items.append(item(
                .quickTimeMetadataLocationISO6709,
                String(format: "%+08.4f%+09.4f/", position.latitude, position.longitude)))
        }
        return items
    }

    private func format(_ pattern: String) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = pattern
        return formatter.string(from: date)
    }
}
