import SwiftUI

/// The one main screen: the live picture once connected, guidance until then.
struct HomeScreen: View {
    private enum Panel: String, Identifiable {
        case files, settings
        var id: String { rawValue }
    }

    @EnvironmentObject var state: AppState
    @Environment(\.scenePhase) private var phase
    @StateObject private var player = LivePlayer()
    @StateObject private var waker = Waker()
    @State private var panel: Panel?
    @State private var cardRecording = false
    @State private var note = ""
    @State private var fullScreen = false
    /// In full screen, a tap hides or shows the buttons.
    @State private var bare = false
    /// You stopped the picture: it stays off until you start it.
    @State private var paused = false
    /// The pause button shows for a moment after a tap on the picture.
    @State private var showPause = false
    @State private var taps = 0
    @State private var confirmOff = false

    /// Show the camera controls, not the connection guide. A missed heartbeat
    /// does not end a stream that still plays.
    private var watching: Bool { state.connected || player.sink != nil || player.reconnecting }
    private var hasCard: Bool { state.info != nil && state.info?.cardState != 0 }
    private var cameraName: String { state.model?.name ?? "" }

    var body: some View {
        GeometryReader { space in
            let wide = space.size.width > space.size.height
            ZStack {
                Color.black.ignoresSafeArea()
                if watching {
                    picture
                    if !(fullScreen && bare && player.sink != nil) { overlay(wide: wide) }
                } else {
                    ConnectGuide(model: state.model, waker: waker)
                        .padding(.top, 44)
                    VStack {
                        topBar
                        Spacer()
                    }
                }
            }
        }
        .preferredColorScheme(.dark)
        .confirmationDialog("Turn the camera's Wi-Fi off?", isPresented: $confirmOff, titleVisibility: .visible) {
            Button("Disconnect") { disconnect() }
        }
        .onChange(of: waker.phase) { phase in
            // Say how it went while the camera screen is still up.
            guard paused, state.connected else { return }
            switch phase {
            case .waking: note = "Turning the camera off…"
            case .off: note = "Sent. The Wi-Fi goes off in about 35 seconds."
            case .failed(let reason): note = reason
            default: break
            }
        }
        .statusBar(hidden: watching)
        .onChange(of: watching) { if !$0 { setFullScreen(false) } }
        .cameraAlert(state, when: panel == nil)
        .sheet(item: $panel, onDismiss: play) { panel in
            NavigationView {
                Group {
                    switch panel {
                    case .files: FilesScreen()
                    case .settings: SettingsScreen(waker: waker)
                    }
                }
                .toolbar {
                    ToolbarItem(placement: .navigationBarTrailing) {
                        Button("Done") { self.panel = nil }
                    }
                }
            }
            .navigationViewStyle(.stack)
            .environmentObject(state)
            .cameraAlert(state, when: true)
        }
        .onChange(of: state.connected) { connected in
            guard connected else {
                // Gone: the next connection starts the picture again.
                if waker.phase == .off { paused = false }
                return
            }
            waker.stop()
            if let network = state.info?.ssid { UserDefaults.standard.set(network, forKey: "network") }
            play()
        }
        .onChange(of: state.info?.ssid) { network in
            if let network { UserDefaults.standard.set(network, forKey: "network") }
        }
        .onChange(of: phase) { phase in
            // Not on .inactive: permission prompts and Control Centre cause it.
            if phase == .background {
                player.stop()
                // A wake in progress carries on: you may already be off to Settings.
                if waker.phase == .searching { waker.stop() }
            } else if phase == .active {
                play()
            }
        }
        .onChange(of: player.sink != nil) { playing in
            // Watching the feeder should not let the screen lock.
            UIApplication.shared.isIdleTimerDisabled = playing
        }
        .task(id: phase == .active) {
            guard phase == .active else { return }
            // First see whether the camera is already reachable.
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            guard !Task.isCancelled, !watching, let wake = state.model?.wake else { return }
            if waker.remembered == nil {
                waker.search(wake)
            } else if waker.mayWakeAlone, Date().timeIntervalSince(waker.lastWake) > 60 {
                waker.switchWifi(wake, on: true)
            }
        }
        .task(id: taps) {
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if !Task.isCancelled { showPause = false }
        }
        .task(id: note) {
            // Nothing stays on the picture for good.
            try? await Task.sleep(nanoseconds: 8_000_000_000)
            if !Task.isCancelled && note != "Saving…" { note = "" }
        }
        .task(id: player.saved) {
            note = player.saved
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if !Task.isCancelled && note != "Saving…" { note = "" }
        }
    }

    private func play() {
        guard UIApplication.shared.applicationState != .background, !paused, panel == nil, state.connected, player.sink == nil,
              !player.reconnecting,
              let camera = state.camera else { return }
        player.start(camera)
        Tagger.shared.refresh()
    }

    private func disconnect() {
        guard let wake = state.model?.wake else { return }
        paused = true
        player.stop()
        waker.switchWifi(wake, on: false)
    }

    private func open(_ wanted: Panel) {
        // One thing at a time is easier on the camera.
        player.stop()
        panel = wanted
    }

