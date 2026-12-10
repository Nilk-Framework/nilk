import UIKit

/// nilk-url-launcher on iOS: UIApplication.open.
final class NilkUrlLauncherPlugin: NilkPlugin {
    let channel = "nilk.url_launcher"

    func onCall(_ call: NilkCall) {
        guard call.method == "launch" || call.method == "can_open" else {
            return call.error("unimplemented", "nilk.url_launcher has no \(call.method)")
        }
        guard let text = call.args as? String, let url = URL(string: text) else {
            return call.error("invalid_url", "not a URL")
        }
        if call.method == "can_open" {
            // Schemes outside LSApplicationQueriesSchemes answer false.
            return call.success(UIApplication.shared.canOpenURL(url))
        }
        UIApplication.shared.open(url, options: [:]) { opened in call.success(opened) }
    }
}
