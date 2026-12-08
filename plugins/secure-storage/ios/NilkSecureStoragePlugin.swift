import Foundation
import Security

/// nilk-secure-storage on iOS: Keychain generic-password items, one per
/// name, readable after the first unlock and never leaving this device.
final class NilkSecureStoragePlugin: NilkPlugin {
    let channel = "nilk.secure_storage"
    /// Keychain calls can block: off the main thread, in order.
    private let queue = DispatchQueue(label: "nilk.secure_storage")

    private let base: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "nilk.secure_storage",
    ]

    func onCall(_ call: NilkCall) {
        queue.async { self.answer(call) }
    }

    private func answer(_ call: NilkCall) {
        switch call.method {
        case "get":
            var query = item(call.args as? String ?? "")
            query[kSecReturnData as String] = true
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            var out: AnyObject?
            let status = SecItemCopyMatching(query as CFDictionary, &out)
            if status == errSecItemNotFound { return call.success(nil) }
            guard status == errSecSuccess else { return fail(call, status) }
            call.success(out as? Data)
        case "set":
            guard let name: String = call.arg("key"), let value: Data = call.arg("value") else {
                return call.error("invalid", "set needs a key and a value")
            }
            let query = item(name)
            var status = SecItemUpdate(
                query as CFDictionary, [kSecValueData as String: value] as CFDictionary)
            if status == errSecItemNotFound {
                var add = query
                add[kSecValueData as String] = value
                add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
                status = SecItemAdd(add as CFDictionary, nil)
            }
            status == errSecSuccess ? call.success() : fail(call, status)
        case "remove":
            let status = SecItemDelete(item(call.args as? String ?? "") as CFDictionary)
            status == errSecSuccess || status == errSecItemNotFound
                ? call.success() : fail(call, status)
        case "keys":
            var query = base
            query[kSecReturnAttributes as String] = true
            query[kSecMatchLimit as String] = kSecMatchLimitAll
            var out: AnyObject?
            let status = SecItemCopyMatching(query as CFDictionary, &out)
            if status == errSecItemNotFound { return call.success([String]()) }
            guard status == errSecSuccess else { return fail(call, status) }
            let items = out as? [[String: Any]] ?? []
            call.success(items.compactMap { $0[kSecAttrAccount as String] as? String })
        case "clear":
            let status = SecItemDelete(base as CFDictionary)
            status == errSecSuccess || status == errSecItemNotFound
                ? call.success() : fail(call, status)
        default:
            call.error("unimplemented", "nilk.secure_storage has no \(call.method)")
        }
    }

    private func item(_ name: String) -> [String: Any] {
        var query = base
        query[kSecAttrAccount as String] = name
        return query
    }

    private func fail(_ call: NilkCall, _ status: OSStatus) {
        let message = SecCopyErrorMessageString(status, nil) as String? ?? "OSStatus \(status)"
        call.error("keychain", message)
    }
}
