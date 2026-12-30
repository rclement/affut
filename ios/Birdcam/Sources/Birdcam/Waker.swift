import CoreBluetooth
import SwiftUI

/// Finds feeders over Bluetooth LE and switches their Wi-Fi on or off, using
/// the wake profile the Rust library describes. Remembers the camera you chose.
final class Waker: NSObject, ObservableObject, CBCentralManagerDelegate, CBPeripheralDelegate {
    struct Feeder: Identifiable {
        let peripheral: CBPeripheral
        let name: String
        var rssi: Int
        var id: UUID { peripheral.identifier }
    }

    enum Phase: Equatable {
        case idle, searching, waking, awake, off
        case failed(String)
    }

    @Published private(set) var feeders: [Feeder] = []
    @Published private(set) var phase = Phase.idle
    /// The camera to wake without asking.
    @Published private(set) var remembered = UserDefaults.standard.string(forKey: "camera").flatMap(UUID.init)
    /// Cleared once you turn the Wi-Fi off, so it is not turned straight back on.
    private(set) var mayWakeAlone = true
    private(set) var lastWake = Date.distantPast

    private var central: CBCentralManager?
    private var profile: WakeProfile?
    /// Command to send as soon as the remembered camera is seen.
    private var pending: Bool?
    private var target: CBPeripheral?
    private var sendingOn = true
    private var timeout: DispatchWorkItem?

    var busy: Bool { phase == .waking || target != nil }

    /// List the cameras in range.
    func search(_ profile: WakeProfile) {
        guard target == nil, phase != .searching else { return }
        begin(profile, pending: nil)
    }

    /// Switch the remembered camera's Wi-Fi.
    func switchWifi(_ profile: WakeProfile, on: Bool) {
        guard target == nil, remembered != nil else { return }
        mayWakeAlone = on
        if on { lastWake = Date() }
        begin(profile, pending: on)
    }

    /// Remember a camera from the list and wake it.
    func choose(_ feeder: Feeder) {
        guard target == nil else { return }
        remembered = feeder.id
        UserDefaults.standard.set(feeder.id.uuidString, forKey: "camera")
        mayWakeAlone = true
        lastWake = Date()
        send(feeder.peripheral, on: true)
    }

    func forget() {
        remembered = nil
        UserDefaults.standard.removeObject(forKey: "camera")
        UserDefaults.standard.removeObject(forKey: "network")
        stop()
    }

    func stop() {
        if central?.state == .poweredOn { central?.stopScan() }
        pending = nil
        finish(.idle)
    }

    private func begin(_ profile: WakeProfile, pending: Bool?) {
        timeout?.cancel()
        self.profile = profile
        self.pending = pending
        feeders = []
        phase = pending == nil ? .searching : .waking
        if let central {
            startScan(central)
        } else {
            // Callbacks arrive on the main queue.
            central = CBCentralManager(delegate: self, queue: nil)
        }
    }

    private func startScan(_ central: CBCentralManager) {
        guard phase == .searching || phase == .waking, target == nil else { return }
        guard central.state == .poweredOn else {
            if central.state == .unauthorized {
                phase = .failed("Allow Bluetooth for Birdcam in Settings.")
            } else if central.state == .poweredOff {
                phase = .failed("Turn Bluetooth on, then try again.")
            }
            return
        }
        central.scanForPeripherals(withServices: nil, options: [CBCentralManagerScanOptionAllowDuplicatesKey: true])
        if pending != nil {
            expire(after: 15, "Your camera is not in range. Move closer and try again.")
        }
    }

    private func send(_ peripheral: CBPeripheral, on: Bool) {
        guard let central else { return }
        central.stopScan()
        pending = nil
        sendingOn = on
        phase = .waking
        target = peripheral
        peripheral.delegate = self
        central.connect(peripheral)
        expire(after: 15, "The camera did not answer.")
    }

    private func expire(after seconds: Double, _ reason: String) {
        timeout?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.central?.stopScan()
            self?.pending = nil
            self?.finish(.failed(reason))
        }
        timeout = work
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: work)
    }

    /// Always disconnects: a connected feeder stops advertising.
    private func finish(_ next: Phase) {
        timeout?.cancel()
        if let target { central?.cancelPeripheralConnection(target) }
        target = nil
        phase = next
    }

    func centralManagerDidUpdateState(_ central: CBCentralManager) {
        // Also retries after Bluetooth was off when asked.
        if case .failed = phase, central.state == .poweredOn {
            phase = pending == nil ? .searching : .waking
        }
        startScan(central)
    }

    func centralManager(_ central: CBCentralManager, didDiscover peripheral: CBPeripheral,
                        advertisementData: [String: Any], rssi: NSNumber) {
        let name = advertisementData[CBAdvertisementDataLocalNameKey] as? String ?? peripheral.name
        guard let name, let profile, name.hasPrefix(profile.namePrefix), rssi.intValue < 0 else { return }
        if let pending, peripheral.identifier == remembered {
            send(peripheral, on: pending)
        } else if let i = feeders.firstIndex(where: { $0.id == peripheral.identifier }) {
            feeders[i].rssi = rssi.intValue
        } else {
            feeders.append(Feeder(peripheral: peripheral, name: name, rssi: rssi.intValue))
        }
    }

    func centralManager(_ central: CBCentralManager, didConnect peripheral: CBPeripheral) {
        peripheral.discoverServices(nil)
    }

    func centralManager(_ central: CBCentralManager, didFailToConnect peripheral: CBPeripheral, error: Error?) {
        finish(.failed(error?.localizedDescription ?? "Could not connect."))
    }

    func peripheral(_ peripheral: CBPeripheral, didDiscoverServices error: Error?) {
        for service in peripheral.services ?? [] {
            peripheral.discoverCharacteristics(nil, for: service)
        }
    }

    func peripheral(_ peripheral: CBPeripheral, didDiscoverCharacteristicsFor service: CBService, error: Error?) {
        guard let profile, peripheral === target else { return }
        let wanted = CBUUID(string: profile.commandCharacteristic)
        if let characteristic = service.characteristics?.first(where: { $0.uuid == wanted }) {
            let message = sendingOn ? profile.wifiOn : profile.wifiOff
            peripheral.writeValue(Data(message.utf8), for: characteristic, type: .withResponse)
        }
    }

    func peripheral(_ peripheral: CBPeripheral, didWriteValueFor characteristic: CBCharacteristic, error: Error?) {
        if let error {
            finish(.failed(error.localizedDescription))
            return
        }
        // Give the camera a moment before the link drops.
        let next: Phase = sendingOn ? .awake : .off
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self] in
            if self?.target === peripheral { self?.finish(next) }
        }
    }
}
