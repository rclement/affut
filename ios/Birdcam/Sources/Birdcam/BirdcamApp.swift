import SwiftUI

@main
struct BirdcamApp: App {
    @UIApplicationDelegateAdaptor(Orientation.self) private var orientation
    @StateObject private var state = AppState()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            HomeScreen()
                .environmentObject(state)
                .onAppear { state.start() }
        }
        .onChange(of: phase) { phase in
            if phase == .active {
                state.start()
            } else if phase == .background {
                state.stop()
            }
        }
    }
}
