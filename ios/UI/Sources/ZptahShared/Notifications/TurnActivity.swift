import SwiftUI
#if canImport(ActivityKit) && !targetEnvironment(macCatalyst)
import ActivityKit
import ZptahUI
#endif

/// The Live Activity of one turn (S273 to S281). The same shape a later ActivityKit push carries in `content-state`
/// and `attributes`; it is written down in the plan.
public struct TurnActivity: Hashable, Codable, Sendable {
    public enum Phase: String, Codable, Sendable { case running, waiting, finished, failed }

    public var desktopId: String
    public var desktopName: String
    /// "session" or "mono".
    public var target: String
    public var chatId: String
    public var title: String
    public var project: String?

    public struct State: Hashable, Codable, Sendable {
        public var phase: Phase
        /// The step, the question, or how it ended. `nil` when nothing is known: nothing is made up.
        public var line: String?
        /// Seconds since 1970.
        public var startedAt: Double
        public var endedAt: Double?

        public init(phase: Phase, line: String?, startedAt: Double, endedAt: Double? = nil) {
            self.phase = phase
            self.line = line
            self.startedAt = startedAt
            self.endedAt = endedAt
        }
    }

    public init(desktopId: String, desktopName: String, target: String, chatId: String, title: String, project: String?) {
        self.desktopId = desktopId
        self.desktopName = desktopName
        self.target = target
        self.chatId = chatId
        self.title = title
        self.project = project
    }

    public var place: String { [project.map(HiddenText.line), HiddenText.line(desktopName)].compactMap { $0 }.joined(separator: " · ") }

    public func link(_ to: ActivityLink.Destination) -> URL {
        ActivityLink(target: target, chatId: chatId, desktopId: desktopId, destination: to).url
    }
}

#if canImport(ActivityKit) && !targetEnvironment(macCatalyst)
public struct TurnActivityAttributes: ActivityAttributes {
    public typealias ContentState = TurnActivity.State
    public var turn: TurnActivity
    public init(_ turn: TurnActivity) { self.turn = turn }
}
#endif

/// `zptah://open/<session|mono>/<id>?desktop=<id>&to=<answer|reply|open>`, the buttons of a Live Activity. Untrusted
/// like any link: only these three places, and only ids of the safe alphabet.
public struct ActivityLink: Equatable, Sendable {
    public enum Destination: String, Sendable { case answer, reply, open }
    public var target: String
    public var chatId: String
    public var desktopId: String
    public var destination: Destination

    public init(target: String, chatId: String, desktopId: String, destination: Destination) {
        self.target = target
        self.chatId = chatId
        self.desktopId = desktopId
        self.destination = destination
    }

    public var url: URL {
        var parts = URLComponents()
        parts.scheme = "zptah"
        parts.host = "open"
        parts.path = "/\(target)/\(chatId)"
        parts.queryItems = [URLQueryItem(name: "desktop", value: desktopId), URLQueryItem(name: "to", value: destination.rawValue)]
        return parts.url ?? URL(string: "zptah://open")!
    }

    public init?(_ url: URL) {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false), parts.scheme == "zptah", parts.host == "open" else { return nil }
        let path = parts.path.split(separator: "/").map(String.init)
        let query = { (name: String) in parts.queryItems?.first { $0.name == name }?.value }
        guard path.count == 2, path[0] == "session" || path[0] == "mono", let chatId = NotificationPayload.safeId(path[1]),
              let desktopId = NotificationPayload.safeId(query("desktop")), let destination = query("to").flatMap(Destination.init) else { return nil }
        self.init(target: path[0], chatId: chatId, desktopId: desktopId, destination: destination)
    }
}

extension TurnActivity.Phase {
    public var tint: Color {
        switch self {
        case .running: Color(hex: 0x459CF7)
        case .waiting: Tone.warning
        case .finished: Tone.success
        case .failed: Tone.danger
        }
    }

    var icon: IconName {
        switch self {
        case .running: .spinner
        case .waiting: .alert
        case .finished: .success
        case .failed: .warning
        }
    }

    /// The word of the compact island.
    var word: String? {
        switch self {
        case .running: nil
        case .waiting: "Answer"
        case .finished: "Done"
        case .failed: "Failed"
        }
    }
}

/// The pieces the lock screen card and the Dynamic Island are made of. They only show and link; nothing here answers.
public struct TurnActivityParts {
    public let turn: TurnActivity
    public let state: TurnActivity.State
    /// The activity was not updated for a while: the app is not running and there is no push.
    public let stale: Bool
    /// "Hide while locked": the lock screen card names nothing, and the system is asked to cover the rest.
    public let hide: Bool
    /// "Names and text" is off: no title, project or question, locked or not.
    public let namesOff: Bool

    public init(turn: TurnActivity, state: TurnActivity.State, stale: Bool = false, hide: Bool, namesOff: Bool = false) {
        self.turn = turn
        self.state = state
        self.stale = stale
        self.hide = hide
        self.namesOff = namesOff
    }

    var names: (title: String, place: String) {
        namesOff ? ("A session", "zptah") : (HiddenText.line(turn.title), turn.place)
    }

