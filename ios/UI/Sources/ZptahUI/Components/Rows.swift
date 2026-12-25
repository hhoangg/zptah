import SwiftUI

/// Rows on one surface with a divider between them.
struct RowGroup<Data: RandomAccessCollection, ID: Hashable, Row: View>: View {
    let data: Data
    let id: KeyPath<Data.Element, ID>
    var fill: Color = Tone.surface
    @ViewBuilder let row: (Data.Element) -> Row

    init(_ data: Data, id: KeyPath<Data.Element, ID>, fill: Color = Tone.surface, @ViewBuilder row: @escaping (Data.Element) -> Row) {
        self.data = data
        self.id = id
        self.fill = fill
        self.row = row
    }

    var body: some View {
        VStack(spacing: 0) {
            ForEach(data, id: id) { element in
                row(element).overlay(alignment: .top) {
                    if element[keyPath: id] != data.first?[keyPath: id] {
                        Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset).offset(y: -0.5)
                    }
                }
            }
        }
        .background(fill)
        .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
    }
}

extension RowGroup where Data.Element: Identifiable, ID == Data.Element.ID {
    init(_ data: Data, @ViewBuilder row: @escaping (Data.Element) -> Row) { self.init(data, id: \.id, row: row) }
}

/// The small title above a group, with an optional link on the right.
struct SectionLabel: View {
    let title: String
    var suffix: String?
    var link: String?
    var action: (() -> Void)?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            HStack(spacing: 4) {
                // With a suffix the title is a name, which is cut rather than wrapped.
                Text(title).type(.metaMedium, Tone.muted).lineLimit(suffix == nil ? nil : 1)
                if let suffix { Text(suffix).type(.metaMedium, Tone.muted).fixedSize() }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            if let link {
                if let action {
                    Button(action: action) { Text(link).type(.metaMedium, Tone.accent).touchTarget(height: 18) }
                        .buttonStyle(PressableStyle())
                        .accessibilityLabel("\(link), \(title)")
                } else {
                    Text(link).type(.metaMedium, Tone.accent)
                }
            }
        }
        .padding(.horizontal, 4)
        .padding(.bottom, 8)
    }
}

/// A row that puts its trailing part under the text at accessibility sizes, where both no longer fit side by side.
private struct AdaptiveRow<Leading: View, Main: View, Trailing: View>: View {
    var spacing: CGFloat
    @ViewBuilder let leading: Leading
    @ViewBuilder let main: Main
    @ViewBuilder let trailing: Trailing
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        HStack(alignment: typeSize.isAccessibilitySize ? .top : .center, spacing: spacing) {
            leading
            if typeSize.isAccessibilitySize {
                VStack(alignment: .leading, spacing: 6) { main; trailing }.frame(maxWidth: .infinity, alignment: .leading)
            } else {
                main.frame(maxWidth: .infinity, alignment: .leading)
                trailing
            }
        }
        .padding(.trailing, Metric.margin)
    }
}

struct MonoRow: View {
    let mono: MonoSummary
    let now: Date
    /// Saved data: what it was doing then is not what it does now.
    var stale = false
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        AdaptiveRow(spacing: 14) {
            PixelMono(mono.look)
        } main: {
            VStack(alignment: .leading, spacing: 2) {
                Text(mono.name).type(.headline).lineLimit(1)
                Text(mono.line).type(.meta, mono.activity == .working && !stale ? Tone.accent : Tone.muted).lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
            }
        } trailing: {
            VStack(alignment: typeSize.isAccessibilitySize ? .leading : .trailing, spacing: 4) {
                if let at = mono.at { Text(Format.age(at, now: now)).type(.caption, Tone.muted) }
                switch stale ? .idle : mono.activity {
                case .needsYou: StatusPill(text: "Needs you", style: .warning)
                case .working: Spinner().foregroundStyle(Tone.accent)
                case .unread(let count): UnreadCount(count: count)
                case .idle: EmptyView()
                }
            }
        }
        .padding(.leading, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 76)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    private var spoken: String {
        let state: String? = switch stale ? .idle : mono.activity {
        case .needsYou: "Needs you"
        case .working: "Working"
        case .unread(let count): "\(count) unread"
        case .idle: nil
        }
        return [mono.name, state, mono.line, mono.at.map { Format.spokenAge($0, now: now) }].compactMap { $0 }.joined(separator: ", ")
    }
}

private struct UnreadCount: View {
    let count: Int

    var body: some View {
        Text(Format.badge(count) ?? "")
            .type(.micro, Tone.inverse)
            .padding(.horizontal, 6)
            .padding(.vertical, 3)
            .frame(minWidth: 20)
            .background(Tone.accent, in: Capsule())
    }
}

