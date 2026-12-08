import UIKit

/// nilk-device-info on iOS.
final class NilkDeviceInfoPlugin: NilkPlugin {
    let channel = "nilk.device_info"

    func onCall(_ call: NilkCall) {
        guard call.method == "get" else {
            return call.error("unimplemented", "nilk.device_info has no \(call.method)")
        }
        var system = utsname()
        uname(&system)
        let machine = withUnsafeBytes(of: &system.machine) { buf in
            String(decoding: buf.prefix(while: { $0 != 0 }), as: UTF8.self)
        }
        #if targetEnvironment(simulator)
        let physical = false
        let model = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] ?? machine
        #else
        let physical = true
        let model = machine
        #endif
        call.success([
            "os": "ios",
            "os_version": UIDevice.current.systemVersion,
            "sdk_int": nil,
            "model": model,
            "manufacturer": "Apple",
            "is_physical_device": physical,
        ] as [String: Any?])
    }
}
