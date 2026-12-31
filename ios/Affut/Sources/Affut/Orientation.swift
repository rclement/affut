import SwiftUI

/// Turns the screen for full screen, even with the rotation lock on.
final class Orientation: NSObject, UIApplicationDelegate {
    private static var allowed: UIInterfaceOrientationMask = .allButUpsideDown

    func application(_ application: UIApplication,
                     supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        Self.allowed
    }

    /// Hold the screen in landscape, or let it go back to upright.
    static func landscape(_ on: Bool) {
        allowed = on ? .landscape : .allButUpsideDown
        if #available(iOS 16.0, *) {
            for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
                scene.windows.first?.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
                scene.requestGeometryUpdate(.iOS(interfaceOrientations: on ? .landscape : .portrait))
            }
        } else {
            let wanted: UIInterfaceOrientation = on ? .landscapeRight : .portrait
            UIDevice.current.setValue(wanted.rawValue, forKey: "orientation")
            UIViewController.attemptRotationToDeviceOrientation()
        }
    }
}
