import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    private var counter = Counter()

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        counter.value += 1
        return true
    }
}
