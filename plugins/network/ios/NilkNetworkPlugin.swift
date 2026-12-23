import Foundation
import Network

/// nilk-network on iOS: the current path, from NWPathMonitor.
final class NilkNetworkPlugin: NilkPlugin {
    let channel = "nilk.network"
    private var host: NilkPluginHost?
    /// Set and cleared on the main thread.
    private var monitor: NWPathMonitor?
    private let queue = DispatchQueue(label: "dev.nilk.network")

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        guard call.method == "get" else {
            return call.error("unimplemented", "nilk.network has no \(call.method)")
        }
        // A monitor's first update is the path now; until then its
        // currentPath isn't meaningful, so use one of our own.
        let once = NWPathMonitor()
        var answered = false
        once.pathUpdateHandler = { path in
            // Serial on `queue`.
            guard !answered else { return }
            answered = true
            once.cancel()
            call.success(NilkNetworkPlugin.status(path))
        }
        once.start(queue: queue)
    }

    func onListen(_ event: String) {
        guard event == "change", monitor == nil else { return }
        let m = NWPathMonitor()
        var last: [String: Any]?
        // Called on `queue` with the path now, then on each change.
        m.pathUpdateHandler = { [weak self] path in
            guard let self = self else { return }
            let status = NilkNetworkPlugin.status(path)
            if let last = last, NSDictionary(dictionary: last).isEqual(to: status) { return }
            last = status
            self.host?.emit(self.channel, "change", status)
        }
        m.start(queue: queue)
        monitor = m
    }

    func onCancel(_ event: String) {
        guard event == "change" else { return }
        monitor?.cancel()
        monitor = nil
    }

    /// As `NetworkStatus` in Rust.
    static func status(_ path: NWPath) -> [String: Any] {
        let online = path.status == .satisfied
        let connection: String
        if !online {
            connection = "none"
        } else if path.usesInterfaceType(.wifi) {
            connection = "wifi"
        } else if path.usesInterfaceType(.cellular) {
            connection = "cellular"
        } else if path.usesInterfaceType(.wiredEthernet) {
            connection = "ethernet"
        } else {
            connection = "other"
        }
        // Expensive: cellular or a hotspot. Constrained: Low Data Mode.
        let metered = online && (path.isExpensive || path.isConstrained)
        return ["online": online, "connection": connection, "metered": metered]
    }
}
