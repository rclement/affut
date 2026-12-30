import SwiftUI

struct ConnectScreen: View {
    @EnvironmentObject var state: AppState
    @StateObject private var waker = Waker()

    var body: some View {
        List {
            Section(header: Text("Camera")) {
                row("State", state.connected ? "Connected" : "Not connected")
                if let info = state.info {
                    row("Network", info.ssid ?? "?")
                    row("Firmware", info.firmware ?? "?")
                    row("Battery level", info.battery.map(String.init) ?? "?")
                    row("Card", info.cardState == 0 ? "None" : info.cardState.map(String.init) ?? "?")
                }
            }
            if let wake = state.model?.wake {
                Section(
                    header: Text("Wake over Bluetooth"),
                    footer: Text("After waking the camera, join its \(state.model?.ssidPrefix ?? "")… network in Settings → Wi-Fi, then come back. With several cameras, the strongest signal is usually the nearest.")
                ) {
                    ForEach(waker.feeders) { feeder in
                        VStack(alignment: .leading) {
                            HStack {
                                Text(feeder.name)
                                Spacer()
                                Text("\(feeder.rssi) dBm").foregroundColor(.secondary)
                            }
                            ProgressView(value: min(max(Double(feeder.rssi + 100) / 60, 0), 1))
                            HStack {
                                Button("Wake") { waker.set(feeder, on: true) }
                                Spacer()
                                Button("Wi-Fi off") { waker.set(feeder, on: false) }
                            }
                            // Keeps the two buttons of a row independent.
                            .buttonStyle(.borderless)
                            .disabled(waker.busy)
                        }
                    }
                    Button("Find cameras") { waker.scan(wake) }
                    if !waker.status.isEmpty {
                        Text(waker.status).font(.footnote)
                    }
                }
            }
        }
        .navigationTitle("Birdcam")
        .onDisappear { waker.stop() }
    }

    private func row(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label)
            Spacer()
            Text(value).foregroundColor(.secondary)
        }
    }
}

struct SettingsScreen: View {
    @EnvironmentObject var state: AppState
    @State private var settings: [Setting] = []

    var body: some View {
        Form {
            ForEach(settings) { setting in
                Picker(title(setting.key), selection: selection(setting)) {
                    ForEach(setting.choices, id: \.self) { choice in
                        Text(choice.label).tag(choice.value)
                    }
                }
            }
            Button("Set camera clock to this phone's time") {
                state.run { try await $0.send("sync_clock") }
            }
        }
        .navigationTitle("Settings")
        .onAppear(perform: load)
        .onChange(of: state.connected) { if $0 { load() } }
    }

    private func title(_ key: String) -> String {
        key.replacingOccurrences(of: "_", with: " ").capitalized
    }

    private func selection(_ setting: Setting) -> Binding<Int> {
        Binding(
            get: { setting.current ?? -1 },
            set: { value in
                guard value != setting.current else { return }
                state.run { camera in
                    try await camera.send("set_setting", ["key": setting.key, "value": String(label(setting, value))])
                    let fresh: [Setting] = try await camera.call("settings")
                    await MainActor.run { settings = fresh }
                }
            })
    }

    private func label(_ setting: Setting, _ value: Int) -> String {
        setting.choices.first { $0.value == value }?.label ?? String(value)
    }

    private func load() {
        guard state.connected else { return }
        state.run { camera in
            let fresh: [Setting] = try await camera.call("settings")
            await MainActor.run { settings = fresh }
        }
    }
}

struct FilesScreen: View {
    private struct Shared: Identifiable {
        let url: URL
        var id: String { url.path }
    }

    @EnvironmentObject var state: AppState
    @State private var files: [MediaFile] = []
    @State private var shared: Shared?
    @State private var doomed: MediaFile?
    @State private var downloading: String?

    private var cache: String {
        FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].path
    }

    var body: some View {
        List {
            if files.isEmpty {
                Text("No files").foregroundColor(.secondary)
            }
            ForEach(files) { file in
                Button { download(file) } label: {
                    HStack {
                        Thumbnail(file: file, dir: cache)
                        VStack(alignment: .leading) {
                            Text(file.name)
                            Text(file.time ?? "").font(.footnote).foregroundColor(.secondary)
                        }
                        if downloading == file.id {
                            Spacer()
                            ProgressView()
                        }
                    }
                }
                .disabled(downloading != nil)
                .swipeActions(allowsFullSwipe: false) {
                    Button("Delete", role: .destructive) { doomed = file }
                }
            }
        }
        .navigationTitle("Files")
        .refreshable { load() }
        .onAppear(perform: load)
        .onChange(of: state.connected) { if $0 { load() } }
        .sheet(item: $shared) { ShareSheet(url: $0.url) }
        .confirmationDialog(
            "Delete \(doomed?.name ?? "") from the card? This cannot be undone.",
            isPresented: Binding(get: { doomed != nil }, set: { if !$0 { doomed = nil } }),
            titleVisibility: .visible
        ) {
            Button("Delete", role: .destructive) {
                guard let file = doomed else { return }
                state.run { camera in
                    try await camera.send("delete_file", ["path": file.path, "confirm": true])
                    await MainActor.run { load() }
                }
            }
        }
    }

    private func load() {
        guard state.connected else { return }
        state.run { camera in
            let fresh: [MediaFile] = try await camera.call("files")
            await MainActor.run { files = fresh }
        }
    }

    private func download(_ file: MediaFile) {
        downloading = file.id
        state.run { camera in
            do {
                let local: LocalFile = try await camera.call("download", ["file": file.json, "dir": cache])
                await MainActor.run {
                    downloading = nil
                    shared = Shared(url: URL(fileURLWithPath: local.path))
                }
            } catch {
                await MainActor.run { downloading = nil }
                throw error
            }
        }
    }
}

private struct Thumbnail: View {
    @EnvironmentObject var state: AppState
    let file: MediaFile
    let dir: String
    @State private var image: UIImage?

    var body: some View {
        ZStack {
            Color.gray.opacity(0.3)
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
            }
        }
        .frame(width: 64, height: 36)
        .clipped()
        .task {
            guard image == nil, let camera = state.camera else { return }
            let local: LocalFile? = try? await camera.call("thumbnail", ["file": file.json, "dir": dir])
            if let local { image = UIImage(contentsOfFile: local.path) }
        }
    }
}

private struct ShareSheet: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
