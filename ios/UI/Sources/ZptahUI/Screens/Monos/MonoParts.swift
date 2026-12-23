import SwiftUI

/// A page that reads something from the computer first: a spinner, then the content, or what went wrong.
struct Loading<Value: Sendable, Content: View>: View {
    let store: AppStore
    /// The page reads again when this changes.
    var key: Int = 0
    let load: (any MonosBackend) async throws -> Value
    @Binding var value: Value?
    @ViewBuilder let content: (Value) -> Content
    @State private var failure: String?

    var body: some View {
        Group {
            if let value {
                content(value)
            } else if let failure {
                Banner(icon: .warning, title: "Could not load", subtitle: failure, style: .danger)
            } else {
                HStack(spacing: 8) {
                    Spinner()
                    Text("Asking \(store.computer.name)…").type(.meta, Tone.muted)
                }
                .frame(maxWidth: .infinity, minHeight: 44)
            }
        }
        .task(id: key) {
            guard let backend = store.monosBackend else { failure = "Not available on this computer."; return }
            failure = nil
            do {
                let loaded = try await load(backend)
                if !Task.isCancelled { value = loaded }
            } catch {
                if !Task.isCancelled { failure = error.localizedDescription }
            }
        }
    }
}

/// One surface around rows that are not from one list, with the dividers between them.
struct Card<Content: View>: View {
    var radius: CGFloat = Metric.groupRadius
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }
            .background(Tone.surface)
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
    }
}

/// The line between two rows of a `Card`.
struct RowDivider: View {
    var body: some View {
        Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset).padding(.vertical, -0.5).zIndex(1)
    }
}

/// A row with a switch.
struct SwitchRow: View {
    let icon: IconName
    let title: String
    var subtitle: String?
    var iconColor: Color = Tone.text
    let isOn: Binding<Bool>

    var body: some View {
        Toggle(isOn: isOn) {
            HStack(spacing: 14) {
                Icon(icon).foregroundStyle(iconColor)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).type(.row)
                    if let subtitle { Text(subtitle).type(.meta, Tone.muted) }
                }
            }
        }
        .toggleStyle(PillToggleStyle())
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(minHeight: subtitle == nil ? 54 : 66)
    }
}

/// A line of small print under a group.
struct FootNote: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View { Text(text).type(.meta, Tone.muted).frame(maxWidth: .infinity, alignment: .leading) }
}

extension AppStore {
    /// Runs one change to a Mono and says how it went.
    func monoChange(_ done: String? = nil, _ action: @escaping (any MonosBackend) async throws -> Void) {
        guard canAnswerNow, let backend = monosBackend else { toast = "\(computer.name) cannot be changed from here now"; return }
        Task {
            do {
                try await action(backend)
                if let done { succeeded = done; toast = done }
            } catch {
                toast = error.localizedDescription
            }
        }
    }
}
