import UIKit

/// nilk-alert on iOS: UIAlertController, as an alert or an action sheet.
///
/// The answer is `{index, text}` for a tapped action, or nothing when an
/// action sheet is dismissed by a tap outside it (iPad).
final class NilkAlertPlugin: NSObject, NilkPlugin {
    let channel = "nilk.alert"
    private var host: NilkPluginHost?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    // Calls arrive on the main thread, where alerts are presented.
    func onCall(_ call: NilkCall) {
        guard call.method == "show" else {
            call.error("unimplemented", "nilk.alert has no method \(call.method)")
            return
        }
        guard let args = call.args as? [String: Any?] else {
            call.error("decode", "show takes an alert")
            return
        }
        guard let presenter = host?.viewController else {
            call.success(nil)
            return
        }

        let title = args["title"] as? String
        let message = args["message"] as? String
        let sheet = args["style"] as? String == "sheet"
        let actions = (args["actions"] as? [Any?] ?? []).compactMap { $0 as? [String: Any?] }
        let placeholder = args["text_field_placeholder"] as? String

        // An action sheet can't hold a text field: it shows as an alert.
        let style: UIAlertController.Style =
            sheet && placeholder == nil ? .actionSheet : .alert
        let controller = UIAlertController(
            title: title?.isEmpty == true ? nil : title,
            message: message,
            preferredStyle: style
        )
        if let placeholder {
            controller.addTextField { $0.placeholder = placeholder }
        }

        // Answer once, whichever way the controller closes.
        let answered = Answered()
        let answer: (Int?) -> Void = { [weak controller] index in
            guard !answered.done else { return }
            answered.done = true
            guard let index else {
                call.success(nil)
                return
            }
            let text = controller?.textFields?.first?.text
            call.success(["index": index, "text": text ?? NSNull()] as [String: Any])
        }

        var hasCancel = false
        for (index, action) in actions.enumerated() {
            let uiStyle: UIAlertAction.Style
            switch action["style"] as? String {
            // UIAlertController allows only one cancel action.
            case "cancel" where !hasCancel:
                uiStyle = .cancel
                hasCancel = true
            case "destructive": uiStyle = .destructive
            default: uiStyle = .default
            }
            controller.addAction(UIAlertAction(
                title: action["label"] as? String ?? "", style: uiStyle
            ) { _ in answer(index) })
        }
        if actions.isEmpty {
            // An alert with no actions still needs a way out.
            controller.addAction(UIAlertAction(title: "OK", style: .default) { _ in answer(nil) })
        } else if style == .actionSheet, !hasCancel {
            // A tap outside an iPad popover closes it without an action.
            controller.addAction(UIAlertAction(title: "Cancel", style: .cancel) { _ in answer(nil) })
        }

        // An action sheet on iPad is a popover and needs an anchor.
        if let popover = controller.popoverPresentationController, let view = presenter.view {
            popover.sourceView = view
            popover.sourceRect = CGRect(x: view.bounds.midX, y: view.bounds.maxY, width: 0, height: 0)
            popover.permittedArrowDirections = []
        }
        presenter.present(controller, animated: true)
    }
}

/// Whether a call has been answered, shared by the actions' handlers.
private final class Answered {
    var done = false
}
