import UIKit

/// nilk-toast on iOS: a pill drawn with UIKit that slides in above the safe
/// area of the app's window.
///
/// iOS has no system snackbar. One toast shows at a time; the rest wait in a
/// queue. A toast leaves when its time is up, when its action is tapped,
/// when it is swiped down or when `dismiss` is called. A toast whose action
/// was not tapped reports `action_dropped`, so Rust can let the action go.
final class NilkToastPlugin: NSObject, NilkPlugin {
    let channel = "nilk.toast"
    private var host: NilkPluginHost?

    private struct Item {
        let message: String
        let durationSecs: Int64
        let actionLabel: String?
        let actionId: Int64?
    }

    private var queue: [Item] = []
    private var current: Item?
    private var toastView: UIView?
    private var tapped = false
    private var dismissWork: DispatchWorkItem?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    // Calls arrive on the main thread, where views are touched.
    func onCall(_ call: NilkCall) {
        switch call.method {
        case "show":
            guard let args = call.args as? [String: Any?] else {
                call.error("decode", "show takes a toast")
                return
            }
            // CBOR integers arrive as Int64.
            queue.append(Item(
                message: args["message"] as? String ?? "",
                durationSecs: args["duration_secs"] as? Int64 ?? 3,
                actionLabel: args["action_label"] as? String,
                actionId: args["action_id"] as? Int64
            ))
            call.success()
            showNext()
        case "dismiss":
            hide()
            call.success()
        default:
            call.error("unimplemented", "nilk.toast has no method \(call.method)")
        }
    }

    private func showNext() {
        guard current == nil, !queue.isEmpty,
              let window = host?.viewController?.view.window else { return }
        let item = queue.removeFirst()
        current = item
        tapped = false

        let container = UIView()
        container.backgroundColor = UIColor(white: 0.15, alpha: 0.95)
        container.layer.cornerRadius = 12
        container.translatesAutoresizingMaskIntoConstraints = false

        let label = UILabel()
        label.text = item.message
        label.textColor = .white
        label.font = .preferredFont(forTextStyle: .subheadline)
        label.adjustsFontForContentSizeCategory = true
        label.numberOfLines = 3
        label.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(label)
        var labelTrailing = container.trailingAnchor

        if let actionLabel = item.actionLabel, let id = item.actionId {
            let button = UIButton(type: .system)
            button.setTitle(actionLabel, for: .normal)
            button.setTitleColor(UIColor(red: 0.4, green: 0.8, blue: 1.0, alpha: 1), for: .normal)
            button.titleLabel?.font = .boldSystemFont(ofSize: 15)
            button.translatesAutoresizingMaskIntoConstraints = false
            button.setContentCompressionResistancePriority(.required, for: .horizontal)
            container.addSubview(button)
            button.addAction(UIAction { [weak self] _ in
                guard let self, !self.tapped, self.toastView === container else { return }
                self.tapped = true
                self.host?.emit(self.channel, "action_tapped", id)
                self.hide()
            }, for: .touchUpInside)
            NSLayoutConstraint.activate([
                button.centerYAnchor.constraint(equalTo: container.centerYAnchor),
                button.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -12),
                button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
            ])
            labelTrailing = button.leadingAnchor
        }

        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 16),
            label.trailingAnchor.constraint(equalTo: labelTrailing, constant: -8),
            label.topAnchor.constraint(equalTo: container.topAnchor, constant: 14),
            label.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -14),
        ])

        window.addSubview(container)
        let guide = window.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            container.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            container.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),
            container.bottomAnchor.constraint(equalTo: guide.bottomAnchor, constant: -16),
        ])

        let swipe = UISwipeGestureRecognizer(target: self, action: #selector(swiped))
        swipe.direction = .down
        container.addGestureRecognizer(swipe)

        container.transform = CGAffineTransform(translationX: 0, y: 80)
        container.alpha = 0
        UIView.animate(withDuration: 0.25) {
            container.transform = .identity
            container.alpha = 1
        }
        toastView = container
        // VoiceOver reads the message; the action button stays reachable.
        UIAccessibility.post(notification: .announcement, argument: item.message)

        if item.durationSecs > 0 {
            let work = DispatchWorkItem { [weak self] in self?.hide() }
            dismissWork = work
            DispatchQueue.main.asyncAfter(
                deadline: .now() + .seconds(Int(item.durationSecs)), execute: work)
        }
    }

    /// Takes the current toast off screen, then shows the next one.
    private func hide() {
        dismissWork?.cancel()
        dismissWork = nil
        guard let item = current else { return }
        current = nil
        if !tapped, let id = item.actionId {
            host?.emit(channel, "action_dropped", id)
        }
        guard let view = toastView else {
            showNext()
            return
        }
        toastView = nil
        UIView.animate(withDuration: 0.2, animations: {
            view.transform = CGAffineTransform(translationX: 0, y: 80)
            view.alpha = 0
        }, completion: { [weak self] _ in
            view.removeFromSuperview()
            self?.showNext()
        })
    }

    @objc private func swiped() {
        hide()
    }
}
