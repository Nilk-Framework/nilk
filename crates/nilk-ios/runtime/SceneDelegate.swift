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
        // Before Rust starts: plugins may be called during the first render.
        NilkPlugins.install()
        nilk_start(Unmanaged.passUnretained(windowScene).toOpaque())
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        nilk_stop()
    }

    // Foreground and background, as `AppState` in Rust.
    func sceneDidBecomeActive(_ scene: UIScene) { nilk_app_state(0) }
    func sceneWillResignActive(_ scene: UIScene) { nilk_app_state(1) }
    func sceneWillEnterForeground(_ scene: UIScene) { nilk_app_state(1) }
    func sceneDidEnterBackground(_ scene: UIScene) { nilk_app_state(2) }
}
