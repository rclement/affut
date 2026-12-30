import CBirdcam
import Foundation

struct CameraError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

struct WakeProfile: Decodable, Hashable {
    let namePrefix: String
    let commandCharacteristic: String
    let wifiOn: String
    let wifiOff: String
}

struct CameraModel: Decodable, Hashable, Identifiable {
    let id: String
    let name: String
    let ssidPrefix: String
    let wake: WakeProfile?

    static let all: [CameraModel] = (try? decode(take(birdcam_models()))) ?? []
}

struct DeviceInfo: Decodable {
    let ssid: String?
    let firmware: String?
    let battery: Int?
    let batteryLevel: String?
    let cardState: Int?
}

struct Setting: Decodable, Identifiable {
    struct Choice: Decodable, Hashable {
        let value: Int
        let label: String
    }

    let id: Int
    let key: String
    let choices: [Choice]
    let current: Int?
}

struct MediaFile: Codable, Identifiable {
    let name: String
    let path: String
    let size: Int?
    let time: String?
    let attributes: String?

    var id: String { path }
}

struct LiveLinks: Decodable {
    let video: String
}

private func take(_ text: UnsafeMutablePointer<CChar>?) -> Data {
    guard let text else { return Data() }
    defer { birdcam_string_free(text) }
    return Data(String(cString: text).utf8)
}

private func decode<T: Decodable>(_ data: Data) throws -> T {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try decoder.decode(T.self, from: data)
}

private struct Reply<T: Decodable>: Decodable {
    let ok: T?
    let error: String?
}

struct Done: Decodable {
    let ok: Bool?
}

struct LocalFile: Decodable {
    let path: String
}

/// Handle on the Rust camera. Calls block inside Rust, so they run off the
/// main thread; Rust already sends one control request at a time.
final class Camera: @unchecked Sendable {
    private let handle: OpaquePointer

    init?(model: String) {
        guard let handle = birdcam_open(model, nil) else { return nil }
        self.handle = handle
    }

    deinit { birdcam_close(handle) }

    func call<T: Decodable>(_ method: String, _ params: [String: Any] = [:]) async throws -> T {
        let json = String(decoding: try JSONSerialization.data(withJSONObject: params), as: UTF8.self)
        return try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    let reply: Reply<T> = try decode(take(birdcam_call(self.handle, method, json)))
                    if let value = reply.ok {
                        continuation.resume(returning: value)
                    } else {
                        continuation.resume(throwing: CameraError(message: reply.error ?? "no reply"))
                    }
                } catch {
                    continuation.resume(throwing: error)
                }
            }
        }
    }

    func send(_ method: String, _ params: [String: Any] = [:]) async throws {
        let _: Done = try await call(method, params)
    }
}

extension MediaFile {
    var json: [String: Any] {
        let data = (try? JSONEncoder().encode(self)) ?? Data()
        return (try? JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:]
    }
}
