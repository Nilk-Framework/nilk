import Foundation
import UserNotifications

/// nilk-notifications on iOS: UNUserNotificationCenter. The plugin is the
/// center's delegate (set as launch finishes), so it hears about the tap
/// that launched the app and shows notifications while the app is open.
final class NilkNotificationsPlugin: NSObject, NilkPlugin, UNUserNotificationCenterDelegate {
    let channel = "nilk.notifications"
    private var host: NilkPluginHost?
    private let center = UNUserNotificationCenter.current()
    /// Taps that came before Rust listened: the one that launched the app.
    private var early: [[String: Any?]] = []
    private var listening = false

    func attach(_ host: NilkPluginHost) {
        self.host = host
        center.delegate = self
    }

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "show", "schedule":
            let map = (call.method == "show" ? call.args : call.arg("notification") as Any?)
                as? [String: Any?] ?? [:]
            let id = map["id"] as? Int64 ?? 0
            let content = UNMutableNotificationContent()
            content.title = map["title"] as? String ?? ""
            content.body = map["body"] as? String ?? ""
            content.sound = .default
            if let payload = map["payload"] as? String {
                content.userInfo = ["nilk.payload": payload]
            }
            var trigger: UNNotificationTrigger?
            if call.method == "schedule" {
                let at = Double(call.arg("at") as Int64? ?? 0) / 1000
                let wait = at - Date().timeIntervalSince1970
                // A time trigger needs a positive interval: past times show now.
                if wait > 0 {
                    trigger = UNTimeIntervalNotificationTrigger(timeInterval: wait, repeats: false)
                }
            }
            center.getNotificationSettings { settings in
                switch settings.authorizationStatus {
                case .authorized, .provisional, .ephemeral: break
                default: return call.error("not_allowed", "the user hasn't allowed notifications")
                }
                let request = UNNotificationRequest(
                    identifier: Self.identifier(id), content: content, trigger: trigger)
                self.center.add(request) { error in
                    if let error = error {
                        call.error("notification", "\(error)")
                    } else {
                        call.success()
                    }
                }
            }
        case "cancel":
            let ids = [Self.identifier(call.args as? Int64 ?? 0)]
            center.removePendingNotificationRequests(withIdentifiers: ids)
            center.removeDeliveredNotifications(withIdentifiers: ids)
            call.success()
        case "cancel_all":
            center.removeAllPendingNotificationRequests()
            center.removeAllDeliveredNotifications()
            call.success()
        case "pending":
            center.getPendingNotificationRequests { requests in
                call.success(requests.compactMap { Self.id(of: $0.identifier) })
            }
        default:
            call.error("unimplemented", "nilk.notifications has no \(call.method)")
        }
    }

    func onListen(_ event: String) {
        guard event == "tap" else { return }
        listening = true
        for tap in early { host?.emit(channel, "tap", tap) }
        early.removeAll()
    }

    func onCancel(_ event: String) {
        if event == "tap" { listening = false }
    }

    private static func identifier(_ id: Int64) -> String { "nilk.\(id)" }

    private static func id(of identifier: String) -> Int64? {
        guard identifier.hasPrefix("nilk.") else { return nil }
        return Int64(identifier.dropFirst(5))
    }

    // Shows notifications while the app is in front too.
    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .list, .sound])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let request = response.notification.request
        if let id = Self.id(of: request.identifier) {
            let tap: [String: Any?] = [
                "id": id, "payload": request.content.userInfo["nilk.payload"] as? String,
            ]
            DispatchQueue.main.async {
                if self.listening {
                    self.host?.emit(self.channel, "tap", tap)
                } else {
                    self.early.append(tap)
                }
            }
        }
        completionHandler()
    }
}
