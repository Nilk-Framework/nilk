import Foundation
import LocalAuthentication
import Security
import UIKit

/// nilk-embedded-wallet on iOS: a P-256 key in the Secure Enclave wraps the
/// wallet's data key with ECIES (cofactor, variable IV, X9.63 SHA-256,
/// AES-GCM). Wrapping uses only the public key; unwrapping uses the private
/// key, which the Secure Enclave releases to no one and only uses after
/// Face ID / Touch ID (`.biometryCurrentSet`) or, on a device without
/// biometrics, the passcode (`.devicePasscode`).
///
/// The key is `WhenPasscodeSetThisDeviceOnly`: it never leaves the device,
/// and is deleted if the passcode is turned off. With `.biometryCurrentSet`
/// it stops working when biometrics change. Rust decrypts the seed; this
/// side only sees the 32-byte data key. Nothing secret is logged.
final class NilkEmbeddedWalletPlugin: NilkPlugin {
    let channel = "nilk.embedded_wallet"
    /// Keychain calls and prompts block: off the main thread, in order.
    private let queue = DispatchQueue(label: "nilk.embedded_wallet")
    private static let algorithm = SecKeyAlgorithm.eciesEncryptionCofactorVariableIVX963SHA256AESGCM

    // Main thread only.
    private var secure = false
    private var cover: UIView?
    private var observers: [NSObjectProtocol] = []

    func onCall(_ call: NilkCall) {
        if call.method == "secure_screen" {
            let on = call.args as? Bool ?? false
            DispatchQueue.main.async {
                self.setSecure(on)
                call.success()
            }
            return
        }
        queue.async { self.answer(call) }
    }

