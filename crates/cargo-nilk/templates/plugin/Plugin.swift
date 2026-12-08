import UIKit

/// The iOS side of {{crate_name}}. Nilk calls it on the main thread.
final class {{class}}: NilkPlugin {
    let channel = "{{channel}}"

    private var host: NilkPluginHost?
    private var timer: Timer?
    private var ticks: Int64 = 0

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        switch call.method {
        // A Rust struct arrives as a dictionary, and goes back as one.
        case "platform":
            call.success(["os": "iOS", "version": UIDevice.current.systemVersion])
        case "greet":
            call.success("Hello, \(call.args as? String ?? "?"), from Swift")
        default:
            call.error("unimplemented", "no method \(call.method)")
        }
    }

    func onListen(_ event: String) {
        guard event == "tick" else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            guard let self = self else { return }
            self.ticks += 1
            self.host?.emit(self.channel, "tick", self.ticks)
        }
    }

    func onCancel(_ event: String) {
        guard event == "tick" else { return }
        timer?.invalidate()
        timer = nil
    }
}
