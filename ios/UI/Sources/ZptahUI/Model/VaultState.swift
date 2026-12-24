import Foundation
import Observation

/// What the vault pages hold. The only places a value can be are `revealed` and `draft.value`, and the rules for
/// clearing them are all here:
///
/// - a revealed value goes when its page goes, when the app stops being in front, and with everything else;
/// - a typed value goes after saving, when the form is left or covered by another page, when the app goes to the
///   background (which is what locking the phone does), and when the computer is switched or the account signed out
///   (`wipe`);
/// - when the link or Control is lost, the list, a shown value and a typed value go (`lost`).
@MainActor @Observable
public final class VaultState {
    public enum List: Equatable, Sendable {
        case loading
        case loaded([VaultEntry])
        case failed(VaultFailure)
    }

    public var list: List = .loading
    public var query = ""
    /// The value being shown, and whose it is.
    public private(set) var revealed: (id: String, value: VaultSecret)?
    /// The form that is open.
    public var draft = VaultDraft()
    /// The entry the form edits, as it was: the form stays readable while the list is gone.
    public private(set) var editing: VaultEntry?
    /// The app took the typed value away, so it has to be typed again before anything is saved.
    public private(set) var valueCleared = false
    public var errors = VaultFieldErrors()
    public var saving = false
    /// What went wrong with the last thing done, shown where it was done.
    public var problem: VaultFailure?
    public var sheet: VaultSheet?
    /// Where a page scrolls to when it opens; only the samples set it.
    public var scrollTo: String?
    /// Grows whenever what was asked for before may no longer be shown: a slow reply is then dropped.
    public private(set) var generation = 0
    /// Grows when the list was thrown away: a list asked for before is dropped.
    public private(set) var listGeneration = 0

    public init() {}

    public var entries: [VaultEntry] { if case .loaded(let entries) = list { entries } else { [] } }
    public func entry(_ id: String) -> VaultEntry? { entries.first { $0.id == id } }

    public func show(_ value: VaultSecret, of id: String) { revealed = (id, value) }
    public func hide() { revealed = nil }

    public func begin(_ entry: VaultEntry?) {
        draft = entry.map { VaultDraft($0) } ?? VaultDraft()
        editing = entry
        valueCleared = false
        errors = VaultFieldErrors()
        saving = false
        problem = nil
    }

    public func endForm() { begin(nil) }

    /// The page that asked for a value is gone.
    public func leftEntry() {
        generation += 1
        hide()
        problem = nil
    }

    /// The app is no longer in front: the switcher, a call, the lock button.
    public func resignedActive() { hide() }

    /// The app is out of sight, which includes a locked phone: nothing secret stays.
    public func enteredBackground() {
        generation += 1
        hide()
        coverForm()
    }

    /// Another page is on top of the form, or the app is out of sight.
    public func coverForm() {
        if !draft.value.isEmpty { valueCleared = true }
        draft.value = VaultSecret("")
    }

    /// The link went, or with `control` the computer took Control away: what came from the computer is not kept. The
    /// words typed in a form stay through a lost link, never the value.
    public func lost(control: Bool) {
        generation += 1
        listGeneration += 1
        list = .loading
        query = ""
        sheet = nil
        problem = nil
        hide()
        if control { endForm() } else { coverForm() }
    }

    /// Another computer, a sign-out: nothing of this vault stays at all.
    public func wipe() {
        generation += 1
        listGeneration += 1
        sheet = nil
        scrollTo = nil
        hide()
        endForm()
        list = .loading
        query = ""
    }
}

/// The sheets of the vault pages: the passkey before a value (S101), delete (S108, S296), a changed value or site
/// (S290), leaving an unsaved form (S295) and how to get Control.
public enum VaultSheet: Hashable, Identifiable, Sendable {
    public enum Use: Hashable, Sendable { case show, copy }

    case passkey(id: String, use: Use)
    case delete(id: String)
    case confirmChange(id: String)
    case leave
    case control

    public var id: Self { self }
}
