import EventKit
import EventKitUI
import UIKit

/// nilk-calendar on iOS: an EKEventEditViewController. It runs outside the
/// app from iOS 17, and needs calendar access before.
final class NilkCalendarPlugin: NSObject, NilkPlugin, EKEventEditViewDelegate {
    let channel = "nilk.calendar"
    private var host: NilkPluginHost?
    private let store = EKEventStore()

    /// The call waiting for the editor to close.
    private var waiting: NilkCall?

    func attach(_ host: NilkPluginHost) {
        self.host = host
    }

    func onCall(_ call: NilkCall) {
        guard call.method == "open_editor" else {
            return call.error("unimplemented", "nilk.calendar has no \(call.method)")
        }
        guard waiting == nil else { return call.error("busy", "an event editor is already showing") }
        let allDay = call.arg("all_day") as Bool? ?? false
        var zone = TimeZone.current
        if !allDay, let name: String = call.arg("time_zone") {
            guard let named = TimeZone(identifier: name) else {
                return call.error("unknown_time_zone", "no time zone named \(name)")
            }
            zone = named
        }

        let event = EKEvent(eventStore: store)
        event.title = call.arg("title")
        event.location = call.arg("location")
        event.notes = call.arg("notes")
        event.isAllDay = allDay
        if !allDay { event.timeZone = zone }
        event.startDate = Self.date(call.arg("start"), zone)
        event.endDate = Self.date(call.arg("end"), zone)

        waiting = call
        if #available(iOS 17, *) {
            show(event)
        } else {
            store.requestAccess(to: .event) { granted, _ in
                DispatchQueue.main.async {
                    if granted {
                        self.show(event)
                    } else {
                        self.waiting = nil
                        call.error("permission_denied", "the app may not use the calendar")
                    }
                }
            }
        }
    }

    private func show(_ event: EKEvent) {
        guard let presenter = host?.viewController else {
            waiting?.error("no_view_controller", "nothing to present the event editor from")
            waiting = nil
            return
        }
        let editor = EKEventEditViewController()
        editor.eventStore = store
        editor.event = event
        editor.editViewDelegate = self
        presenter.present(editor, animated: true)
    }

    func eventEditViewController(
        _ controller: EKEventEditViewController, didCompleteWith action: EKEventEditViewAction
    ) {
        controller.dismiss(animated: true)
        waiting?.success(action == .saved ? "saved" : "cancelled")
        waiting = nil
    }

    /// A `{date, time}` map as that moment in `zone`.
    private static func date(_ moment: [String: Any?]?, _ zone: TimeZone) -> Date? {
        guard let date = moment?["date"] as? [String: Any?],
              let time = moment?["time"] as? [String: Any?],
              let year = date["year"] as? Int64,
              let month = date["month"] as? Int64,
              let day = date["day"] as? Int64,
              let hour = time["hour"] as? Int64,
              let minute = time["minute"] as? Int64 else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        return calendar.date(from: DateComponents(
            year: Int(year), month: Int(month), day: Int(day), hour: Int(hour), minute: Int(minute)))
    }
}