    private func answer(_ call: NilkCall) {
        guard let alias: String = call.arg("alias") else {
            return call.error("invalid", "\(call.method) needs an alias")
        }
        switch call.method {
        case "status":
            let context = LAContext()
            call.success([
                "supported": Self.hasSecureEnclave,
                "secure_element": Self.hasSecureEnclave,
                "biometrics": context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil),
                "device_secure": context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil),
                "has_key": keyExists(alias),
            ] as [String: Any])
        case "create_key":
            createKey(alias, call)
        case "wrap":
            guard var data: Data = call.arg("data") else { return call.error("invalid", "wrap needs data") }
            defer { data.resetBytes(in: 0..<data.count) }
            guard let key = privateKey(alias, context: nil),
                  let publicKey = SecKeyCopyPublicKey(key) else {
                return call.error("key_missing", "no wallet key on this device")
            }
            var error: Unmanaged<CFError>?
            guard let wrapped = SecKeyCreateEncryptedData(
                publicKey, Self.algorithm, data as CFData, &error) as Data? else {
                return fail(call, error)
            }
            call.success(wrapped)
        case "unwrap":
            guard let wrapped: Data = call.arg("data") else { return call.error("invalid", "unwrap needs data") }
            let prompt = (call.args as? [String: Any?])?["prompt"] as? [String: Any?] ?? [:]
            let context = LAContext()
            context.localizedReason = (prompt["subtitle"] as? String) ?? (prompt["title"] as? String)
                ?? "Unlock your wallet"
            context.localizedCancelTitle = prompt["cancel"] as? String
            guard let key = privateKey(alias, context: context) else {
                // With .biometryCurrentSet, a biometric change makes the key
                // unreachable; so does turning the passcode off.
                return call.error(
                    "key_invalidated", "the wallet key is gone: biometrics or the passcode changed")
            }
            var error: Unmanaged<CFError>?
            // Shows Face ID / Touch ID (or the passcode) here.
            guard var plain = SecKeyCreateDecryptedData(
                key, Self.algorithm, wrapped as CFData, &error) as Data? else {
                return fail(call, error)
            }
            call.success(plain)
            plain.resetBytes(in: 0..<plain.count)
        case "delete_key":
            let status = SecItemDelete(keyQuery(alias) as CFDictionary)
            status == errSecSuccess || status == errSecItemNotFound
                ? call.success() : call.error("keychain", "OSStatus \(status)")
        default:
            call.error("unimplemented", "nilk.embedded_wallet has no \(call.method)")
        }
    }

    private static var hasSecureEnclave: Bool {
        #if targetEnvironment(simulator)
        return false
        #else
        return true
        #endif
    }

    private func createKey(_ alias: String, _ call: NilkCall) {
        guard Self.hasSecureEnclave else {
            return call.error("unsupported", "no Secure Enclave here (the simulator has none)")
        }
        let context = LAContext()
        let biometrics = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else {
            return call.error("no_authentication", "set a passcode on this device first")
        }
        SecItemDelete(keyQuery(alias) as CFDictionary)
        let flags: SecAccessControlCreateFlags = biometrics
            ? [.privateKeyUsage, .biometryCurrentSet]
            : [.privateKeyUsage, .devicePasscode]
        var error: Unmanaged<CFError>?
        guard let access = SecAccessControlCreateWithFlags(
            nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, flags, &error) else {
            return fail(call, error)
        }
        let attributes: [String: Any] = [
            kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
            kSecAttrKeySizeInBits as String: 256,
            kSecAttrTokenID as String: kSecAttrTokenIDSecureEnclave,
            kSecPrivateKeyAttrs as String: [
                kSecAttrIsPermanent as String: true,
                kSecAttrApplicationTag as String: tag(alias),
                kSecAttrAccessControl as String: access,
            ] as [String: Any],
        ]
        guard SecKeyCreateRandomKey(attributes as CFDictionary, &error) != nil else {
            return fail(call, error)
        }
        call.success()
    }

    private func tag(_ alias: String) -> Data { Data(alias.utf8) }

    private func keyQuery(_ alias: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassKey,
            kSecAttrApplicationTag as String: tag(alias),
            kSecAttrKeyType as String: kSecAttrKeyTypeECSECPrimeRandom,
        ]
    }

    private func keyExists(_ alias: String) -> Bool {
        var query = keyQuery(alias)
        query[kSecReturnAttributes as String] = true
        return SecItemCopyMatching(query as CFDictionary, nil) == errSecSuccess
    }

    /// A reference to the private key; using it may prompt, with `context`.
    private func privateKey(_ alias: String, context: LAContext?) -> SecKey? {
        var query = keyQuery(alias)
        query[kSecReturnRef as String] = true
        if let context = context {
            query[kSecUseAuthenticationContext as String] = context
        }
        var out: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess, let out = out else {
            return nil
        }
        return (out as! SecKey)
    }

    private func fail(_ call: NilkCall, _ error: Unmanaged<CFError>?) {
        guard let error = error?.takeRetainedValue() else {
            return call.error("keychain", "unknown error")
        }
        let code = CFErrorGetCode(error)
        switch Int32(code) {
        case errSecUserCanceled, Int32(LAError.userCancel.rawValue), Int32(LAError.appCancel.rawValue),
             Int32(LAError.systemCancel.rawValue):
            call.error("user_rejected", "the user cancelled")
        case Int32(LAError.biometryLockout.rawValue):
            call.error("locked_out", "too many failed attempts")
        case Int32(LAError.passcodeNotSet.rawValue), Int32(LAError.biometryNotEnrolled.rawValue):
            call.error("no_authentication", "no passcode or biometrics")
        case errSecAuthFailed:
            call.error("biometric", "authentication failed")
        default:
            // The code only: descriptions can name keys and items.
            call.error("keychain", "error \(code)")
        }
    }

    // MARK: Secure screen

    /// Covers the app in the app switcher's snapshot and while the screen
    /// is recorded or mirrored. iOS can't block screenshots.
    private func setSecure(_ on: Bool) {
        guard on != secure else { return }
        secure = on
        let center = NotificationCenter.default
        if on {
            observers = [
                center.addObserver(forName: UIApplication.willResignActiveNotification, object: nil, queue: .main) { [weak self] _ in self?.showCover() },
                center.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in self?.updateCover() },
                center.addObserver(forName: UIScreen.capturedDidChangeNotification, object: nil, queue: .main) { [weak self] _ in self?.updateCover() },
            ]
            updateCover()
        } else {
            observers.forEach(center.removeObserver)
            observers = []
            hideCover()
        }
    }

    private func updateCover() {
        if UIScreen.main.isCaptured { showCover() } else { hideCover() }
    }

    private func showCover() {
        guard cover == nil, let window = keyWindow() else { return }
        let view = UIVisualEffectView(effect: UIBlurEffect(style: .systemThickMaterial))
        view.frame = window.bounds
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        window.addSubview(view)
        cover = view
    }

    private func hideCover() {
        cover?.removeFromSuperview()
        cover = nil
    }

    private func keyWindow() -> UIWindow? {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        return scene?.windows.first(where: { $0.isKeyWindow }) ?? scene?.windows.first
    }
}
