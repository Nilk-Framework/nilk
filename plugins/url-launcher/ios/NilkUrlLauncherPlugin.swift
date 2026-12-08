import UIKit

/// nilk-url-launcher on iOS: UIApplication.open.
final class NilkUrlLauncherPlugin: NilkPlugin {
    let channel = "nilk.url_launcher"

    func onCall(_ call: NilkCall) {
        guard call.method == "launch" else {
            return call.error("unimplemented", "nilk.url_launcher has no \(call.method)")
        }
        guard let text = call.args as? String, let url = URL(string: text) else {
            return call.error("invalid_url", "not a URL")
        }
        UIApplication.shared.open(url, options: [:]) { opened in call.success(opened) }
    }
}
