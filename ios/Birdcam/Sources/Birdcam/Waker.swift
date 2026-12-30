import CoreBluetooth
import SwiftUI

/// Finds feeders over Bluetooth LE and switches their Wi-Fi on or off, using
/// the wake profile the Rust library describes.
final class Waker: NSObject, ObservableObject, CBCentralManagerDelegate, CBPeripheralDelegate {
    struct Feeder: Identifiable {
        let peripheral: CBPeripheral
        let name: String
        var rssi: Int
        var id: UUID { peripheral.identifier }
    }

    @Published private(set) var feeders: [Feeder] = []
    @Published private(set) var status = ""
    @Published private(set) var busy = false

    private var central: CBCentralManager?
    private var profile: WakeProfile?
    private var target: CBPeripheral?
    private var message = ""
    private var timeout: DispatchWorkItem?

    func scan(_ profile: WakeProfile) {
        self.profile = profile
        feeders = []
        if let central {
            startScan(central)
        } else {
            // Callbacks arrive on the main queue.
            central = CBCentralManager(delegate: self, queue: nil)
        }
    }

    func stop() {
        if central?.state == .poweredOn { central?.stopScan() }
        finish(status)
    }

    func set(_ feeder: Feeder, on: Bool) {
        guard let central, let profile, !busy else { return }
        busy = true
        status = "Connecting…"
        message = on ? profile.wifiOn : profile.wifiOff
        target = feeder.peripheral
        feeder.peripheral.delegate = self
        central.connect(feeder.peripheral)
        let work = DispatchWorkItem { [weak self] in self?.finish("The camera did not answer.") }
        timeout = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 15, execute: work)
    }

    /// Always disconnects: a connected feeder stops advertising.
    private func finish(_ text: String) {
        timeout?.cancel()
        if let target { central?.cancelPeripheralConnection(target) }
        target = nil
        busy = false
        status = text
    }

    private func startScan(_ central: CBCentralManager) {
        guard central.state == .poweredOn else {
            status = central.state == .unauthorized
                ? "Allow Bluetooth in Settings." : "Turn Bluetooth on."
            return
        }
        status = "Searching…"
        central.scanForPeripherals(withServices: nil, options: [CBCentralManagerScanOptionAllowDuplicatesKey: true])
    }

    func centralManagerDidUpdateState(_ central: CBCentralManager) {
        startScan(central)
    }

    func centralManager(_ central: CBCentralManager, didDiscover peripheral: CBPeripheral,
                        advertisementData: [String: Any], rssi: NSNumber) {
        let name = advertisementData[CBAdvertisementDataLocalNameKey] as? String ?? peripheral.name
        guard let name, let profile, name.hasPrefix(profile.namePrefix), rssi.intValue < 0 else { return }
        if let i = feeders.firstIndex(where: { $0.id == peripheral.identifier }) {
            feeders[i].rssi = rssi.intValue
        } else {
            feeders.append(Feeder(peripheral: peripheral, name: name, rssi: rssi.intValue))
        }
    }

    func centralManager(_ central: CBCentralManager, didConnect peripheral: CBPeripheral) {
        peripheral.discoverServices(nil)
    }

    func centralManager(_ central: CBCentralManager, didFailToConnect peripheral: CBPeripheral, error: Error?) {
        finish(error?.localizedDescription ?? "Could not connect.")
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
            peripheral.writeValue(Data(message.utf8), for: characteristic, type: .withResponse)
        }
    }

    func peripheral(_ peripheral: CBPeripheral, didWriteValueFor characteristic: CBCharacteristic, error: Error?) {
        if let error {
            finish(error.localizedDescription)
            return
        }
        let text = message == profile?.wifiOn
            ? "Sent. Now join the camera network in Settings → Wi-Fi." : "Sent. The Wi-Fi turns off shortly."
        // Give the camera a moment before the link drops.
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self] in
            if self?.target === peripheral { self?.finish(text) }
        }
    }
}
