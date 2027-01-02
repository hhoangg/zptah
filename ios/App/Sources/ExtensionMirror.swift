import Foundation
import WidgetKit
import ZptahShared

/// What the app hands its extensions, and takes back. `AppModel.clearAccount()` reaches `wipe()` through `accountData`;
/// there is no second way the ticket or the folder of the app group stays behind.
@MainActor
final class ExtensionMirror {
    let tickets: any TicketStore
    let folder: SharedFolder?
    private var written: ShareTicket?
    private static let removalFailed = "ticketRemovalFailed"
    /// Asks WidgetKit to draw the widgets again.
    var redraw: () -> Void = { WidgetCenter.shared.reloadAllTimelines() }

    init(tickets: any TicketStore = KeychainTicketStore(), folder: SharedFolder? = .app) {
        self.tickets = tickets
        self.folder = folder
    }

    /// A locked phone refuses the write; the next call tries again.
    func write(_ ticket: ShareTicket) {
        guard ticket != written else { return }
        do {
            try tickets.write(ticket)
            written = ticket
            UserDefaults.standard.removeObject(forKey: Self.removalFailed)
        } catch {
            written = nil
        }
    }

    /// The sign-in the share sheet uses, without the rest: the phone is getting another key.
    func dropTicket() {
        written = nil
        do {
            try tickets.remove()
            UserDefaults.standard.removeObject(forKey: Self.removalFailed)
        } catch {
            // It holds the key and the session, so it is tried again until it is gone.
            UserDefaults.standard.set(true, forKey: Self.removalFailed)
        }
    }

    func retryRemoval() {
        if UserDefaults.standard.bool(forKey: Self.removalFailed) { dropTicket() }
    }

    func wipe() {
        dropTicket()
        folder?.wipe()
        redraw()
    }
}
