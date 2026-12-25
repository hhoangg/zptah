import SwiftUI

/// The sheets of part 3.6: actions on a Mono (S165), reset (S52), Full access (S51) and a task (S47).
public enum MonoSheet: Hashable, Identifiable, Sendable {
    case actions(MonoSummary)
    case reset(MonoSummary)
    case fullAccess(MonoSummary)
    case task(mono: String, id: String)

    public var id: Self { self }

    var height: CGFloat {
        switch self {
        case .actions: 520
        case .reset: 500
        case .fullAccess: 520
        case .task: 566
        }
    }
}

struct MonoSheetView: View {
    let store: AppStore
    let sheet: MonoSheet

    var body: some View {
        switch sheet {
        case .actions(let mono): MonoActionsSheet(store: store, mono: mono)
        case .reset(let mono): ResetMonoSheet(store: store, mono: mono)
        case .fullAccess(let mono): FullAccessSheet(store: store, mono: mono)
        case .task(let mono, let id): MonoTaskSheet(store: store, mono: mono, id: id)
        }
    }
}

private struct MonoActionsSheet: View {
    let store: AppStore
    let mono: MonoSummary

    var body: some View {
        let unread = if case .unread = mono.activity { true } else { false }
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 12) {
                    PixelMono(mono.look, size: 40)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(mono.name).type(.headline).lineLimit(1).accessibilityAddTraits(.isHeader)
                        Text(mono.line).type(.meta, Tone.muted).lineLimit(1)
                    }
                }
                .padding(.horizontal, 4)
                .padding(.top, 16)
                Card {
                    button(unread ? "Mark as read" : "Mark as unread", unread ? .success : .circle) {
                        if unread { store.markRead(mono.chat) } else { store.markUnread(mono.chat) }
                        store.monoSheet = nil
                    }
                    RowDivider()
                    button("View details", .info) {
                        store.monoSheet = nil
                        store.path.append(.monos(.details(mono: mono.id)))
                    }
                    RowDivider()
                    button("Hide", .eyeOff, "Only on this phone") {
                        store.setHidden(true, mono: mono.id)
                        store.monoSheet = nil
                    }
                }
                if store.monosBackend?.offersReset == true, store.canAnswerNow {
                    Card {
                        Button { store.monoSheet = .reset(mono) } label: { ListRow(icon: .undo, title: "Reset conversation", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                            .buttonStyle(RowButtonStyle())
                    }
                }
                FootNote("Delete a Mono on the computer.")
            }
            .padding(.horizontal, Metric.margin)
            .padding(.bottom, 8)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    private func button(_ title: String, _ icon: IconName, _ subtitle: String? = nil, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { ListRow(icon: icon, title: title, subtitle: subtitle, trailing: .none) }.buttonStyle(RowButtonStyle())
    }
}

/// S52. Resetting takes a passkey: without one the sheet says where to do it.
private struct ResetMonoSheet: View {
    let store: AppStore
    let mono: MonoSummary
    @State private var files = false
    @State private var filesLabel: String?

    var body: some View {
        let passkey = store.monosBackend?.canUsePasskey == true
        ConfirmSheet(
            icon: .trash, color: Tone.danger, fill: Tone.dangerFill, title: "Reset \(mono.name)'s conversation?",
            message: "All messages in this chat are deleted and any reply in progress stops. This can't be undone. Its soul, memory and habits are kept.",
            messageAlignment: .leading
        ) {
            if passkey, filesLabel != nil {
                Card { SwitchRow(icon: .file, title: "Also delete the session files", subtitle: "On \(store.computer.name)", isOn: $files) }.padding(.top, 14)
            }
            if !passkey {
                Text("Resetting needs your passkey, which this app cannot use yet. Reset it on \(store.computer.name).").type(.meta, Tone.warning)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 12)
            }
        } buttons: {
            if passkey {
                Button("Reset conversation") {
                    let id = mono.id, files = files
                    store.monoChange("Conversation reset") { backend in try await backend.reset(mono: id, deleteFiles: files) }
                    store.monoSheet = nil
                }
                .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                .disabled(!store.canAnswerNow)
            }
            Button(passkey ? "Cancel" : "Close") { store.monoSheet = nil }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
        .task { filesLabel = try? await store.monosBackend?.details(of: mono.id).resetFilesLabel }
    }
}

/// S51. Full access takes a passkey: without one the sheet says where to do it.
private struct FullAccessSheet: View {
    let store: AppStore
    let mono: MonoSummary

    var body: some View {
        let passkey = store.monosBackend?.canUsePasskey == true
        ConfirmSheet(
            icon: .warning, color: Tone.warning, fill: Tone.warningFill, title: "Turn on Full access?",
            message: "\(mono.name) and the sessions it runs will act without asking first: any command, any file change, and the network.",
            messageAlignment: .leading
        ) {
            Text("Something harmful in a page it reads could make it do damage. Turn this on only for a Mono you trust. Payments still ask.")
                .type(.labelRegular, Tone.muted).frame(maxWidth: .infinity, alignment: .leading).padding(.top, 10)
            if !passkey {
                Text("This needs your passkey, which this app cannot use yet. Turn it on at \(store.computer.name).").type(.meta, Tone.warning)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 12)
            }
        } buttons: {
            if passkey {
                Button {
                    let id = mono.id
                    store.monoChange("Full access is on") { backend in try await backend.turnOnFullAccess(mono: id) }
                    store.monoSheet = nil
                } label: { Label { Text("Turn on Full access") } icon: { Icon(.fingerprint, size: 18) } }
                    .buttonStyle(PillButtonStyle(variant: .warning, height: 50))
                    .disabled(!store.canAnswerNow)
            }
            Button(passkey ? "Cancel" : "Close") { store.monoSheet = nil }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
    }
}