    private var picture: some View {
        ZStack {
            if let sink = player.sink {
                VideoView(layer: sink.layer) { tapped() }.ignoresSafeArea()
                if showPause {
                    centreButton("pause.fill", "Pause live view") {
                        paused = true
                        showPause = false
                        player.stop()
                    }
                }
            } else if paused {
                centreButton("play.fill", "Start live view") {
                    paused = false
                    play()
                }
            } else if let error = player.error {
                VStack(spacing: 16) {
                    Text(error).multilineTextAlignment(.center).foregroundColor(.gray)
                    Button("Try again", action: play).buttonStyle(.bordered)
                }
                .padding()
            } else {
                VStack(spacing: 12) {
                    ProgressView()
                    if player.reconnecting {
                        Text("Reconnecting…").foregroundColor(.gray)
                        Button("Stop") {
                            paused = true
                            player.stop()
                        }
                        .buttonStyle(.bordered)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func overlay(wide: Bool) -> some View {
        VStack(spacing: 12) {
            if !fullScreen { topBar }
            if cardRecording {
                Label("Recording on card", systemImage: "sdcard").font(.footnote).foregroundColor(.red)
            }
            Spacer()
            if !note.isEmpty {
                Text(note).font(.footnote)
                    .padding(.horizontal, 12).padding(.vertical, 6)
                    .background(.ultraThinMaterial, in: Capsule())
            }
            HStack {
                Spacer()
                fullScreenButton
            }
            .padding(.horizontal)
            if !wide { HStack(spacing: 44) { controls }.padding(.bottom, 24) }
        }
        if wide {
            HStack {
                Spacer()
                VStack(spacing: 28) { controls }.padding(.trailing, 8)
            }
        }
    }

    /// Over the middle of the picture.
    private func centreButton(_ name: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: name).font(.largeTitle).frame(width: 76, height: 76)
                .background(.ultraThinMaterial, in: Circle())
        }
        .foregroundColor(.white)
        .accessibilityLabel(label)
    }

    private func tapped() {
        if fullScreen {
            // The same tap brings all the buttons up, or clears them away.
            bare.toggle()
            showPause = !bare
        } else {
            showPause.toggle()
        }
        taps += 1
    }

    private var fullScreenButton: some View {
        icon(fullScreen ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
             fullScreen ? "Leave full screen" : "Full screen") { setFullScreen(!fullScreen) }
            .background(.ultraThinMaterial, in: Circle())
    }

    private func setFullScreen(_ on: Bool) {
        guard on != fullScreen else { return }
        fullScreen = on
        bare = false
        Orientation.landscape(on)
    }

    private var topBar: some View {
        HStack(spacing: 12) {
            Circle().fill(state.connected ? Color.green : Color.gray).frame(width: 10, height: 10)
            // The dot says it all while things are fine.
                .accessibilityLabel(state.connected ? "Connected" : "Not connected")
            if !state.connected { Text("Offline").font(.footnote).fixedSize() }
            if state.connected, let level = state.info?.batteryLevel { Battery(level: level) }
            Spacer()
            icon("photo.on.rectangle", "Files") { open(.files) }
            icon("gearshape", "Settings") { open(.settings) }
            if state.connected {
                icon("power", "Disconnect") {
                    // Without a chosen camera there is nothing to talk to yet.
                    if waker.remembered == nil { open(.settings) } else { confirmOff = true }
                }
            }
        }
        .padding(.horizontal)
        // Leaving would end the recording.
        .disabled(player.recordingSince != nil)
    }

    private func icon(_ name: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: name).font(.title3).frame(width: 44, height: 44)
        }
        .foregroundColor(.white)
        .accessibilityLabel(label)
    }

    /// Video, shutter, and the card's own actions when there is a card.
    @ViewBuilder
    private var controls: some View {
        VStack(spacing: 4) {
            Button {
                if player.recordingSince == nil { player.startRecording(camera: cameraName) } else { player.stopRecording() }
            } label: {
                Image(systemName: player.recordingSince == nil ? "video.circle.fill" : "stop.circle.fill")
                    .font(.system(size: 46))
            }
            .foregroundColor(player.recordingSince == nil ? .white : .red)
            .accessibilityLabel(player.recordingSince == nil ? "Record video" : "Stop recording")
            if let since = player.recordingSince {
                Text(since, style: .timer).font(.caption.monospacedDigit()).foregroundColor(.red)
                    .frame(width: 56)
            }
        }
        .disabled(player.sink == nil)

        Button { player.savePhoto(camera: cameraName) } label: {
            ZStack {
                Circle().stroke(Color.white, lineWidth: 4).frame(width: 74, height: 74)
                Circle().fill(Color.white).frame(width: 60, height: 60)
            }
        }
        .accessibilityLabel("Take photo")
        .disabled(player.sink == nil)
        .opacity(player.sink == nil ? 0.4 : 1)

        Menu {
            Button("Take photo on the card") { state.run { try await $0.send("take_photo") } }
            Button(cardRecording ? "Stop recording on the card" : "Record on the card") {
                let on = !cardRecording
                state.run {
                    try await $0.send("record", ["on": on])
                    await MainActor.run { cardRecording = on }
                }
            }
        } label: {
            Image(systemName: "sdcard.fill").font(.title2).frame(width: 46, height: 46)
                .background(.ultraThinMaterial, in: Circle())
        }
        .foregroundColor(.white)
        .accessibilityLabel("Camera card")
        // Kept in place without a card, so the shutter stays centred.
        .opacity(hasCard ? 1 : 0)
        .disabled(!hasCard)
        .accessibilityHidden(!hasCard)
    }
}

private struct CameraAlert: ViewModifier {
    @ObservedObject var state: AppState
    /// Only the frontmost view may present it.
    let active: Bool

    func body(content: Content) -> some View {
        content.alert("Camera", isPresented: Binding(
            get: { active && state.message != nil }, set: { if !$0 { state.message = nil } }
        )) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(state.message ?? "")
        }
    }
}

private extension View {
    func cameraAlert(_ state: AppState, when active: Bool) -> some View {
        modifier(CameraAlert(state: state, active: active))
    }
}
