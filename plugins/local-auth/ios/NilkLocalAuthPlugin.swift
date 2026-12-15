import Foundation
import LocalAuthentication
import Security

/// nilk-local-auth on iOS: LocalAuthentication's Face ID, Touch ID or
/// Optic ID, falling back to the passcode when the app allows it. Needs
/// NSFaceIDUsageDescription in Info.plist (the plugin adds a default).
///
/// Protected values are Keychain items readable only on this device, with
/// the passcode set, behind an access control of the biometrics enrolled
/// when they were stored (.biometryCurrentSet), or the passcode too. The
/// item keeps that biometric set's domain state in kSecAttrGeneric, so a
/// change reads as "invalidated" rather than as a missing item.
final class NilkLocalAuthPlugin: NilkPlugin {
    let channel = "nilk.local_auth"
    /// The context of the prompt showing, if any.
    private var showing: LAContext?
    /// Keychain reads that prompt block their thread: off the main one.
    private let queue = DispatchQueue(label: "nilk.local_auth")

    private let base: [String: Any] = [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String: "nilk.local_auth",
    ]

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "capabilities":
            call.success(capabilities())
        case "authenticate":
            authenticate(call)
        case "set_protected":
            setProtected(call)
        case "get_protected":
            getProtected(call)
        case "remove_protected":
            let status = SecItemDelete(item(call.args as? String ?? "") as CFDictionary)
            status == errSecSuccess || status == errSecItemNotFound
                ? call.success() : call.error("keychain", Self.message(status))
        default:
            call.error("unimplemented", "nilk.local_auth has no \(call.method)")
        }
    }

    private func capabilities() -> [String: Any] {
        let context = LAContext()
        var error: NSError?
        let enrolled = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
        // biometryType is set by canEvaluatePolicy, even when nothing is enrolled.
        var sensors: [String] = []
        switch context.biometryType {
        case .faceID: sensors.append("face")
        case .touchID: sensors.append("fingerprint")
        default:
            if #available(iOS 17.0, *), context.biometryType == .opticID { sensors.append("iris") }
        }
        let passcode = LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
        return ["biometrics": sensors, "enrolled": enrolled, "device_credential": passcode]
    }

    private func authenticate(_ call: NilkCall) {
        if showing != nil { return call.error("busy", "a prompt is already showing") }
        guard let title: String = call.arg("title") else {
            return call.error("invalid", "authenticate needs a title")
        }
        let subtitle: String? = call.arg("subtitle")
        let allowPasscode: Bool = call.arg("allow_device_credential") ?? false
        let context = LAContext()
        if let cancel: String = call.arg("cancel_label") { context.localizedCancelTitle = cancel }
        // Without the passcode, hide the "Enter Password" button.
        if !allowPasscode { context.localizedFallbackTitle = "" }
        let policy: LAPolicy = allowPasscode
            ? .deviceOwnerAuthentication : .deviceOwnerAuthenticationWithBiometrics

        var error: NSError?
        guard context.canEvaluatePolicy(policy, error: &error) else {
            let (code, message) = Self.code(error)
            return call.error(code, message)
        }
        showing = context
        context.evaluatePolicy(policy, localizedReason: subtitle ?? title) { ok, error in
            DispatchQueue.main.async {
                self.showing = nil
                if ok { return call.success() }
                let (code, message) = Self.code(error)
                call.error(code, message)
            }
        }
    }

    // Protected values.

    private func item(_ name: String) -> [String: Any] {
        var query = base
        query[kSecAttrAccount as String] = name
        return query
    }

    /// A context set up from the prompt the call carries.
    private func promptContext(_ prompt: [String: Any?]) -> (LAContext, String) {
        let context = LAContext()
        if let cancel = prompt["cancel_label"] as? String { context.localizedCancelTitle = cancel }
        let reason = (prompt["subtitle"] as? String) ?? (prompt["title"] as? String) ?? ""
        return (context, reason)
    }

    private func setProtected(_ call: NilkCall) {
        if showing != nil { return call.error("busy", "a prompt is already showing") }
        guard let name: String = call.arg("key"), let value: Data = call.arg("value"),
              let prompt: [String: Any?] = call.arg("prompt")
        else { return call.error("invalid", "set_protected needs a key, a value and a prompt") }
        let passcode = prompt["allow_device_credential"] as? Bool ?? false
        let (context, reason) = promptContext(prompt)
        if !passcode { context.localizedFallbackTitle = "" }
        var error: NSError?
        // Needs an enrolled biometric, as on Android.
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {
            let (code, message) = Self.code(error)
            return call.error(code, message)
        }
        let domain = context.evaluatedPolicyDomainState ?? Data()
        var flags: SecAccessControlCreateFlags = .biometryCurrentSet
        if passcode { flags = [.biometryCurrentSet, .or, .devicePasscode] }
        guard let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, flags, nil)
        else { return call.error("keychain", "couldn't create the access control") }
        let policy: LAPolicy = passcode
            ? .deviceOwnerAuthentication : .deviceOwnerAuthenticationWithBiometrics
        showing = context
        // The user confirms first, as reading will need them to.
        context.evaluatePolicy(policy, localizedReason: reason) { ok, error in
            DispatchQueue.main.async {
                self.showing = nil
                guard ok else {
                    let (code, message) = Self.code(error)
                    return call.error(code, message)
                }
                // Only now does the old value go: a cancelled prompt keeps it.
                // (Deleting and adding need no authentication; reading does.)
                SecItemDelete(self.item(name) as CFDictionary)
                var add = self.item(name)
                add[kSecValueData as String] = value
                add[kSecAttrAccessControl as String] = access
                add[kSecAttrGeneric as String] = domain
                add[kSecUseAuthenticationContext as String] = context
                let status = SecItemAdd(add as CFDictionary, nil)
                status == errSecSuccess ? call.success() : call.error("keychain", Self.message(status))
            }
        }
    }

    private func getProtected(_ call: NilkCall) {
        if showing != nil { return call.error("busy", "a prompt is already showing") }
        guard let name: String = call.arg("key"), let prompt: [String: Any?] = call.arg("prompt")
        else { return call.error("invalid", "get_protected needs a key and a prompt") }
        // The attributes read without a prompt: is there a value, and for which biometrics?
        var query = item(name)
        query[kSecReturnAttributes as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        let quiet = LAContext()
        quiet.interactionNotAllowed = true
        query[kSecUseAuthenticationContext as String] = quiet
        var out: AnyObject?
        let status = SecItemCopyMatching(query as CFDictionary, &out)
        if status == errSecItemNotFound { return call.success(nil) }
        guard status == errSecSuccess || status == errSecInteractionNotAllowed else {
            return call.error("keychain", Self.message(status))
        }
        let (context, reason) = promptContext(prompt)
        var error: NSError?
        if context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error),
           let stored = (out as? [String: Any])?[kSecAttrGeneric as String] as? Data,
           !stored.isEmpty, stored != context.evaluatedPolicyDomainState {
            SecItemDelete(item(name) as CFDictionary)
            return call.error("invalidated", "biometrics changed since the value was stored")
        }
        context.localizedReason = reason
        showing = context
        queue.async {
            var read = self.item(name)
            read[kSecReturnData as String] = true
            read[kSecMatchLimit as String] = kSecMatchLimitOne
            read[kSecUseAuthenticationContext as String] = context
            var data: AnyObject?
            let readStatus = SecItemCopyMatching(read as CFDictionary, &data)
            let value = data as? Data
            DispatchQueue.main.async {
                self.showing = nil
                let status = readStatus
                switch status {
                case errSecSuccess: call.success(value)
                case errSecItemNotFound: call.success(nil)
                case errSecUserCanceled: call.error("cancelled", Self.message(status))
                case errSecAuthFailed: call.error("failed", Self.message(status))
                default: call.error("keychain", Self.message(status))
                }
            }
        }
    }

    private static func message(_ status: OSStatus) -> String {
        SecCopyErrorMessageString(status, nil) as String? ?? "OSStatus \(status)"
    }

    private static func code(_ error: Error?) -> (String, String) {
        guard let error = error as? LAError else {
            return ("failed", error?.localizedDescription ?? "authentication failed")
        }
        let message = error.localizedDescription
        switch error.code {
        case .userCancel, .appCancel, .systemCancel, .userFallback:
            return ("cancelled", message)
        case .biometryLockout:
            return ("lockout", message)
        case .biometryNotEnrolled, .passcodeNotSet:
            return ("not_enrolled", message)
        case .biometryNotAvailable, .notInteractive:
            return ("unavailable", message)
        default:
            return ("failed", message) // authenticationFailed, invalidContext, ..
        }
    }
}
