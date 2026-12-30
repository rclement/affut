import SwiftUI

/// The cameras found over Bluetooth, nearest first. Tapping one remembers it.
struct FeederList: View {
    @ObservedObject var waker: Waker

    var body: some View {
        ForEach(waker.feeders.sorted { $0.rssi > $1.rssi }) { feeder in
            Button { waker.choose(feeder) } label: {
                HStack {
                    Text(feeder.name)
                    Spacer()
                    ProgressView(value: min(max(Double(feeder.rssi + 100) / 60, 0), 1))
                        .frame(width: 70)
                }
            }
            .disabled(waker.busy)
        }
    }
}

/// What to do while the camera is not reachable.
struct ConnectGuide: View {
    let model: CameraModel?
    @ObservedObject var waker: Waker

    private var network: String {
        UserDefaults.standard.string(forKey: "network") ?? "\(model?.ssidPrefix ?? "")…"
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                Image(systemName: "dot.radiowaves.left.and.right").font(.system(size: 52))
                if let wake = model?.wake {
                    content(wake)
                } else {
                    Text("Join the camera's Wi-Fi in Settings → Wi-Fi.")
                }
                HStack(spacing: 8) {
                    ProgressView()
                    Text("Looking for the camera on Wi-Fi").font(.footnote).foregroundColor(.secondary)
                }
                .padding(.top)
            }
            .multilineTextAlignment(.center)
            .padding(32)
            .frame(maxWidth: 480)
            .frame(maxWidth: .infinity)
        }
    }

    @ViewBuilder
    private func content(_ wake: WakeProfile) -> some View {
        if waker.remembered == nil {
            title("Choose your camera")
            if waker.feeders.isEmpty {
                Text("Stand near the feeder.").foregroundColor(.secondary)
            } else {
                Text("The strongest signal is usually the nearest.").foregroundColor(.secondary)
                VStack(spacing: 16) { FeederList(waker: waker) }
            }
            status
            if waker.phase != .searching && waker.phase != .waking {
                Button("Search again") { waker.search(wake) }.buttonStyle(.bordered)
            }
        } else {
            title(waker.phase == .awake ? "Now join its Wi-Fi" : "Connect to your camera")
            VStack(alignment: .leading, spacing: 12) {
                step(1, "Wake the camera", done: waker.phase == .awake)
                step(2, "Join \(network): swipe down from the top right corner and press and hold the Wi-Fi button, or use Settings → Wi-Fi. The network takes about 15 seconds to appear.", done: false)
                step(3, "Return here. The picture starts by itself.", done: false)
            }
            .multilineTextAlignment(.leading)
            status
            Button(waker.phase == .awake ? "Wake again" : "Wake camera") { waker.switchWifi(wake, on: true) }
                .buttonStyle(.borderedProminent)
                .disabled(waker.busy)
            Button("Choose another camera") {
                waker.forget()
                waker.search(wake)
            }
            .font(.footnote)
        }
    }

    @ViewBuilder
    private var status: some View {
        switch waker.phase {
        case .searching: Text("Searching over Bluetooth…")
        case .waking: Text("Waking the camera…")
        case .off: Text("The camera's Wi-Fi is turning off.")
        case .failed(let reason): Text(reason).foregroundColor(.orange)
        case .idle, .awake: EmptyView()
        }
    }

    private func title(_ text: String) -> some View {
        Text(text).font(.title2.bold())
    }

    private func step(_ number: Int, _ text: String, done: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: done ? "checkmark.circle.fill" : "\(number).circle")
                .foregroundColor(done ? .green : .secondary)
            Text(text).fixedSize(horizontal: false, vertical: true)
        }
    }
}
