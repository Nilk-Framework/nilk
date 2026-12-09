import Foundation
import NilkFFI
import UIKit

/// The native half of a Nilk plugin. `cargo nilk` creates one instance of
/// the class named in the plugin crate's
/// `[package.metadata.nilk.plugin.ios]`, and calls it on the main thread.
protocol NilkPlugin: AnyObject {
    /// The channel name the plugin's Rust code calls, like "nilk.storage".
    var channel: String { get }
    /// Called once, before any call.
    func attach(_ host: NilkPluginHost)
    /// Answers a call from Rust: exactly once, with `success` or `error`.
    func onCall(_ call: NilkCall)
    /// Rust started listening to `event`.
    func onListen(_ event: String)
    /// Rust stopped listening to `event`.
    func onCancel(_ event: String)
    /// A URL that opened the app (at start or while it runs), before the
    /// app's own deep links see it. Return true to take it: the app then
    /// doesn't get it (a wallet's answer, say). The same as `onNewIntent`
    /// on Android.
    func onOpenURL(_ url: URL) -> Bool
}

extension NilkPlugin {
    func attach(_ host: NilkPluginHost) {}
    func onListen(_ event: String) {}
    func onCancel(_ event: String) {}
    func onOpenURL(_ url: URL) -> Bool { false }
}

/// What plugins get from Nilk.
final class NilkPluginHost {
    /// The view controller to present from (pickers, share sheets).
    var viewController: UIViewController? {
        let scene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first
        var top = scene?.windows.first(where: { $0.isKeyWindow })?.rootViewController
            ?? scene?.windows.first?.rootViewController
        while let presented = top?.presentedViewController { top = presented }
        return top
    }

    /// Sends event `event` of `channel` with `value` to Rust. Any thread.
    func emit(_ channel: String, _ event: String, _ value: Any?) {
        guard let data = try? NilkCbor.encode(value) else {
            NSLog("nilk: event %@.%@ has a value NilkCbor can't encode", channel, event)
            return
        }
        data.withUnsafeBytes { buf in
            nilk_plugin_emit(channel, event, buf.bindMemory(to: UInt8.self).baseAddress, buf.count)
        }
    }
}

/// One call from Rust. Answer it once, from any thread.
final class NilkCall {
    let method: String
    /// The arguments, decoded: a dictionary for a Rust struct, an array for
    /// a tuple, ..
    let args: Any?
    private let id: UInt64
    private var answered = false
    private let lock = NSLock()

    init(method: String, args: Any?, id: UInt64) {
        self.method = method
        self.args = args
        self.id = id
    }

    /// The argument `key` of a struct (dictionary) argument.
    func arg<T>(_ key: String) -> T? {
        guard let map = args as? [String: Any?], let value = map[key] else { return nil }
        return value as? T
    }

    func success(_ value: Any? = nil) { answer(true, value) }

    /// Fails the call: Rust gets a `PluginError` with `code` and `message`.
    func error(_ code: String, _ message: String) { answer(false, [code, message]) }

    private func answer(_ ok: Bool, _ value: Any?) {
        lock.lock()
        let first = !answered
        answered = true
        lock.unlock()
        guard first, id != 0 else { return }
        do {
            NilkPlugins.reply(id, ok, try NilkCbor.encode(value))
        } catch {
            NilkPlugins.reply(id, false, (try? NilkCbor.encode(["encode", "\(error)"])) ?? Data())
        }
    }
}

/// Routes calls between Rust and the plugins.
enum NilkPlugins {
    private static var plugins: [String: NilkPlugin] = [:]
    static let host = NilkPluginHost()

    /// Creates the plugins, once. Called by the app delegate as launch
    /// finishes.
    static func load() {
        guard plugins.isEmpty else { return }
        for plugin in NilkGeneratedPlugins.create() {
            plugins[plugin.channel] = plugin
            plugin.attach(host)
        }
    }

    /// Offers `url` to each plugin; true if one took it.
    static func openURL(_ url: URL) -> Bool {
        plugins.values.contains { $0.onOpenURL(url) }
    }

    /// Called by the scene delegate before Rust starts.
    static func install() {
        load()
        nilk_plugins_init(invokeFromRust)
    }

    static func reply(_ id: UInt64, _ ok: Bool, _ data: Data) {
        data.withUnsafeBytes { buf in
            nilk_plugin_reply(id, ok, buf.bindMemory(to: UInt8.self).baseAddress, buf.count)
        }
    }

    /// Runs on the main thread.
    fileprivate static func dispatch(_ channel: String, _ method: String, _ id: UInt64, _ args: Data) {
        let plugin = plugins[channel]
        do {
            let decoded = try NilkCbor.decode(args)
            switch method {
            case "_listen": plugin?.onListen(decoded as? String ?? "")
            case "_cancel": plugin?.onCancel(decoded as? String ?? "")
            default:
                let call = NilkCall(method: method, args: decoded, id: id)
                if let plugin = plugin {
                    plugin.onCall(call)
                } else {
                    call.error("unimplemented", "no plugin answers channel \(channel) on iOS")
                }
            }
        } catch {
            NilkCall(method: method, args: nil, id: id).error("decode", "\(error)")
        }
    }
}

/// Called by Rust on any thread: copies the call and runs it on the main
/// thread.
private let invokeFromRust: @convention(c) (
    UnsafePointer<CChar>?, UnsafePointer<CChar>?, UInt64, UnsafePointer<UInt8>?, Int
) -> Void = { channel, method, id, args, len in
    let channel = channel.map { String(cString: $0) } ?? ""
    let method = method.map { String(cString: $0) } ?? ""
    let data = args.map { Data(bytes: $0, count: len) } ?? Data()
    DispatchQueue.main.async { NilkPlugins.dispatch(channel, method, id, data) }
}
