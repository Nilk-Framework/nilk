import UIKit

/// The scene delegate hands control to Rust; this only creates the plugins
/// early, as some must be set up before launch finishes (the notification
/// center's delegate, to hear about the tap that launched the app).
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        NilkPlugins.load()
        return true
    }
}
