import UIKit

/// nilk-alert on iOS: UIAlertController (.alert and .actionSheet).
final class NilkAlertPlugin: NSObject, NilkPlugin {
    let channel = "nilk.alert"
    private var host: NilkPluginHost?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        guard call.method == "show" else {
            call.reject("unimplemented", "unknown method: \(call.method)")
            return
        }

        let args = call.args as? [String: Any?] ?? [:]
        let title = args["title"] as? String ?? ""
        let message = args["message"] as? String
        let style = args["style"] as? String ?? "alert"
        let actions = (args["actions"] as? [[String: Any?]]) ?? []
        let textFieldPlaceholder = args["text_field_placeholder"] as? String

        DispatchQueue.main.async { [weak self] in
            let preferredStyle: UIAlertController.Style =
                style == "sheet" ? .actionSheet : .alert

            let controller = UIAlertController(
                title: title,
                message: message,
                preferredStyle: preferredStyle
            )

            var textField: UITextField?
            if let placeholder = textFieldPlaceholder {
                controller.addTextField { tf in
                    tf.placeholder = placeholder
                    textField = tf
                }
            }

            var resolved = false
            func resolve(index: Int) {
                guard !resolved else { return }
                resolved = true
                let text = textField?.text
                call.resolve(["index": index, "text": text as Any])
            }

            for (index, action) in actions.enumerated() {
                let label = action["label"] as? String ?? ""
                let styleStr = action["style"] as? String ?? "default"
                let uiStyle: UIAlertAction.Style
                switch styleStr {
                case "cancel":      uiStyle = .cancel
                case "destructive": uiStyle = .destructive
                default:            uiStyle = .default
                }
                controller.addAction(UIAlertAction(title: label, style: uiStyle) { _ in
                    resolve(index: index)
                })
            }

            // Dismiss if the component unmounts before the user responds.
            call.onCancel {
                DispatchQueue.main.async { controller.dismiss(animated: true) }
            }

            // Provide a popover anchor for iPad action sheets.
            if preferredStyle == .actionSheet,
               let popover = controller.popoverPresentationController,
               let window = UIApplication.shared.windows.first(where: \.isKeyWindow) {
                popover.sourceView = window
                popover.sourceRect = CGRect(
                    x: window.bounds.midX, y: window.bounds.maxY,
                    width: 0, height: 0
                )
                popover.permittedArrowDirections = []
            }

            let presenter = UIApplication.shared.windows
                .first(where: \.isKeyWindow)?
                .rootViewController?
                .topMostPresented()
            presenter?.present(controller, animated: true)
        }
    }
}

private extension UIViewController {
    func topMostPresented() -> UIViewController {
        presentedViewController?.topMostPresented() ?? self
    }
}