struct SessionRow: View {
    let session: SessionSummary
    let now: Date
    var stale = false
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .body) private var tile: CGFloat = 34

    var body: some View {
        AdaptiveRow(spacing: 12) {
            Group {
                switch shown {
                case .working: Spinner()
                case .needsYou: Icon(.alert, size: 18)
                case .done: Icon(.success, size: 18)
                case .failed: Icon(.cancelCircle, size: 18)
                case .idle: Icon(.chat, size: 18)
                }
            }
            .foregroundStyle(color)
            .frame(width: tile, height: tile)
            .background(Tone.raised, in: Circle())
        } main: {
            VStack(alignment: .leading, spacing: 1) {
                Text(session.title).type(.row).lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                Text(session.subtitle).type(.meta, Tone.muted).lineLimit(1).truncationMode(.middle)
            }
        } trailing: {
            VStack(alignment: typeSize.isAccessibilitySize ? .leading : .trailing, spacing: 2) {
                Text(status).type(.metaMedium, color)
                Text(Format.age(session.at, now: now)).type(.caption, Tone.muted)
            }
            .fixedSize()
        }
        .padding(.leading, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 68)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(session.title), \(status), \(session.subtitle), \(Format.spokenAge(session.at, now: now))")
    }

    private var wasWorking: Bool { stale && session.status == .working }
    private var shown: SessionSummary.Status { wasWorking ? .idle : session.status }

    private var status: String {
        if wasWorking { return "Was working" }
        return switch session.status {
        case .working: "Working"
        case .needsYou: "Needs you"
        case .done: "Done"
        case .failed: "Failed"
        case .idle: "Idle"
        }
    }

    private var color: Color {
        switch shown {
        case .working: Tone.accent
        case .needsYou: Tone.warning
        case .done: Tone.success
        case .failed: Tone.danger
        case .idle: Tone.muted
        }
    }
}

/// The general row of Settings, sheets and file lists.
struct ListRow: View {
    enum Trailing { case none, chevron, check(Bool) }

    let icon: IconName
    let title: String
    var subtitle: String?
    var value: String?
    var valueColor: Color = Tone.muted
    var iconColor: Color = Tone.text
    var titleColor: Color = Tone.text
    var pill: (text: String, style: StatusPill.Style)?
    var trailing: Trailing = .chevron
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        AdaptiveRow(spacing: 14) {
            Icon(icon).foregroundStyle(iconColor)
        } main: {
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(.row, titleColor).lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                if let subtitle { Text(subtitle).type(.meta, Tone.muted).lineLimit(typeSize.isAccessibilitySize ? 3 : 1) }
            }
        } trailing: {
            HStack(spacing: 6) {
                // A long one (a name, a title) gives way to the row instead of pushing it off the screen. At the largest
                // sizes every one may wrap: even a short one is then wider than the screen.
                if let value {
                    Text(value).type(.labelRegular, valueColor).lineLimit(typeSize.isAccessibilitySize ? 3 : 1)
                        .fixedSize(horizontal: !typeSize.isAccessibilitySize && value.count <= 28, vertical: false)
                }
                if let pill { StatusPill(text: pill.text, style: pill.style).fixedSize() }
                switch trailing {
                case .none: EmptyView()
                case .chevron: Icon(.chevronRight, size: 18).foregroundStyle(Tone.faint)
                case .check(let on): Icon(.check, size: 20).foregroundStyle(Tone.accent).opacity(on ? 1 : 0)
                }
            }
        }
        .padding(.leading, 16)
        .padding(.vertical, 10)
        .frame(minHeight: subtitle == nil ? 54 : 66)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([title, subtitle, value, pill?.text].compactMap { $0 }.joined(separator: ", "))
        .accessibilityAddTraits(isChecked ? .isSelected : [])
    }

    private var isChecked: Bool { if case .check(true) = trailing { true } else { false } }
}

/// The computer at the top of Settings.
struct ComputerRow: View {
    let computer: Computer

    var body: some View {
        MachineRow(icon: .laptop, name: computer.name, note: "\(computer.status.label) · \(computer.canControl ? "this phone has Control" : "this phone can read only")", dot: computer.status.color)
    }
}

/// A computer: its picture with the state as a dot, its name and a line about it.
struct MachineRow: View {
    let icon: IconName
    let name: String
    let note: String
    let dot: Color
    var checked: Bool?
    /// The colour of the group the row is in, for the ring around the dot.
    var ground: Color = Tone.surface

    var body: some View {
        AdaptiveRow(spacing: 14) {
            Icon(icon)
                .foregroundStyle(Tone.text)
                .frame(width: 38, height: 38)
                .background(Tone.raised, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(alignment: .bottomTrailing) {
                    Circle().fill(dot).padding(2).background(ground, in: Circle()).frame(width: 12, height: 12).offset(x: 3, y: 3)
                }
        } main: {
            VStack(alignment: .leading, spacing: 1) {
                Text(name).type(.row).lineLimit(1)
                Text(note).type(.meta, Tone.muted)
            }
        } trailing: {
            if checked == true { Icon(.check, size: 20).foregroundStyle(Tone.accent) } else { Icon(.chevronRight, size: 18).foregroundStyle(Tone.faint) }
        }
        .padding(.leading, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 72)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(checked == true ? .isSelected : [])
    }
}

extension Computer.Status {
    var label: String {
        switch self {
        case .online: "Online"
        case .reconnecting: "Reconnecting…"
        case .offline: "Offline"
        case .connecting: "Connecting…"
        case .noRelay: "No relay"
        }
    }

    var color: Color {
        switch self {
        case .online: Tone.success
        case .reconnecting, .connecting: Tone.warning
        case .offline, .noRelay: Tone.danger
        }
    }
}

/// The shape of a row while the first load runs.
struct SkeletonRow: View {
    var dot: CGFloat = 34

    var body: some View {
        HStack(spacing: 12) {
            Circle().fill(Tone.raised).frame(width: dot, height: dot)
            VStack(alignment: .leading, spacing: 8) {
                Capsule().fill(Tone.raised).frame(width: 170, height: 12)
                Capsule().fill(Tone.raised).frame(width: 110, height: 10)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, dot == 34 ? 14 : 16)
        .frame(minHeight: 68)
        .accessibilityHidden(true)
    }
}
