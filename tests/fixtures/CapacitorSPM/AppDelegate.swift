import UIKit
import Capacitor
import CapApp_SPM

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        let message = capacitorHello() + " / " + capAppHello()
        print(message)
        return true
    }
}
