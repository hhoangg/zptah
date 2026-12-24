import SwiftUI
import ZptahGroup

/// Which widget of the gallery.
public enum WidgetSubject: String, CaseIterable, Sendable {
    case running, needsYou, message, overview
}

/// The shapes of the design. The last three are the lock screen ones.
public enum WidgetShape: Sendable {
    case small, medium, large, inline, rectangular, circular

    public var onLockScreen: Bool { self == .inline || self == .rectangular || self == .circular }
}

/// Everything inside one widget, without its background: the widget extension draws it in a WidgetKit container and
/// the sample app at the design's size. It only shows and links; nothing here answers anything.
public struct ZptahWidgetView: View {
    let subject: WidgetSubject
    let shape: WidgetShape
    let face: WidgetFace
    /// The Monos for quick messages, in the person's order; empty means the first ones.
    let monos: [String]
    let now: Date

    public init(subject: WidgetSubject, shape: WidgetShape, face: WidgetFace, monos: [String] = [], now: Date) {
        self.subject = subject
        self.shape = shape
        self.face = face
        self.monos = monos
        self.now = now
    }

    public var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: shape == .inline ? .center : shape.onLockScreen ? .leading : .topLeading)
            // A widget has a fixed size: the largest text sizes would push the rows out of it.
            .dynamicTypeSize(...DynamicTypeSize.xLarge)
    }

    @ViewBuilder private var content: some View {
        switch shape {
        case .inline: inline
        case .rectangular: rectangular
        case .circular: circular
        case .small: small.padding(14)
        case .medium: medium.padding(14)
        case .large: large.padding(14)
        }
    }

    // MARK: Where a tap goes

    /// Where a tap on the widget itself goes; the rows of the larger ones have their own links.
    public static func url(subject: WidgetSubject, face: WidgetFace, monos: [String] = []) -> URL {
        switch face {
        case .signedOut, .notRead: return DeepLinks.home
        case .noComputer: return DeepLinks.pair
        case .nothingChosen: return DeepLinks.widgetSettings
        case .counts(let counts): return subject == .needsYou || counts.waiting > 0 ? DeepLinks.inbox : DeepLinks.sessions
        case .shown(let shown):
            let computer = shown.computer
            switch subject {
            case .running: return computer.running == 0 ? DeepLinks.newSession(computer: computer.id) : DeepLinks.sessions(computer: computer.id)
            case .needsYou, .overview: return DeepLinks.inbox(computer: computer.id)
            case .message: return chosen(computer, monos).first.map { DeepLinks.mono($0.id, computer: computer.id) } ?? DeepLinks.widgetSettings
            }
        }
    }

    static func chosen(_ computer: WidgetComputer, _ ids: [String]) -> [WidgetMono] {
        let picked = ids.compactMap { id in computer.monos.first { $0.id == id } }
        return Array((picked.isEmpty ? computer.monos : picked).prefix(4))
    }

    // MARK: Words

    static func age(_ date: Date, now: Date) -> String {
        let minutes = max(0, Int(now.timeIntervalSince(date) / 60))
        if minutes < 60 { return "\(max(1, minutes))m" }
        return minutes < 1440 ? "\(minutes / 60)h" : "\(minutes / 1440)d"
    }

    static func time(_ date: Date) -> String { date.formatted(date: .omitted, time: .shortened) }

    private static func plural(_ count: Int, _ word: String) -> String { "\(count) \(word)\(count == 1 ? "" : "s")" }

    private var title: String {
        switch subject {
        case .running: "Running"
        case .needsYou: "Needs you"
        case .message: "Message a Mono"
        case .overview: "zptah"
        }
    }

    // MARK: Parts

    private var mark: some View {
        PixelMono(MonoLook(.ghost, MonoLook.yellow), size: 20)
    }

    private func header(_ text: String, color: Color = Tone.muted, trailing: String? = nil) -> some View {
        HStack(spacing: 6) {
            mark
            Text(text).type(.metaMedium, color).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            if let trailing { Text(trailing).type(.caption, Tone.muted).lineLimit(1) }
        }
        .frame(height: 20)
    }

    /// An icon, a sentence and what to do about it: the states with nothing to list.
    private struct Notice {
        var icon: IconName
        var color: Color = Tone.muted
        var title: String
        var line: String
        var button: (title: String, url: URL)?
    }

    private var notice: Notice? {
        switch face {
        case .signedOut:
            Notice(icon: .keyhole, title: shape == .small ? "Sign in to zptah" : "You are signed out", line: shape == .small ? "Tap to open" : "Sign in to see your sessions.", button: ("Sign in", DeepLinks.home))
        case .noComputer:
            Notice(icon: .computer, title: "No computer yet", line: shape == .small ? "Tap to pair one" : "Pair one to see your sessions here.", button: ("Pair a computer", DeepLinks.pair))
        case .nothingChosen:
            Notice(icon: .eyeOff, title: "No computer shown", line: shape == .small ? "Tap to choose" : "Choose what widgets show in zptah.", button: ("Choose computers", DeepLinks.widgetSettings))
        case .notRead:
            Notice(icon: .refresh, title: "Nothing read yet", line: shape == .small ? "Tap to open" : "Open zptah once to fill this.", button: ("Open zptah", DeepLinks.home))
        default: nil
        }
    }

    @ViewBuilder private func noticeBody(_ notice: Notice, header text: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            header(text)
            if shape == .small {
                Icon(notice.icon, size: 26).foregroundStyle(notice.color).padding(.top, 12)
                Text(notice.title).type(.metaMedium).lineLimit(1).minimumScaleFactor(0.8).padding(.top, 14)
                Text(notice.line).type(.caption, Tone.muted).lineLimit(1).minimumScaleFactor(0.8).padding(.top, 2)
            } else {
                HStack(spacing: 12) {
                    Icon(notice.icon, size: 30).foregroundStyle(notice.color)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(notice.title).type(.label).lineLimit(1)
                        Text(notice.line).type(.meta, Tone.muted).lineLimit(1).minimumScaleFactor(0.8)
                    }
                }
                .padding(.top, 16)
                Spacer(minLength: 0)
                if let button = notice.button {
                    Link(destination: button.url) { pill(button.title) }
                }
            }
        }
    }

    private func pill(_ text: String, icon: IconName? = nil) -> some View {
        HStack(spacing: 6) {
            if let icon { Icon(icon, size: 16) }
            Text(text).type(.metaMedium).lineLimit(1)
        }
        .foregroundStyle(Tone.text)
        .frame(maxWidth: .infinity)
        .frame(height: 36)
        .background(Tone.raised, in: Capsule())
    }

    private func line(_ icon: IconName, _ color: Color, _ title: String, _ detail: String, _ age: String?, divider: Bool) -> some View {
        VStack(spacing: 0) {
            if divider { Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, 30) }
            HStack(alignment: .top, spacing: 10) {
                Icon(icon, size: 20).foregroundStyle(color).padding(.top, 8)
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).type(.label).lineLimit(1).privacySensitive()
                    Text(detail).type(.caption, Tone.muted).lineLimit(1).privacySensitive()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if let age { Text(age).type(.caption, Tone.muted).padding(.top, 1) }
            }
            .padding(.vertical, 6)
        }
        .frame(height: 48)
        .accessibilityElement(children: .combine)
    }

    private func needLine(_ need: WidgetNeed, in shown: WidgetFace.Shown, divider: Bool) -> some View {
        let live = shown.freshness == .current
        let url = need.mono ? DeepLinks.mono(need.id, computer: shown.computer.id) : DeepLinks.session(need.id, computer: shown.computer.id)
        return Link(destination: url) {
            line(need.question ? .chat : .shieldAlert, live ? (need.question ? Tone.accent : Tone.danger) : Tone.muted, need.title, need.detail,
                 need.at.map { Self.age($0, now: now) }, divider: divider)
        }
    }

    private func sessionLine(_ session: WidgetSession, in shown: WidgetFace.Shown, divider: Bool) -> some View {
        let live = shown.freshness == .current
        let (icon, color, word): (IconName, Color, String?) = switch session.status {
        case .working: live ? (.spinner, Tone.accent, nil) : (.clock, Tone.muted, "was running")
        case .needsYou: (.shieldAlert, live ? Tone.danger : Tone.muted, "needs you")
        case .done: (.success, live ? Tone.success : Tone.muted, "done")
        case .failed: (.warning, live ? Tone.danger : Tone.muted, "failed")
        case .idle: (.circle, Tone.muted, "idle")
        }
        return Link(destination: DeepLinks.session(session.id, computer: shown.computer.id)) {
            line(icon, color, session.title, [session.project, word ?? ""].filter { !$0.isEmpty }.joined(separator: " · "), Self.age(session.at, now: now), divider: divider)
        }
    }

    private func running(_ computer: WidgetComputer) -> [WidgetSession] {
        computer.sessions.filter { $0.status == .working }
    }

    private func face(of mono: WidgetMono, in computer: WidgetComputer) -> some View {
        Link(destination: DeepLinks.mono(mono.id, computer: computer.id)) {
            VStack(spacing: 4) {
                Self.avatar(mono, size: 36).frame(width: 60, height: 60).background(Tone.raised, in: Circle())
                Text(mono.name).type(.caption).lineLimit(1).privacySensitive()
            }
            .frame(maxWidth: .infinity)
        }
        .accessibilityLabel("Message \(mono.name)")
    }

    private static func avatar(_ mono: WidgetMono, size: CGFloat) -> PixelMono {
        PixelMono(MonoLook(Mascot(rawValue: mono.mascot) ?? .ghost, Color(hex: mono.color)), size: size)
    }

    private func faces(_ computer: WidgetComputer) -> some View {
        HStack(spacing: 0) {
            let chosen = Self.chosen(computer, monos)
            ForEach(chosen) { face(of: $0, in: computer) }
            ForEach(chosen.count..<4, id: \.self) { _ in Color.clear.frame(maxWidth: .infinity, maxHeight: 1) }
        }
    }

    /// "Updated 25 min ago", or when it was saved for a computer that is away. `nil` while it is current.
    private func staleHeader(_ freshness: WidgetFace.Freshness, savedAt: Date, title: String) -> (text: String, trailing: String)? {
        switch freshness {
        case .current: nil
        case .offline: ("\(title) · saved at \(Self.time(savedAt))", "Offline")
        case .old(let minutes): ("Updated \(minutes < 60 ? "\(minutes) min" : Self.age(savedAt, now: now)) ago", "Tap to update")
        }
    }

    // MARK: Small

    @ViewBuilder private var small: some View {
        if let notice {
            noticeBody(notice, header: "zptah")
        } else if case .counts(let counts) = face {
            count(header: "zptah", number: counts.waiting, color: counts.freshness == .current ? Tone.text : Tone.muted,
                  first: counts.freshness == .current ? "Waiting for you" : "Saved at \(Self.time(counts.savedAt))",
                  second: counts.locked ? "Unlock to see them" : "Names are off")
        } else if case .shown(let shown) = face {
            smallShown(shown)
        }
    }

    private func count(header text: String, number: Int, color: Color, first: String, second: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            header(text)
            Text("\(number)").type(.number, color).padding(.top, 10)
            Text(first).type(.metaMedium).lineLimit(1).minimumScaleFactor(0.8).padding(.top, 8).privacySensitive()
            Text(second).type(.caption, Tone.muted).lineLimit(1).padding(.top, 2).privacySensitive()
        }
    }

    @ViewBuilder private func smallShown(_ shown: WidgetFace.Shown) -> some View {
        let computer = shown.computer
        let live = shown.freshness == .current
        let away: (String, String)? = switch shown.freshness {
        case .current: nil
        case .offline: ("\(computer.name) offline", "Saved at \(Self.time(computer.savedAt))")
        case .old: ("Saved at \(Self.time(computer.savedAt))", "Tap to update")
        }
        switch subject {
        case .message:
            if let mono = Self.chosen(computer, monos).first {
                VStack(alignment: .leading, spacing: 0) {
                    Self.avatar(mono, size: 48).padding(.top, 2).padding(.leading, 0)
                    Text(mono.name).type(.row).lineLimit(1).padding(.top, 10).privacySensitive()
                    Spacer(minLength: 0)
                    pill("Message", icon: .compose)
                }
            } else {
                noticeBody(Notice(icon: .bot, title: "No Monos", line: "Tap to choose"), header: "zptah")
            }
        case .running:
            if computer.running == 0, live {
                noticeBody(Notice(icon: .moon, title: "Nothing is running", line: "Tap to start one"), header: title)
            } else {
                let first = running(computer).first
                count(header: title, number: computer.running, color: live ? Tone.text : Tone.muted,
                      first: away?.0 ?? first?.title ?? "Sessions running",
                      second: away?.1 ?? first.map { [$0.project, Self.age($0.at, now: now)].filter { !$0.isEmpty }.joined(separator: " · ") } ?? "")
            }
        case .needsYou, .overview:
            if computer.waiting == 0, live {
                noticeBody(Notice(icon: .success, color: Tone.success, title: "All caught up", line: "Nothing waits"), header: "Needs you")
            } else {
                let approvals = computer.waiting - computer.questions
                let first = approvals > 0 ? Self.plural(approvals, "approval") : Self.plural(computer.questions, "question")
                count(header: "Needs you", number: computer.waiting, color: live ? Tone.warning : Tone.muted,
                      first: away?.0 ?? first,
                      second: away?.1 ?? (approvals > 0 && computer.questions > 0 ? Self.plural(computer.questions, "question") : ""))
            }
        }
    }

    // MARK: Medium

    @ViewBuilder private var medium: some View {
        if let notice {
            noticeBody(notice, header: "zptah")
        } else if case .counts(let counts) = face {
            noticeBody(Notice(icon: counts.locked ? .lock : .eyeOff,
                              title: "\(Self.plural(counts.running, "session")) running, \(counts.waiting) waiting",
                              line: counts.freshness != .current ? "Saved at \(Self.time(counts.savedAt))." : counts.locked ? "Unlock to see names and text." : "Names are off in zptah."),
                       header: "zptah")
        } else if case .shown(let shown) = face {
            mediumShown(shown)
        }
    }

    @ViewBuilder private func mediumShown(_ shown: WidgetFace.Shown) -> some View {
        let computer = shown.computer
        let live = shown.freshness == .current
        let stale = staleHeader(shown.freshness, savedAt: computer.savedAt, title: title)
        switch subject {
        case .message:
            if Self.chosen(computer, monos).isEmpty {
                noticeBody(Notice(icon: .bot, title: "No Monos on this phone", line: "Choose what this phone shows in zptah.", button: ("Choose Monos", DeepLinks.widgetSettings)), header: title)
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    header(title)
                    faces(computer).padding(.top, 18)
                    Spacer(minLength: 0)
                }
            }
        case .running:
            let rows = Array(running(computer).prefix(2))
            if rows.isEmpty, live {
                noticeBody(Notice(icon: .moon, title: "Nothing is running", line: "Start one on \(computer.name).", button: ("New session", DeepLinks.newSession(computer: computer.id))), header: title)
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    header(stale?.text ?? "\(computer.running) running on \(computer.name)", color: stale == nil ? Tone.muted : Tone.warning, trailing: stale?.trailing)
                    VStack(spacing: 0) {
                        ForEach(Array(rows.enumerated()), id: \.element.id) { index, session in sessionLine(session, in: shown, divider: index > 0) }
                    }
                    .padding(.top, 6)
                    Spacer(minLength: 0)
                }
            }
        case .needsYou, .overview:
            if computer.waiting == 0, live {
                let first = Self.chosen(computer, monos).first
                noticeBody(Notice(icon: .success, color: Tone.success, title: "You're all caught up", line: "Approvals and questions show up here.",
                                  button: first.map { ("Message a Mono", DeepLinks.mono($0.id, computer: computer.id)) }), header: "Needs you")
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    header(stale?.text ?? "\(computer.waiting) need\(computer.waiting == 1 ? "s" : "") you", color: stale == nil ? Tone.muted : Tone.warning,
                           trailing: stale?.trailing ?? (computer.waiting > 2 ? "\(computer.waiting - 2) more" : nil))
                    VStack(spacing: 0) {
                        ForEach(Array(computer.needs.prefix(2).enumerated()), id: \.element.id) { index, need in needLine(need, in: shown, divider: index > 0) }
                    }
                    .padding(.top, 6)
                    Spacer(minLength: 0)
                }
            }
        }
    }

    // MARK: Large

    @ViewBuilder private var large: some View {
        if case .shown(let shown) = face {
            if subject == .overview { overview(shown) } else { sessions(shown) }
        } else {
            medium.padding(-14).padding(14)
        }
    }

    private func overview(_ shown: WidgetFace.Shown) -> some View {
        let computer = shown.computer
        let live = shown.freshness == .current
        let stale = staleHeader(shown.freshness, savedAt: computer.savedAt, title: computer.name)
        return VStack(alignment: .leading, spacing: 0) {
            header(stale?.text ?? computer.name, color: stale == nil ? Tone.muted : Tone.warning, trailing: stale?.trailing ?? Self.time(computer.savedAt))
            Text(computer.waiting == 0 ? (live ? "Nothing needs you" : "Nothing waited") : "\(computer.waiting) need\(computer.waiting == 1 ? "s" : "") you")
                .type(.metaMedium, computer.waiting > 0 && live ? Tone.warning : Tone.muted).padding(.top, 12)
            VStack(spacing: 0) {
                ForEach(Array(computer.needs.prefix(2).enumerated()), id: \.element.id) { index, need in needLine(need, in: shown, divider: false).padding(.top, index > 0 ? -2 : 0) }
            }
            Spacer(minLength: 0)
            Rectangle().fill(Tone.border).frame(height: 1)
            Text("\(computer.running) \(live ? "running" : "were running")").type(.metaMedium, Tone.muted).padding(.top, 9)
            if let first = running(computer).first { sessionLine(first, in: shown, divider: false) } else { Color.clear.frame(height: 48) }
            Rectangle().fill(Tone.border).frame(height: 1)
            faces(computer).padding(.top, 11)
        }
    }

    private func sessions(_ shown: WidgetFace.Shown) -> some View {
        let computer = shown.computer
        let stale = staleHeader(shown.freshness, savedAt: computer.savedAt, title: "Sessions")
        return VStack(alignment: .leading, spacing: 0) {
            header(stale?.text ?? "Sessions on \(computer.name)", color: stale == nil ? Tone.muted : Tone.warning, trailing: stale?.trailing ?? Self.time(computer.savedAt))
            VStack(spacing: 0) {
                ForEach(Array(computer.sessions.prefix(6).enumerated()), id: \.element.id) { index, session in sessionLine(session, in: shown, divider: index > 0) }
            }
            .padding(.top, 10)
            if computer.sessions.isEmpty {
                Text("No sessions").type(.meta, Tone.muted)
            }
            Spacer(minLength: 0)
        }
    }

    // MARK: Lock screen. Drawn in the colours iOS gives it.

    private var inline: some View {
        let text: String = switch face {
        case .signedOut: "Sign in to zptah"
        case .noComputer: "No computer paired"
        case .nothingChosen, .notRead: "Open zptah"
        case .counts(let counts): counts.freshness == .current ? "\(counts.waiting) need you · \(counts.running) running" : "Saved at \(Self.time(counts.savedAt))"
        case .shown(let shown): shown.freshness == .current ? "\(shown.computer.waiting) need you · \(shown.computer.running) running" : "Saved at \(Self.time(shown.computer.savedAt))"
        }
        return Label { Text(text) } icon: { Image(IconName.alert.rawValue, bundle: .module) }
    }

    private func lockLines(_ icon: IconName, _ head: String, _ title: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Icon(icon, size: 16)
                Text(head).type(.metaMedium).lineLimit(1).widgetPrimary()
            }
            Text(title).type(.metaMedium).lineLimit(1).privacySensitive()
            Text(detail).type(.caption, Tone.soft).lineLimit(1).privacySensitive()
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var rectangular: some View {
        switch face {
        case .signedOut: lockLines(.lock, "zptah", "You are signed out", "Tap to sign in")
        case .noComputer: lockLines(.computer, "zptah", "No computer yet", "Tap to pair one")
        case .nothingChosen: lockLines(.eyeOff, "zptah", "No computer shown", "Tap to choose")
        case .notRead: lockLines(.refresh, "zptah", "Nothing read yet", "Tap to open")
        case .counts(let counts):
            switch counts.freshness {
            case .current:
                lockLines(counts.locked ? .keyhole : .eyeOff, "zptah", subject == .running ? "\(counts.running) running" : "\(counts.waiting) need you", counts.locked ? "Unlock to see them" : "Names are off")
            default:
                lockLines(.computerOff, "zptah", subject == .running ? "\(counts.running) were running" : "\(counts.waiting) needed you", "Saved at \(Self.time(counts.savedAt))")
            }
        case .shown(let shown):
            let computer = shown.computer
            let saved = "Saved at \(Self.time(computer.savedAt))"
            if shown.freshness != .current {
                lockLines(.computerOff, shown.freshness == .offline ? "\(computer.name) offline" : computer.name,
                          subject == .running ? "\(computer.running) were running" : "\(computer.waiting) needed you", saved)
            } else if subject == .running {
                let first = running(computer).first
                lockLines(.terminal, "\(computer.running) running", first?.title ?? "Nothing is running",
                          first.map { [$0.project, Self.age($0.at, now: now)].filter { !$0.isEmpty }.joined(separator: " · ") } ?? computer.name)
            } else {
                let first = computer.needs.first
                lockLines(.alert, "\(computer.waiting) need you", first?.title ?? "All caught up",
                          first.map { [$0.question ? "Question" : "Approval", $0.at.map { Self.age($0, now: now) } ?? ""].filter { !$0.isEmpty }.joined(separator: " · ") } ?? computer.name)
            }
        }
    }

    private func round(_ icon: IconName, _ value: String, _ label: String) -> some View {
        VStack(spacing: 0) {
            Icon(icon, size: 20)
            Text(value).type(.title).widgetPrimary()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
    }

    @ViewBuilder private var circular: some View {
        let icon: IconName = subject == .running ? .terminal : .alert
        switch face {
        case .signedOut: round(.lock, "–", "Signed out of zptah")
        case .noComputer, .nothingChosen, .notRead: round(icon, "–", "Open zptah")
        case .counts(let counts):
            let value = subject == .running ? counts.running : counts.waiting
            round(counts.freshness == .current ? icon : .computerOff, counts.freshness == .current ? "\(value)" : "–", subject == .running ? "\(value) running" : "\(value) need you")
        case .shown(let shown):
            if subject == .message, let mono = Self.chosen(shown.computer, monos).first {
                Self.avatar(mono, size: 40).frame(maxWidth: .infinity, maxHeight: .infinity).accessibilityElement().accessibilityLabel("Message \(mono.name)")
            } else {
                let value = subject == .running ? shown.computer.running : shown.computer.waiting
                round(shown.freshness == .current ? icon : .computerOff, shown.freshness == .current ? "\(value)" : "–", subject == .running ? "\(value) running" : "\(value) need you")
            }
        }
    }
}

private extension View {
    /// Keeps the number readable when iOS tints the lock screen.
    func widgetPrimary() -> some View { foregroundStyle(.primary) }
}
