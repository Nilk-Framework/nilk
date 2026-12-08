import UIKit

/// nilk-clipboard on iOS.
final class NilkClipboardPlugin: NilkPlugin {
    let channel = "nilk.clipboard"

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "get_text":
            call.success(UIPasteboard.general.string)
        case "set_text":
            UIPasteboard.general.string = call.args as? String ?? ""
            call.success()
        default:
            call.error("unimplemented", "nilk.clipboard has no \(call.method)")
        }
    }
}
