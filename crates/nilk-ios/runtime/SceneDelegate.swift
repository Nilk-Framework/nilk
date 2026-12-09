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
        // A deep link that starts the app: its navigators start at its
        // screens. Plugins see it first (a wallet's answer is theirs).
        for context in connectionOptions.urlContexts where !NilkPlugins.openURL(context.url) {
            nilk_open_url(context.url.absoluteString)
        }
        nilk_start(Unmanaged.passUnretained(windowScene).toOpaque())
    }

    /// A deep link while the app runs; plugins see it first.
    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        for context in URLContexts where !NilkPlugins.openURL(context.url) {
            nilk_open_url(context.url.absoluteString)
        }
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
