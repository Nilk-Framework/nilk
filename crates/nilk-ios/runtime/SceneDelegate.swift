import NilkFFI
import UIKit

/// Thin shell: passes the window scene to Rust, which builds the window
/// and the UI. UIKit calls both methods on the main thread.
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let windowScene = scene as? UIWindowScene else { return }
        nilk_start(Unmanaged.passUnretained(windowScene).toOpaque())
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        nilk_stop()
    }
}
