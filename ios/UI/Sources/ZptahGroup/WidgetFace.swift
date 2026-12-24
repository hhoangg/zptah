import Foundation

/// What a widget says at one moment, from the kept state. The rules are here so that every size follows them.
public enum WidgetFace: Equatable, Sendable {
    case signedOut
    case noComputer
    /// Every computer is turned off for widgets.
    case nothingChosen
    /// Signed in and paired, and nothing was read yet.
    case notRead
    /// Names are kept off the screen: only how many.
    case counts(Counts)
    case shown(Shown)

    public struct Counts: Equatable, Sendable {
        public var running: Int
        public var waiting: Int
        public var freshness: Freshness
        public var savedAt: Date
        /// The unlock brings the names back; otherwise they are turned off.
        public var locked: Bool
    }

    public struct Shown: Equatable, Sendable {
        public var computer: WidgetComputer
        public var freshness: Freshness
    }

    /// Old data is never drawn as if it were happening now.
    public enum Freshness: Equatable, Sendable {
        case current
        /// The computer is away.
        case offline
        /// Minutes since it was read.
        case old(Int)
    }

    public static let oldAfter: TimeInterval = 15 * 60

    public static func freshness(of computer: WidgetComputer, now: Date) -> Freshness {
        if !computer.online { return .offline }
        let age = now.timeIntervalSince(computer.savedAt)
        return age < oldAfter ? .current : .old(Int(age / 60))
    }

    /// `computer` is the one the widget was set to; without it, or when it is gone, the one read last.
    /// `concealed` is set by iOS redacting the view, and for lock screen widgets while "Hide while locked" is on.
    public static func of(state: WidgetState?, options: WidgetOptions, computer id: String?, now: Date, concealed: Bool) -> WidgetFace {
        guard let state else { return .signedOut }
        if state.paired.isEmpty { return .noComputer }
        let shown = state.computers.filter { !options.hiddenComputers.contains($0.id) }
        if shown.isEmpty { return state.paired.allSatisfy { options.hiddenComputers.contains($0.id) } ? .nothingChosen : .notRead }
        // A widget set to one computer never shows another in its place.
        let chosen: WidgetComputer?
        if let id, state.paired.contains(where: { $0.id == id }) {
            chosen = shown.first { $0.id == id }
        } else {
            chosen = shown.max { $0.savedAt < $1.savedAt }
        }
        guard let computer = chosen else { return .notRead }
        let freshness = freshness(of: computer, now: now)
        if concealed || !options.namesAndText {
            return .counts(Counts(running: computer.running, waiting: computer.waiting, freshness: freshness, savedAt: computer.savedAt, locked: options.namesAndText))
        }
        return .shown(Shown(computer: computer, freshness: freshness))
    }

    /// When a widget has to be drawn again without new data: as it gets old, and now and then after.
    public static func timeline(state: WidgetState?, now: Date) -> [Date] {
        var dates = [now] + [5, 10, 15, 30, 60].map { now.addingTimeInterval(Double($0) * 60) }
        dates += (state?.computers ?? []).map { $0.savedAt.addingTimeInterval(oldAfter) }.filter { $0 > now }
        return Array(Set(dates)).sorted()
    }
}
