import SwiftUI

/// Changes that cut the connection or lose data. Each one asks first.
struct Administration: View {
    private enum Action: Identifiable {
        case name(String), password(String), restart, format, reset
        var id: String { key }

        /// What the shared core calls it.
        var key: String {
            switch self {
            case .name: return "wifi-name"
            case .password: return "wifi-password"
            case .restart: return "wifi-restart"
            case .format: return "format"
            case .reset: return "reset"
            }
        }

        var value: String {
            switch self {
            case .name(let value), .password(let value): return value
            default: return ""
            }
        }

        var title: String {
            switch self {
            case .name(let name): return "Rename the camera's network to \u{201C}\(name)\u{201D}?"
            case .password: return "Change the camera's Wi-Fi password?"
            case .restart: return "Restart the camera's Wi-Fi?"
            case .format: return "Erase the card?"
            case .reset: return "Reset the camera to factory settings?"
            }
        }

        var warning: String {
            switch self {
            case .name: return "Your iPhone will have to join the network under its new name."
            case .password: return "Keep a note of it: without it you cannot connect to the camera."
            case .restart: return "The connection drops. You may have to join the network again."
            case .format: return "Every photo and video on the card is lost. This cannot be undone."
            case .reset: return "All settings are lost, possibly including the network name and password."
            }
        }

        var button: String {
            switch self {
            case .name: return "Rename"
            case .password: return "Change password"
            case .restart: return "Restart"
            case .format: return "Erase card"
            case .reset: return "Reset camera"
            }
        }

        var done: String {
            switch self {
            case .name, .password:
                return "Saved. It applies once the camera's Wi-Fi has restarted."
            case .restart: return "The camera's Wi-Fi is restarting."
            case .format: return "The card was erased."
            case .reset: return "The camera was reset."
            }
        }
    }

    @EnvironmentObject var state: AppState
    @State private var name = ""
    @State private var password = ""
    @State private var again = ""
    @State private var asking: Action?

    private var nameOK: Bool { !name.isEmpty && name.utf8.count <= 32 }
    private var passwordOK: Bool {
        (8...63).contains(password.utf8.count) && password.allSatisfy(\.isASCII) && password == again
    }
    private var hasCard: Bool { state.info?.cardState.map { $0 != 0 } ?? false }

    var body: some View {
        Form {
            Section(header: Text("Network name")) {
                TextField(state.info?.ssid ?? "New name", text: $name)
                    .autocapitalization(.none)
                    .disableAutocorrection(true)
                Button("Rename") { asking = .name(name) }.disabled(!nameOK)
            }
            Section(header: Text("Wi-Fi password"), footer: Text("8 to 63 characters, without accents.")) {
                SecureField("New password", text: $password)
                SecureField("Same again", text: $again)
                Button("Change password") { asking = .password(password) }.disabled(!passwordOK)
            }
            Section(footer: Text("Restarting applies a new name or password.")) {
                Button("Restart the camera's Wi-Fi") { asking = .restart }
            }
            Section(header: Text("Erase")) {
                Button("Erase the card", role: .destructive) { asking = .format }.disabled(!hasCard)
                Button("Factory reset", role: .destructive) { asking = .reset }
            }
        }
        .disabled(!state.connected)
        .navigationTitle("Administration")
        .confirmationDialog(
            asking?.title ?? "",
            isPresented: Binding(get: { asking != nil }, set: { if !$0 { asking = nil } }),
            titleVisibility: .visible,
            presenting: asking
        ) { action in
            Button(action.button, role: .destructive) { perform(action) }
        } message: { action in
            Text(action.warning)
        }
    }

    private func perform(_ action: Action) {
        state.run { camera in
            try await camera.send("maintenance", ["action": action.key, "value": action.value, "confirm": true])
            await MainActor.run {
                switch action {
                case .name: name = ""
                case .password: (password, again) = ("", "")
                case .reset: UserDefaults.standard.removeObject(forKey: "network")
                default: break
                }
                state.message = action.done
            }
        }
    }
}
