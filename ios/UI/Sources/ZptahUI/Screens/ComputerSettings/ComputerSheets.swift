import SwiftUI

extension View {
    /// The questions of the computer settings pages. Each says what happens before anything does.
    func computerSheets(_ store: AppStore) -> some View {
        bottomSheet(item: Binding(get: { store.computerSettings.sheet }, set: { store.computerSettings.sheet = $0 }), height: ComputerSheetView.height) {
            ComputerSheetView(store: store, sheet: $0)
        }
    }
}

struct ComputerSheetView: View {
    let store: AppStore
    let sheet: ComputerSheet

    private var state: ComputerSettingsState { store.computerSettings }
    private var name: String { store.computer.name }
    private var passkey: Bool { store.computerSettingsBackend?.canUsePasskeyForDevices == true }
    private func close() { state.sheet = nil }

    static func height(_ sheet: ComputerSheet) -> CGFloat {
        switch sheet {
        case .update(let running): 417 + CGFloat(min(running.count, 3)) * 68
        case .revoke: 492
        case .confirm: 553
        case .forget: 553
        case .lower: 440
        }
    }

    var body: some View {
        switch sheet {
        case .update(let running):
            let message = "The app restarts and this phone reconnects on its own." + (running.isEmpty ? "" : " Restarting interrupts these running sessions:")
            ConfirmSheet(icon: .download, color: Tone.accent, fill: Tone.accentFill, title: "Update and restart \(name)?", message: message, messageAlignment: .leading) {
                if !running.isEmpty {
                    RowGroup(running, id: \.id, fill: Tone.raised) { session in
                        HStack(spacing: 12) {
                            Spinner().foregroundStyle(Tone.accent).frame(width: 34, height: 34).background(Tone.raised, in: Circle())
                            VStack(alignment: .leading, spacing: 1) {
                                Text(session.title).type(.row).lineLimit(1)
                                if !session.note.isEmpty { Text(session.note).type(.meta, Tone.muted).lineLimit(1) }
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            VStack(alignment: .trailing, spacing: 2) {
                                Text("Working").type(.metaMedium, Tone.accent)
                                Text(session.age).type(.caption, Tone.muted)
                            }
                        }
                        .padding(.horizontal, 14).frame(minHeight: 68)
                        .accessibilityElement(children: .combine)
                    }
                    .padding(.top, 16)
                }
            } buttons: {
                button("Update and restart", .primary) { update(shown: !running.isEmpty) }
                button("Later", .secondary, action: close)
            }
        case .revoke(let device):
            question(device.form == .phone ? .phone : .laptop, Tone.danger, Tone.dangerFill, "Revoke \(device.name)?",
                     "It can no longer reach \(name). It can ask again only after you forget it.", fact: ("Fingerprint", device.fingerprint)) {
                button("Revoke with passkey", .destructive, icon: .fingerprint) { store.computerChange("Access revoked") { try await $0.revoke(device: device) } }
                button("Keep its access", .secondary, action: close)
            }
        case .confirm(let device):
            question(.device, Tone.accent, Tone.accentFill, "Confirm \(device.name)?",
                     "It gets read only access to the same projects as this phone.", fact: ("Fingerprint there", device.fingerprint)) {
                button("Confirm with passkey", .primary, icon: .fingerprint) { store.computerChange("Confirmed") { try await $0.confirm(device: device) } }
                button("Deny", .destructive) { store.computerChange("Denied") { try await $0.deny(device: device) } }
                button("Decide later", .ghost, action: close)
            }
        case .lower:
            question(.lock, Tone.warning, Tone.warningFill, "Lower to read only?",
                     "Once \(name) applies it, this phone can only look. Only the computer can give Control back.", fact: nil) {
                button("Lower to read only", .destructive) { store.computerChange {
                        try await $0.lowerToReadOnly()
                        store.toast = "Read only requested"
                    } }
                button("Keep Control", .secondary, action: close)
            }
        case .forget:
            ConfirmSheet(icon: .computerOff, color: Tone.danger, fill: Tone.dangerFill, title: "Forget \(name) here?",
                         message: "\(name) and this phone forget each other. You can pair again later.") {
                EmptyView()
            } buttons: {
                button("Forget on this phone", .destructive) { store.computerChange { try await $0.forgetComputer(); store.path = [] } }
                if passkey {
                    button("Revoke from account", .destructive, icon: .fingerprint) { store.computerChange { try await $0.revokeComputer(); store.path = [] } }
                }
                button("Cancel", .secondary, action: close)
                if passkey {
                    Text("Revoke removes it for every device. If it is offline, it may keep listing this phone.")
                        .type(.meta, Tone.muted).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    /// The command goes once per tap: a second one while it runs does nothing.
    private func update(shown: Bool) {
        store.computerChange { backend in
            switch try await backend.update(confirmed: shown) {
            case .updating: state.updating = true
            case .upToDate: store.toast = "\(name) is up to date"
            case .needsConfirmation(let running):
                // Something started since the sheet opened: ask again with it on the list.
                Task { @MainActor in state.sheet = .update(running) }
            }
        }
    }

    private func question<Buttons: View>(_ icon: IconName, _ color: Color, _ fill: Color, _ title: String, _ message: String, fact: (String, String)?, @ViewBuilder buttons: () -> Buttons) -> some View {
        ConfirmSheet(icon: icon, color: color, fill: fill, title: title, message: message, extra: {
            if let fact {
                ListRow(icon: .fingerprint, title: fact.0, value: fact.1, trailing: .none).modifier(Grouped(fill: Tone.raised)).padding(.top, 20)
            }
        }, buttons: buttons)
    }

    private func button(_ label: String, _ variant: PillButtonStyle.Variant, icon: IconName? = nil, action: @escaping () -> Void) -> some View {
        WideButton(label: label, icon: icon, variant: variant, disabled: state.busy, action: action)
    }
}
