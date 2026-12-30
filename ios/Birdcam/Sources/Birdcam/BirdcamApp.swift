import SwiftUI

@main
struct BirdcamApp: App {
    @StateObject private var state = AppState()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            TabView {
                tab("Camera", "dot.radiowaves.left.and.right") { ConnectScreen() }
                tab("Live", "video") { LiveScreen() }
                tab("Files", "photo.on.rectangle") { FilesScreen() }
                tab("Settings", "gearshape") { SettingsScreen() }
            }
            .environmentObject(state)
            .alert("Camera", isPresented: Binding(
                get: { state.message != nil }, set: { if !$0 { state.message = nil } }
            )) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(state.message ?? "")
            }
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

    private func tab<Content: View>(
        _ title: String, _ icon: String, @ViewBuilder content: () -> Content
    ) -> some View {
        NavigationView { content() }
            .navigationViewStyle(.stack)
            .tabItem { Label(title, systemImage: icon) }
    }
}
