import SwiftUI

@MainActor
final class AppState: ObservableObject {
    @Published var model = CameraModel.all.first
    @Published private(set) var connected = false
    @Published private(set) var info: DeviceInfo?
    @Published var message: String?
    private(set) var camera: Camera?
    private var heartbeat: Task<Void, Never>?

    func start() {
        guard heartbeat == nil, let model else { return }
        let camera = Camera(model: model.id)
        self.camera = camera
        heartbeat = Task {
            var failures = 0
            var beats = 0
            while !Task.isCancelled, let camera {
                let alive = (try? await camera.send("heartbeat")) != nil
                if Task.isCancelled { break }
                if alive != connected {
                    connected = alive
                    info = alive ? try? await camera.call("info") : nil
                    beats = 0
                } else if alive {
                    // Battery and card change while you watch: about once a minute.
                    beats += 1
                    if beats >= 20, let fresh: DeviceInfo = try? await camera.call("info") {
                        info = fresh
                        beats = 0
                    }
                }
                // Leave a struggling camera alone.
                failures = alive ? 0 : min(failures + 1, 2)
                try? await Task.sleep(nanoseconds: 3_000_000_000 << failures)
            }
        }
    }

    func stop() {
        heartbeat?.cancel()
        heartbeat = nil
        connected = false
    }

    /// Run an action and show what went wrong.
    func run(_ action: @escaping (Camera) async throws -> Void) {
        guard let camera else { return }
        Task {
            do {
                try await action(camera)
            } catch {
                message = error.localizedDescription
            }
        }
    }
}
