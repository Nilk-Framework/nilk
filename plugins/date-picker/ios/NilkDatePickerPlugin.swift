import UIKit

/// nilk-date-picker on iOS: a UIDatePicker in a half-height sheet with
/// Cancel and Done, as a calendar for dates and wheels for times.
///
/// Dates cross as `{year, month, day}` (month from 1) and times as
/// `{hour, minute}`, in the device's calendar and time zone. A cancelled
/// picker, or one swiped away, answers nothing.
final class NilkDatePickerPlugin: NSObject, NilkPlugin {
    let channel = "nilk.date_picker"
    private var host: NilkPluginHost?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    // Calls arrive on the main thread, where pickers are presented.
    func onCall(_ call: NilkCall) {
        let calendar = Calendar.current
        switch call.method {
        case "today":
            let c = calendar.dateComponents([.year, .month, .day], from: Date())
            call.success(["year": c.year ?? 1970, "month": c.month ?? 1, "day": c.day ?? 1])
        case "now":
            let c = calendar.dateComponents([.hour, .minute], from: Date())
            call.success(["hour": c.hour ?? 0, "minute": c.minute ?? 0])
        case "pick_date", "pick_time":
            guard let presenter = host?.viewController else {
                call.success(nil)
                return
            }
            let args = call.args as? [String: Any?] ?? [:]
            let sheet = PickerController(call: call, time: call.method == "pick_time", args: args)
            let nav = UINavigationController(rootViewController: sheet)
            if let detents = nav.sheetPresentationController {
                detents.detents = [.medium(), .large()]
                detents.prefersGrabberVisible = true
            }
            nav.presentationController?.delegate = sheet
            presenter.present(nav, animated: true)
        default:
            call.error("unimplemented", "nilk.date_picker has no method \(call.method)")
        }
    }
}

/// The sheet: the picker, with Cancel and Done in its navigation bar.
private final class PickerController: UIViewController, UIAdaptivePresentationControllerDelegate {
    private let call: NilkCall
    private let time: Bool
    private let picker = UIDatePicker()
    private var answered = false

    init(call: NilkCall, time: Bool, args: [String: Any?]) {
        self.call = call
        self.time = time
        super.init(nibName: nil, bundle: nil)
        let calendar = Calendar.current
        if time {
            picker.datePickerMode = .time
            picker.preferredDatePickerStyle = .wheels
            if let step = args["minute_interval"] as? Int64, step > 0, 60 % step == 0 {
                picker.minuteInterval = Int(step)
            }
            // A picker's clock follows its locale.
            if let hour24 = args["hour24"] as? Bool {
                picker.locale = Locale(identifier: hour24 ? "en_GB" : "en_US")
            }
            if let t = args["initial"] as? [String: Any?],
               let hour = t["hour"] as? Int64, let minute = t["minute"] as? Int64 {
                var c = calendar.dateComponents([.year, .month, .day], from: Date())
                c.hour = Int(hour)
                c.minute = Int(minute)
                if let date = calendar.date(from: c) { picker.date = date }
            }
        } else {
            picker.datePickerMode = .date
            picker.preferredDatePickerStyle = .inline
            picker.minimumDate = Self.day(args["min"] ?? nil, calendar)
            picker.maximumDate = Self.day(args["max"] ?? nil, calendar)
            if let initial = Self.day(args["initial"] ?? nil, calendar) { picker.date = initial }
        }
    }

    required init?(coder: NSCoder) { fatalError("not from a storyboard") }

    /// A `{year, month, day}` map as noon of that day, clear of daylight
    /// saving changes at midnight.
    private static func day(_ value: Any?, _ calendar: Calendar) -> Date? {
        guard let map = value as? [String: Any?],
              let year = map["year"] as? Int64,
              let month = map["month"] as? Int64,
              let day = map["day"] as? Int64 else { return nil }
        return calendar.date(from: DateComponents(
            year: Int(year), month: Int(month), day: Int(day), hour: 12))
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        navigationItem.leftBarButtonItem = UIBarButtonItem(
            systemItem: .cancel, primaryAction: UIAction { [weak self] _ in self?.close(nil) })
        navigationItem.rightBarButtonItem = UIBarButtonItem(
            systemItem: .done, primaryAction: UIAction { [weak self] _ in self?.done() })
        picker.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(picker)
        let guide = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            picker.topAnchor.constraint(equalTo: guide.topAnchor, constant: 8),
            picker.leadingAnchor.constraint(equalTo: guide.leadingAnchor, constant: 16),
            picker.trailingAnchor.constraint(equalTo: guide.trailingAnchor, constant: -16),
        ])
    }

    private func done() {
        let calendar = Calendar.current
        if time {
            let c = calendar.dateComponents([.hour, .minute], from: picker.date)
            close(["hour": c.hour ?? 0, "minute": c.minute ?? 0])
        } else {
            let c = calendar.dateComponents([.year, .month, .day], from: picker.date)
            close(["year": c.year ?? 1970, "month": c.month ?? 1, "day": c.day ?? 1])
        }
    }

    /// Answers once and closes the sheet.
    private func close(_ value: [String: Int]?) {
        answer(value)
        dismiss(animated: true)
    }

    private func answer(_ value: [String: Int]?) {
        guard !answered else { return }
        answered = true
        call.success(value)
    }

    // Swiped away.
    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        answer(nil)
    }
}
