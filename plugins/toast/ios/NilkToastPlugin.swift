import UIKit

/// nilk-toast on iOS: a Nilk-drawn overlay that slides in above the safe area.
///
/// iOS has no system snackbar, so this draws a rounded pill that animates in
/// from the bottom, stays for the requested duration, then slides out.
/// One toast is visible at a time; new ones queue behind it.
final class NilkToastPlugin: NSObject, NilkPlugin {
    let channel = "nilk.toast"
    private var host: NilkPluginHost?
    private var queue: [[String: Any?]] = []
    private var toastView: UIView?
    private var dismissWork: DispatchWorkItem?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "show":
            let args = call.args as? [String: Any?] ?? [:]
            queue.append(args)
            call.success()
            showNext()
        case "dismiss":
            dismissCurrent()
            call.success()
        default:
            call.error("unimplemented", "unknown method: \(call.method)")
        }
    }

    private func showNext() {
        guard toastView == nil, !queue.isEmpty else { return }
        let item = queue.removeFirst()

        let message = item["message"] as? String ?? ""
        let durationSecs = item["duration_secs"] as? Int ?? 3
        let actionLabel = item["action_label"] as? String
        let actionId = item["action_id"] as? Int64

        guard let window = host?.viewController?.view.window else { return }

        // Container
        let container = UIView()
        container.backgroundColor = UIColor(white: 0.15, alpha: 0.95)
        container.layer.cornerRadius = 12
        container.translatesAutoresizingMaskIntoConstraints = false
        container.accessibilityLabel = message
        container.isAccessibilityElement = true

        // Message label
        let label = UILabel()
        label.text = message
        label.textColor = .white
        label.font = .systemFont(ofSize: 14)
        label.numberOfLines = 0
        label.translatesAutoresizingMaskIntoConstraints = false

        container.addSubview(label)
        var trailingAnchor = container.trailingAnchor

        // Action button
        if let actionLabel, let actionId {
            let button = UIButton(type: .system)
            button.setTitle(actionLabel, for: .normal)
            button.setTitleColor(UIColor(red: 0.4, green: 0.8, blue: 1.0, alpha: 1), for: .normal)
            button.titleLabel?.font = .boldSystemFont(ofSize: 14)
            button.translatesAutoresizingMaskIntoConstraints = false
            container.addSubview(button)

            let capturedId = actionId
            button.addAction(UIAction { [weak self] _ in
                self?.host?.emit(self?.channel ?? "", "action_tapped", capturedId)
                self?.dismissCurrent()
            }, for: .touchUpInside)

            NSLayoutConstraint.activate([
                button.centerYAnchor.constraint(equalTo: container.centerYAnchor),
                button.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -16),
            ])
            trailingAnchor = button.leadingAnchor
        }

        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 16),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8),
            label.topAnchor.constraint(equalTo: container.topAnchor, constant: 12),
            label.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -12),
        ])

        window.addSubview(container)
        let safeBottom = window.safeAreaInsets.bottom
        NSLayoutConstraint.activate([
            container.leadingAnchor.constraint(equalTo: window.leadingAnchor, constant: 16),
            container.trailingAnchor.constraint(equalTo: window.trailingAnchor, constant: -16),
            container.bottomAnchor.constraint(equalTo: window.bottomAnchor, constant: -(safeBottom + 16)),
        ])

        // Swipe to dismiss
        let swipe = UISwipeGestureRecognizer(target: self, action: #selector(handleSwipe))
        swipe.direction = .down
        container.addGestureRecognizer(swipe)

        // Animate in
        container.transform = CGAffineTransform(translationX: 0, y: 80)
        container.alpha = 0
        UIView.animate(withDuration: 0.25) {
            container.transform = .identity
            container.alpha = 1
        }

        toastView = container

        if durationSecs > 0 {
            let work = DispatchWorkItem { [weak self] in self?.dismissCurrent() }
            dismissWork = work
            DispatchQueue.main.asyncAfter(deadline: .now() + .seconds(durationSecs), execute: work)
        }
    }

    private func dismissCurrent() {
        dismissWork?.cancel()
        dismissWork = nil
        guard let view = toastView else { return }
        toastView = nil
        UIView.animate(withDuration: 0.2, animations: {
            view.transform = CGAffineTransform(translationX: 0, y: 80)
            view.alpha = 0
        }, completion: { _ in
            view.removeFromSuperview()
            self.showNext()
        })
    }

    @objc private func handleSwipe() {
        dismissCurrent()
    }
}