    var line: String {
        if stale { return "Not updated. Open zptah to see where it is." }
        if !namesOff, let line = state.line { return HiddenText.plain(HiddenText.segments(line, max: 200)) }
        return switch state.phase {
        case .running: "Working"
        case .waiting: "Waits for you"
        case .finished: "Finished"
        case .failed: "Failed"
        }
    }

    public var mark: some View {
        MascotShape(.ghost).fill(MonoLook.yellow).aspectRatio(1, contentMode: .fit)
    }

    /// "12:04" while it runs, "14m" once it ended or waits.
    public var time: some View { time(.system(size: 17, weight: .semibold)) }

    private func time(_ font: Font) -> some View {
        let start = Date(timeIntervalSince1970: state.startedAt)
        return Group {
            if state.phase == .running, state.endedAt == nil, !stale {
                Text(timerInterval: start...Date.distantFuture, countsDown: false)
                    .multilineTextAlignment(.trailing)
            } else {
                Text("\(max(0, Int(((state.endedAt ?? start.timeIntervalSince1970) - state.startedAt) / 60)))m")
            }
        }
        .font(font.monospacedDigit())
        .foregroundStyle(state.phase.tint)
    }

    public var heading: some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(names.title).type(.row).lineLimit(1)
            Text(names.place).type(.meta, Tone.muted).lineLimit(1)
        }
        .privacySensitive(hide)
    }

    public var status: some View {
        HStack(spacing: 10) {
            Icon(state.phase.icon, size: 20).foregroundStyle(state.phase.tint)
            Text(line).type(.labelRegular).lineLimit(2).privacySensitive(hide)
            Spacer(minLength: 0)
        }
    }

    public var word: some View {
        Group {
            if let word = state.phase.word {
                Text(word).font(.system(size: 13, weight: .medium)).foregroundStyle(state.phase.tint)
            } else {
                time(.system(size: 13, weight: .medium)).frame(maxWidth: 44)
            }
        }
    }

    public var minimal: some View { Icon(state.phase.icon, size: 18).foregroundStyle(state.phase.tint) }

    /// The buttons of the expanded island (S279 to S281).
    @ViewBuilder public var buttons: some View {
        switch state.phase {
        case .running: EmptyView()
        case .waiting: button("Answer", .answer, primary: true)
        case .finished: HStack(spacing: 9) { button("Reply", .reply, primary: false); button("Open", .open, primary: true) }
        case .failed: button("Open", .open, primary: true)
        }
    }

    private func button(_ title: String, _ to: ActivityLink.Destination, primary: Bool) -> some View {
        Link(destination: turn.link(to)) {
            Text(title).font(.system(size: 15, weight: .semibold))
                .foregroundStyle(primary ? Tone.inverse : Tone.text)
                .frame(maxWidth: .infinity, minHeight: 30)
                .background(primary ? Tone.inverseSurface : Color(hex: 0x2A2A2A), in: Capsule())
        }
    }

    /// What the lock screen card is made of. iOS redaction does not cover a Live Activity while access when locked is
    /// allowed (its default), so with "Hide while locked" no name or question gets there at all.
    var onLockScreen: TurnActivityParts {
        TurnActivityParts(turn: turn, state: state, stale: stale, hide: hide, namesOff: namesOff || hide)
    }

    /// The card on the lock screen (S273 to S276).
    public var lockScreen: some View { onLockScreen.card }

    private var card: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                mark.frame(width: 26).frame(width: 40, height: 40).background(Tone.background, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                heading
                Spacer(minLength: 0)
                time.frame(maxWidth: 70, alignment: .trailing)
            }
            HStack(spacing: 8) {
                status
                if state.phase == .waiting {
                    Link(destination: turn.link(.answer)) {
                        Text("Answer").font(.system(size: 13, weight: .semibold)).foregroundStyle(Tone.inverse)
                            .padding(.horizontal, 18).frame(height: 36).background(Tone.inverseSurface, in: Capsule())
                    }
                }
            }
            .frame(minHeight: 36)
        }
        .padding([.top, .horizontal], 16)
        .padding(.bottom, 5)
        .foregroundStyle(Tone.text)
    }
}

/// How the activity of a turn started on this phone follows what `workspace.list` says.
public enum TurnProgress {
    /// The computer may take this long to call a just sent turn busy.
    public static let startGrace: TimeInterval = 20
    /// A finished turn stays this long (S277); a failed one until it is opened.
    public static let finishedStays: TimeInterval = 4 * 60

    /// The state after a list: `nil` means leave it as it is. `question` is what the computer asks, if it asks.
    public static func next(_ state: TurnActivity.State, busy: Bool, waiting: Bool, question: String?, sawBusy: Bool, now: Date) -> TurnActivity.State? {
        guard state.phase == .running || state.phase == .waiting else { return nil }
        let time = now.timeIntervalSince1970
        if waiting { return .init(phase: .waiting, line: question ?? state.line.flatMap { state.phase == .waiting ? $0 : nil }, startedAt: state.startedAt, endedAt: time) }
        if busy { return .init(phase: .running, line: nil, startedAt: state.startedAt) }
        guard sawBusy || time - state.startedAt > startGrace else { return nil }
        // The list does not say whether it ended well, so this is only "Finished".
        return .init(phase: .finished, line: nil, startedAt: state.startedAt, endedAt: time)
    }
}
