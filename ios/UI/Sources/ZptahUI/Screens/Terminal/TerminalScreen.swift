import SwiftUI
import UIKit

/// S72 and S89: one shell. Its text is drawn as plain text, covered in the app switcher and never kept.
struct TerminalScreen: View {
    let store: AppStore
    let id: String
    @State private var typing = false
    @State private var control = false
    @State private var alt = false

    static var lostKeys: Banner {
        Banner(icon: .wifiOff, title: "The connection dropped", subtitle: "The last keys may not have arrived.", style: .warning)
    }

    var body: some View {
        let state = store.terminal
        if let terminal = state.terminals.first(where: { $0.id == id }) {
            if terminal.status == .ended {
                ended(terminal)
            } else {
                shell(terminal)
            }
        } else {
            Page(title: "Terminal", subtitle: store.computer.name) {
                EmptyState(icon: .terminal, title: "This terminal is closed", message: "Nothing of it is kept.").padding(.top, 80)
            }
        }
    }

    private func shell(_ terminal: TerminalInfo) -> some View {
        let writes = store.canTypeInTerminal && terminal.status == .connected
        return VStack(spacing: 0) {
            ScrollViewReader { scroll in
                ScrollView {
                    let lines = store.terminal.buffers[id]?.lines ?? [[]]
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(lines.indices, id: \.self) { at in
                            line(lines[at], cursor: writes && at == lines.count - 1).id(at)
                        }
                    }
                    .padding(14)
                    .padding(.top, 6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .onChange(of: store.terminal.buffers[id]) { _, buffer in scroll.scrollTo((buffer?.lines.count ?? 1) - 1, anchor: .bottom) }
            }
            .contentShape(Rectangle())
            .onTapGesture { if writes { typing = true } }
            .contextMenu {
                Button("Copy") { copy() }
                if writes { Button("Paste") { paste() } }
                Button("Close terminal", role: .destructive) { store.terminal.closing = id }
            }
            if terminal.status == .reconnecting {
                Self.lostKeys.padding(.horizontal, Metric.margin).padding(.vertical, 8).background(Tone.background)
            } else if !store.canTypeInTerminal {
                FootNote("This phone can only read. Nothing you type is sent.").padding(.horizontal, Metric.margin).padding(.vertical, 12)
                    .background(Tone.background)
            } else {
                keys
            }
        }
        .background(Tone.inverse)
        .background(KeyInput(active: $typing) { send($0) }.frame(width: 0, height: 0))
        .safeAreaInset(edge: .top, spacing: 0) {
            PageHeader(title: terminal.project, subtitle: "Terminal \(terminal.number) · \(store.computer.name)",
                       action: (.add, "New terminal", { store.path.append(.terminal(.open(project: terminal.project))) }), back: nil)
                .background(Tone.background)
        }
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack(true)
        .terminalCloseSheet(store)
        .coversWhenInactive { true }
        .onAppear { typing = writes }
        .onChange(of: writes) { _, writes in if !writes { typing = false } }
        .alert("Paste several lines?", isPresented: Binding(get: { store.terminal.pasting != nil }, set: { if !$0 { store.terminal.pasting = nil } }),
               presenting: store.terminal.pasting) { text in
            Button("Paste and run") { store.typeInTerminal(text.replacingOccurrences(of: "\n", with: "\r"), id) }
            Button("Cancel", role: .cancel) {}
        } message: { text in
            Text("\(text.split(separator: "\n", omittingEmptySubsequences: false).count) lines. Each line runs in the shell as soon as it arrives.")
        }
        .onDisappear { typing = false }
    }

    private func line(_ cells: [TerminalBuffer.Cell], cursor: Bool) -> some View {
        var text = Text(verbatim: "")
        var start = 0
        while start < cells.count {
            var end = start + 1
            while end < cells.count, cells[end].ink == cells[start].ink { end += 1 }
            // `verbatim`: nothing the shell printed is read as Markdown, so nothing becomes a link.
            text = text + Text(verbatim: String(cells[start..<end].map(\.character))).foregroundColor(color(cells[start].ink))
            start = end
        }
        if cursor { text = text + Text(verbatim: "\u{2588}").foregroundColor(Tone.text) }
        if cells.isEmpty, !cursor { text = Text(verbatim: " ") }
        return text.type(.code).frame(maxWidth: .infinity, minHeight: 22, alignment: .leading)
    }

    private func color(_ ink: TerminalBuffer.Ink) -> Color {
        switch ink {
        case .plain, .white: Tone.text
        case .black, .dim: Tone.muted
        case .red: Tone.danger
        case .green, .cyan: Tone.success
        case .yellow: Tone.warning
        case .blue, .magenta: Tone.accent
        }
    }

    private var keys: some View {
        HStack(spacing: 4.4) {
            key("esc") { send("\u{1B}") }
            key("tab") { send("\t") }
            key("ctrl", on: control) { control.toggle() }
            key("alt", on: alt) { alt.toggle() }
            key("←", label: "Left") { send("\u{1B}[D") }
            key("↑", label: "Up") { send("\u{1B}[A") }
            key("↓", label: "Down") { send("\u{1B}[B") }
            key("→", label: "Right") { send("\u{1B}[C") }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Tone.background)
    }

    private func key(_ title: String, label: String? = nil, on: Bool = false, run: @escaping () -> Void) -> some View {
        Button(action: run) {
            Text(title).type(.label, on ? Tone.inverse : Tone.text)
                .dynamicTypeSize(...DynamicTypeSize.large)
                .frame(maxWidth: .infinity, minHeight: 44)
                .background(on ? Tone.inverseSurface : Tone.surface, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(label ?? title)
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func send(_ keys: String) {
        // Not while it reconnects: the hidden keyboard may still hand over a key.
        guard store.canTypeInTerminal, store.terminal.isLive(id) else { return }
        var keys = keys
        // Held for one key, as on a keyboard.
        if control, let first = keys.unicodeScalars.first, keys.count == 1, (0x40...0x7F).contains(first.value) {
            keys = String(UnicodeScalar(UInt8(first.value & 0x1F)))
            control = false
        }
        if alt, keys.count == 1 { keys = "\u{1B}" + keys; alt = false }
        store.typeInTerminal(keys, id)
    }

    /// Only a tap on Copy writes the clipboard, on this phone alone.
    private func copy() {
        guard let text = store.terminal.buffers[id]?.text else { return }
        UIPasteboard.general.setItems([["public.utf8-plain-text": text]], options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(600)])
        store.toast = "Copied"
    }

    private func paste() {
        if let text = UIPasteboard.general.string { store.pasteInTerminal(text, id) }
    }

    private func ended(_ terminal: TerminalInfo) -> some View {
        Page(title: "Terminal", subtitle: store.computer.name) {
            EmptyState(icon: .terminal, iconColor: Tone.muted, title: "The session ended", message: terminal.reason, spacing: 10, width: 200).padding(.top, 43)
            WideButton(label: "New terminal", icon: .fingerprint) {
                let project = terminal.project
                store.terminal.remove(id)
                store.path.removeLast()
                store.path.append(.terminal(.open(project: project)))
            }
            .padding(.top, 28)
            SectionLabel(title: "If the terminal is off for this phone").padding(.top, 22)
            SettingsCard {
                ListRow(icon: .phone, title: "Give this phone Control", subtitle: "Read-only devices cannot open one", trailing: .none)
                RowDivider()
                ListRow(icon: .computer, title: "Turn on Allow web terminal", subtitle: "In zptah on \(store.computer.name), Web app", trailing: .none)
            }
            FootNote("A terminal closes on its own after 15 minutes without input, and after 8 hours at most.").padding(.top, 18)
        }
    }
}

/// The keyboard without a text field: each key goes on at once, and nothing of it is kept or corrected.
private struct KeyInput: UIViewRepresentable {
    @Binding var active: Bool
    let type: (String) -> Void

    func makeUIView(context: Context) -> Keys { Keys() }

    func updateUIView(_ view: Keys, context: Context) {
        view.type = type
        let wanted = active
        DispatchQueue.main.async {
            if wanted, !view.isFirstResponder { view.becomeFirstResponder() }
            if !wanted, view.isFirstResponder { view.resignFirstResponder() }
        }
    }

    final class Keys: UIView, UIKeyInput {
        var type: (String) -> Void = { _ in }
        var autocorrectionType: UITextAutocorrectionType = .no
        var autocapitalizationType: UITextAutocapitalizationType = .none
        var spellCheckingType: UITextSpellCheckingType = .no
        var smartQuotesType: UITextSmartQuotesType = .no
        var smartDashesType: UITextSmartDashesType = .no
        var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
        var keyboardType: UIKeyboardType = .asciiCapable
        var keyboardAppearance: UIKeyboardAppearance = .dark
        override var canBecomeFirstResponder: Bool { true }
        var hasText: Bool { true }
        func insertText(_ text: String) { type(text == "\n" ? "\r" : text) }
        func deleteBackward() { type("\u{7F}") }
    }
}
