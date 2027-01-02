import Foundation
import SwiftUI

/// A computer of the account, as a row shows it.
public struct ComputerCard: Identifiable, Hashable, Sendable {
    public enum State: Hashable, Sendable { case online, reconnecting, waiting, offline, revoked }
    public enum Form: Hashable, Sendable { case laptop, desktop, server }

    public var id: String
    public var name: String
    public var form: Form
    public var state: State
    /// Under the name in the list: "Online · 3 Monos · 2 working".
    public var note: String
    /// Under the name in the switch sheet: "Online · 1 session working".
    public var brief: String
    /// The one this phone shows now.
    public var shown: Bool

    public init(id: String, name: String, form: Form, state: State, note: String, brief: String? = nil, shown: Bool = false) {
        self.id = id
        self.name = name
        self.form = form
        self.state = state
        self.note = note
        self.brief = brief ?? note
        self.shown = shown
    }

    var icon: IconName {
        switch form {
        case .laptop: .laptop
        case .desktop: .computer
        case .server: .server
        }
    }

    var dot: Color {
        switch state {
        case .online: Tone.success
        case .reconnecting, .waiting: Tone.warning
        case .offline, .revoked: Tone.faint
        }
    }
}

/// Another computer linked to the one shown.
public struct LinkedPeer: Identifiable, Hashable, Sendable {
    public enum State: Hashable, Sendable { case confirmed, pending, revoked }

    public var id: String
    /// The desktop at the other end.
    public var desktopId: String
    public var name: String
    public var state: State
    public var canCommand: Bool
    /// How old what is known about it is: "yesterday 18:20". `nil` when nothing is known.
    public var asOf: String?
    public var monos: [MonoSummary]

    public init(id: String, desktopId: String, name: String, state: State, canCommand: Bool, asOf: String? = nil, monos: [MonoSummary] = []) {
        self.id = id
        self.desktopId = desktopId
        self.name = name
        self.state = state
        self.canCommand = canCommand
        self.asOf = asOf
        self.monos = monos
    }
}

/// How busy the computer is. A figure it does not send is left out.
public struct ComputerHealth: Hashable, Sendable {
    public struct Process: Identifiable, Hashable, Sendable {
        public var id: String
        public var title: String
        public var note: String
        public var bytes: Double

        public init(id: String, title: String, note: String, bytes: Double) {
            self.id = id
            self.title = title
            self.note = note
            self.bytes = bytes
        }
    }

    public var cpuPercent: Double?
    public var cores: Int?
    public var usedBytes: Double?
    public var totalBytes: Double?
    public var load: [Double]
    public var responseMs: Int?
    /// What has stayed high for a while: "cpu", "memory", "stalls".
    public var reasons: [String]
    public var processes: [Process]

    public init(cpuPercent: Double? = nil, cores: Int? = nil, usedBytes: Double? = nil, totalBytes: Double? = nil, load: [Double] = [], responseMs: Int? = nil, reasons: [String] = [], processes: [Process] = []) {
        self.cpuPercent = cpuPercent
        self.cores = cores
        self.usedBytes = usedBytes
        self.totalBytes = totalBytes
        self.load = load
        self.responseMs = responseMs
        self.reasons = reasons
        self.processes = processes
    }

    var memoryPercent: Double? {
        guard let usedBytes, let totalBytes, totalBytes > 0 else { return nil }
        return usedBytes / totalBytes * 100
    }

    public static func gigabytes(_ bytes: Double) -> String {
        let value = bytes / 1_073_741_824
        return value >= 10 && value.rounded() == value ? String(Int(value)) : String(format: "%.1f", value)
    }

    /// The warning above the figures, when the computer says something stayed high.
    func warning(computer: String) -> (title: String, message: String)? {
        guard !reasons.isEmpty else { return nil }
        let title = reasons.contains("memory") ? "Low available memory" : reasons.contains("cpu") ? "The processor is busy" : "The computer is stalling"
        // The sessions that hold 2 GB or more: the ones worth naming.
        let heavy = processes.filter { $0.bytes >= 2 * 1_073_741_824 }
        let used = heavy.reduce(0) { $0 + $1.bytes }
        let message = heavy.isEmpty ? "It has stayed high on \(computer) for a while."
            : "\(heavy.count == 1 ? "1 session uses" : "\(heavy.count) sessions use") \(String(format: "%.0f", used / 1_073_741_824)) GB on \(computer)."
        return (title, message)
    }
}

/// The name, colour and picture of a computer, shown by every device of the account.
public struct ComputerLook: Hashable, Sendable {
    public enum Avatar: Hashable, Sendable {
        case initials
        case emoji(String)
        /// A new picture, as JPEG of at most 20 KiB.
        case image(Data)
        /// The picture it has already, which this phone does not load.
        case keptImage
    }

    public var name: String
    /// `#rrggbb`, or `nil` when none was chosen.
    public var color: String?
    public var avatar: Avatar

    public init(name: String, color: String? = nil, avatar: Avatar = .initials) {
        self.name = name
        self.color = color
        self.avatar = avatar
    }

    /// The colours of a computer, the same list as the web app's.
    public static let colors: [(value: String, name: String)] = [
        ("#459cf7", "Blue"), ("#ea603e", "Red"), ("#f4bf25", "Yellow"), ("#39c363", "Green"), ("#e45a9f", "Pink"),
        ("#b168d4", "Purple"), ("#37beb4", "Teal"), ("#ef8c39", "Orange"), ("#8b63e9", "Violet"),
    ]

    /// The colour to draw: the chosen one, else the one the web app derives from the id.
    static func shownColor(_ chosen: String?, id: String) -> String {
        if let chosen, colors.contains(where: { $0.value == chosen.lowercased() }) { return chosen.lowercased() }
        var hash: UInt32 = 0x811c_9dc5
        for unit in id.utf16 { hash = (hash ^ UInt32(unit)) &* 0x0100_0193 }
        return colors[Int(hash % UInt32(colors.count))].value
    }

    /// Up to two first letters of the name.
    static func initials(_ name: String) -> String {
        let letters = name.split { !$0.isLetter && !$0.isNumber }.prefix(2).compactMap(\.first)
        return letters.isEmpty ? "?" : String(letters).uppercased()
    }
}

/// The computers of the account and what can be done with them.
@MainActor
public protocol ComputersBackend: Backend {
    /// Fills `store.computers` and `store.peers`.
    func loadComputers() async
    /// Shows that computer instead.
    func show(computer id: String)
    func health() async throws -> ComputerHealth
    func look(of id: String) -> ComputerLook
    func save(_ look: ComputerLook, of id: String) async throws
    /// Whether this app can pair a computer, and link computers (both need a passkey check).
    var canPair: Bool { get }
    var canManageLinks: Bool { get }
    /// Only called when `canManageLinks`.
    func revoke(_ peer: LinkedPeer) async throws
    func link(_ desktopId: String) async throws
}
