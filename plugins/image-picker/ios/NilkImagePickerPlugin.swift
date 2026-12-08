import PhotosUI
import UIKit

/// nilk-image-picker on iOS: PHPickerViewController for the library (no
/// permission needed), UIImagePickerController for the camera. The camera
/// code builds only with NSCameraUsageDescription in Info.plist.
final class NilkImagePickerPlugin: NSObject, NilkPlugin {
    let channel = "nilk.image_picker"
    private var host: NilkPluginHost?
    /// The call waiting for the picker or the camera.
    private var waiting: (call: NilkCall, method: String, options: Options)?
    private let worker = DispatchQueue(label: "nilk.image_picker", qos: .userInitiated)

    struct Options {
        var maxWidth: Double?
        var maxHeight: Double?
        var quality: Double
        var limit: Int
    }

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        let method = call.method
        guard ["pick_image", "pick_images", "take_photo"].contains(method) else {
            return call.error("unimplemented", "nilk.image_picker has no \(method)")
        }
        guard waiting == nil else { return call.error("busy", "a picker is already showing") }
        guard let presenter = host?.viewController else {
            return call.error("no_activity", "no view controller to show it from")
        }
        let int: (String) -> Int64? = { call.arg($0) }
        let options = Options(
            maxWidth: int("max_width").map(Double.init),
            maxHeight: int("max_height").map(Double.init),
            quality: Double(int("quality") ?? 90) / 100,
            limit: Int(int("limit") ?? 1)
        )
        if method == "take_photo" {
            #if NILK_INFO_NSCameraUsageDescription
            guard UIImagePickerController.isSourceTypeAvailable(.camera) else {
                return call.error("no_camera", "this device has no camera")
            }
            waiting = (call, method, options)
            let camera = UIImagePickerController()
            camera.sourceType = .camera
            camera.delegate = self
            presenter.present(camera, animated: true)
            #else
            call.error("no_camera", "add NSCameraUsageDescription to info under [ios] in Nilk.toml")
            #endif
            return
        }
        var config = PHPickerConfiguration()
        config.filter = .images
        config.selection = .ordered
        config.selectionLimit = method == "pick_images" ? max(0, options.limit) : 1
        let picker = PHPickerViewController(configuration: config)
        picker.delegate = self
        waiting = (call, method, options)
        presenter.present(picker, animated: true)
    }

    /// `image` drawn upright at the options' size, as JPEG.
    fileprivate static func encode(_ image: UIImage, _ options: Options) -> [String: Any]? {
        let size = CGSize(
            width: image.size.width * image.scale, height: image.size.height * image.scale)
        guard size.width > 0, size.height > 0 else { return nil }
        let scale = min(
            1,
            options.maxWidth.map { $0 / size.width } ?? 1,
            options.maxHeight.map { $0 / size.height } ?? 1)
        let target = CGSize(
            width: max(1, (size.width * scale).rounded()),
            height: max(1, (size.height * scale).rounded()))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let drawn = UIGraphicsImageRenderer(size: target, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: target))
        }
        guard let data = drawn.jpegData(compressionQuality: options.quality) else { return nil }
        return [
            "bytes": data, "mime": "image/jpeg",
            "width": Int(target.width), "height": Int(target.height),
        ]
    }

    private func finish(_ images: [[String: Any]]) {
        guard let w = waiting else { return }
        waiting = nil
        if w.method == "pick_images" {
            w.call.success(images)
        } else {
            w.call.success(images.first)
        }
    }
}

extension NilkImagePickerPlugin: PHPickerViewControllerDelegate {
    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: true)
        guard let options = waiting?.options else { return }
        var images = [[String: Any]?](repeating: nil, count: results.count)
        let group = DispatchGroup()
        for (i, result) in results.enumerated() {
            let provider = result.itemProvider
            guard provider.canLoadObject(ofClass: UIImage.self) else { continue }
            group.enter()
            provider.loadObject(ofClass: UIImage.self) { object, _ in
                self.worker.async {
                    if let image = object as? UIImage {
                        let encoded = Self.encode(image, options)
                        DispatchQueue.main.async { images[i] = encoded; group.leave() }
                    } else {
                        DispatchQueue.main.async { group.leave() }
                    }
                }
            }
        }
        group.notify(queue: .main) { self.finish(images.compactMap { $0 }) }
    }
}

#if NILK_INFO_NSCameraUsageDescription
extension NilkImagePickerPlugin: UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    func imagePickerController(
        _ picker: UIImagePickerController,
        didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]
    ) {
        picker.dismiss(animated: true)
        guard let options = waiting?.options, let image = info[.originalImage] as? UIImage else {
            return finish([])
        }
        worker.async {
            let encoded = Self.encode(image, options)
            DispatchQueue.main.async { self.finish(encoded.map { [$0] } ?? []) }
        }
    }

    func imagePickerControllerDidCancel(_ picker: UIImagePickerController) {
        picker.dismiss(animated: true)
        finish([])
    }
}
#endif
