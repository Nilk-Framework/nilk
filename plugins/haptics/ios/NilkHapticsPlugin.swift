import UIKit

/// nilk-haptics on iOS: the UIKit feedback generators.
final class NilkHapticsPlugin: NilkPlugin {
    let channel = "nilk.haptics"

    func onCall(_ call: NilkCall) {
        let arg = call.args as? String ?? ""
        switch call.method {
        case "impact":
            let style: UIImpactFeedbackGenerator.FeedbackStyle =
                arg == "light" ? .light : arg == "heavy" ? .heavy : .medium
            UIImpactFeedbackGenerator(style: style).impactOccurred()
        case "selection":
            UISelectionFeedbackGenerator().selectionChanged()
        case "notification":
            let kind: UINotificationFeedbackGenerator.FeedbackType =
                arg == "success" ? .success : arg == "error" ? .error : .warning
            UINotificationFeedbackGenerator().notificationOccurred(kind)
        default:
            return call.error("unimplemented", "nilk.haptics has no \(call.method)")
        }
        call.success()
    }
}
