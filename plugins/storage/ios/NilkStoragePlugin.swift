import Foundation

/// nilk-storage on iOS: a UserDefaults suite, values as CBOR Data.
final class NilkStoragePlugin: NilkPlugin {
    let channel = "nilk.storage"
    private let suite = "nilk.storage"
    private lazy var defaults = UserDefaults(suiteName: suite) ?? .standard

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "get":
            call.success(defaults.data(forKey: call.args as? String ?? ""))
        case "set":
            guard let key: String = call.arg("key"), let value: Data = call.arg("value") else {
                return call.error("invalid", "set needs a key and a value")
            }
            defaults.set(value, forKey: key)
            call.success()
        case "remove":
            defaults.removeObject(forKey: call.args as? String ?? "")
            call.success()
        case "keys":
            let keys = defaults.persistentDomain(forName: suite)?.keys.map { $0 } ?? []
            call.success(keys)
        case "clear":
            defaults.removePersistentDomain(forName: suite)
            call.success()
        default:
            call.error("unimplemented", "nilk.storage has no \(call.method)")
        }
    }
}
