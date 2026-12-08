import UIKit
import UserNotifications
#if NILK_INFO_NSCameraUsageDescription || NILK_INFO_NSMicrophoneUsageDescription
import AVFoundation
#endif
#if NILK_INFO_NSPhotoLibraryUsageDescription
import Photos
#endif
#if NILK_INFO_NSLocationWhenInUseUsageDescription
import CoreLocation
#endif

/// nilk-permissions on iOS. The code for each permission builds only when
/// the app's Info.plist has its purpose string (cargo-nilk defines
/// NILK_INFO_<key> for each entry): App Store review rejects apps that
/// reference these APIs without one.
final class NilkPermissionsPlugin: NilkPlugin {
    let channel = "nilk.permissions"

    #if NILK_INFO_NSLocationWhenInUseUsageDescription
    private lazy var location = LocationAsker()
    #endif

    func onCall(_ call: NilkCall) {
        switch call.method {
        case "check", "request":
            let ask = call.method == "request"
            let name = call.args as? String ?? ""
            switch name {
            case "camera":
                #if NILK_INFO_NSCameraUsageDescription
                capture(.video, ask: ask, call)
                #else
                notDeclared(call, "NSCameraUsageDescription")
                #endif
            case "microphone":
                #if NILK_INFO_NSMicrophoneUsageDescription
                capture(.audio, ask: ask, call)
                #else
                notDeclared(call, "NSMicrophoneUsageDescription")
                #endif
            case "photos":
                #if NILK_INFO_NSPhotoLibraryUsageDescription
                photos(ask: ask, call)
                #else
                notDeclared(call, "NSPhotoLibraryUsageDescription")
                #endif
            case "location":
                #if NILK_INFO_NSLocationWhenInUseUsageDescription
                location.status(ask: ask) { call.success($0) }
                #else
                notDeclared(call, "NSLocationWhenInUseUsageDescription")
                #endif
            case "notifications":
                notifications(ask: ask, call)
            default:
                call.error("unimplemented", "unknown permission \(name)")
            }
        case "open_settings":
            guard let url = URL(string: UIApplication.openSettingsURLString) else {
                return call.success(false)
            }
            UIApplication.shared.open(url, options: [:]) { call.success($0) }
        default:
            call.error("unimplemented", "nilk.permissions has no \(call.method)")
        }
    }

    private func notDeclared(_ call: NilkCall, _ key: String) {
        call.error("not_declared", "add \(key) to info under [ios] in Nilk.toml")
    }

    private func notifications(ask: Bool, _ call: NilkCall) {
        let center = UNUserNotificationCenter.current()
        center.getNotificationSettings { settings in
            switch settings.authorizationStatus {
            case .notDetermined:
                guard ask else { return call.success("undetermined") }
                center.requestAuthorization(options: [.alert, .badge, .sound]) { granted, _ in
                    call.success(granted ? "granted" : "blocked")
                }
            case .denied: call.success("blocked")
            case .provisional, .ephemeral: call.success("limited")
            default: call.success("granted")
            }
        }
    }

    #if NILK_INFO_NSCameraUsageDescription || NILK_INFO_NSMicrophoneUsageDescription
    private func capture(_ media: AVMediaType, ask: Bool, _ call: NilkCall) {
        switch AVCaptureDevice.authorizationStatus(for: media) {
        case .notDetermined:
            guard ask else { return call.success("undetermined") }
            AVCaptureDevice.requestAccess(for: media) { call.success($0 ? "granted" : "blocked") }
        case .restricted: call.success("restricted")
        case .denied: call.success("blocked")
        default: call.success("granted")
        }
    }
    #endif

    #if NILK_INFO_NSPhotoLibraryUsageDescription
    private func photos(ask: Bool, _ call: NilkCall) {
        let status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
        if status == .notDetermined && ask {
            PHPhotoLibrary.requestAuthorization(for: .readWrite) {
                call.success(Self.name(of: $0))
            }
        } else {
            call.success(Self.name(of: status))
        }
    }

    private static func name(of status: PHAuthorizationStatus) -> String {
        switch status {
        case .notDetermined: return "undetermined"
        case .restricted: return "restricted"
        case .denied: return "blocked"
        case .limited: return "limited"
        default: return "granted"
        }
    }
    #endif
}

#if NILK_INFO_NSLocationWhenInUseUsageDescription
/// Location permission comes through a CLLocationManager delegate.
private final class LocationAsker: NSObject, CLLocationManagerDelegate {
    private let manager = CLLocationManager()
    private var waiting: [(String) -> Void] = []

    override init() {
        super.init()
        manager.delegate = self
    }

    func status(ask: Bool, _ done: @escaping (String) -> Void) {
        if manager.authorizationStatus == .notDetermined && ask {
            waiting.append(done)
            if waiting.count == 1 { manager.requestWhenInUseAuthorization() }
        } else {
            done(current())
        }
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        // Also called once when the manager is made, before any answer.
        guard manager.authorizationStatus != .notDetermined else { return }
        let status = current()
        let done = waiting
        waiting = []
        done.forEach { $0(status) }
    }

    private func current() -> String {
        switch manager.authorizationStatus {
        case .notDetermined: return "undetermined"
        case .restricted: return "restricted"
        case .denied: return "blocked"
        default:
            return manager.accuracyAuthorization == .reducedAccuracy ? "limited" : "granted"
        }
    }
}
#endif
