import UIKit

/// The iOS side of nilk-battery. Nilk calls it on the main thread.
final class NilkBatteryPlugin: NilkPlugin {
    let channel = "nilk_battery"

    private var host: NilkPluginHost?
    private var observers: [NSObjectProtocol] = []
    private var last: [String: Any]?

    func attach(_ host: NilkPluginHost) {
        self.host = host
        // Without it, the level is -1 and the state unknown.
        UIDevice.current.isBatteryMonitoringEnabled = true
    }

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "level":
            call.success(level())
        case "is_charging":
            call.success(charging())
        default:
            call.error("unimplemented", "no method \(call.method)")
        }
    }

    func onListen(_ event: String) {
        guard event == "change" else { return }
        let names = [UIDevice.batteryLevelDidChangeNotification, UIDevice.batteryStateDidChangeNotification]
        observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                self?.emit()
            }
        }
        // As on Android, a new listener gets the state at once.
        emit()
    }

    func onCancel(_ event: String) {
        guard event == "change" else { return }
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
        observers = []
        last = nil
    }

    // The level and state notifications can come together for one change.
    private func emit() {
        let state: [String: Any] = ["level": level(), "charging": charging()]
        if let last = last, NSDictionary(dictionary: last).isEqual(to: state) { return }
        last = state
        host?.emit(channel, "change", state)
    }

    // -1 where the level is unknown, as in the simulator.
    private func level() -> Double {
        max(Double(UIDevice.current.batteryLevel), 0)
    }

    // `.full` is only reported while plugged in.
    private func charging() -> Bool {
        let state = UIDevice.current.batteryState
        return state == .charging || state == .full
    }
}
