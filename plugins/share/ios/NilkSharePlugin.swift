import UIKit

/// nilk-share on iOS: UIActivityViewController.
final class NilkSharePlugin: NilkPlugin {
    let channel = "nilk.share"
    private var host: NilkPluginHost?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        guard call.method == "text" else {
            return call.error("unimplemented", "nilk.share has no \(call.method)")
        }
        guard let presenter = host?.viewController else {
            return call.error("no_view_controller", "nothing to present the share sheet from")
        }
        let sheet = UIActivityViewController(
            activityItems: [call.arg("text") as String? ?? ""], applicationActivities: nil)
        if let subject: String = call.arg("subject") {
            sheet.setValue(subject, forKey: "subject")
        }
        // iPad shows it as a popover: anchor it to the middle of the screen.
        if let popover = sheet.popoverPresentationController {
            popover.sourceView = presenter.view
            popover.sourceRect = CGRect(x: presenter.view.bounds.midX, y: presenter.view.bounds.midY, width: 0, height: 0)
            popover.permittedArrowDirections = []
        }
        presenter.present(sheet, animated: true) { call.success() }
    }
}
