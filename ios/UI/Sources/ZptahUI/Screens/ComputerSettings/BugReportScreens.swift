import SwiftUI

/// S86: a report from the phone. Nothing is sent by itself: a Mono gets a draft, GitHub opens with the form filled in.
struct BugReportScreen: View {
    let store: AppStore

    var body: some View {
        @Bindable var state = store.computerSettings
        let mono = store.monos.first { $0.id == state.bugMono }
        Page(title: "Report a bug") {
            SectionLabel(title: "What went wrong")
            TextField("What you did, what you expected, what happened", text: $state.bugText, axis: .vertical)
                .lineLimit(5...10)
                .type(.body)
                .accessibilityLabel("What went wrong")
                .padding(.horizontal, 16).padding(.vertical, 14)
                .frame(minHeight: 128, alignment: .topLeading)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
            SettingsCard {
                SwitchRow(icon: .alert, title: "Include recent errors", subtitle: "Tokens, e-mails and paths removed", isOn: $state.bugIncludesErrors)
                RowDivider()
                SettingsAction(icon: .eye, title: "See what will be sent") { store.path.append(.computerSettings(.bugPreview)) }
            }
            .padding(.top, 16)
            SectionLabel(title: "Send it to").padding(.top, 18)
            SettingsCard {
                if let first = mono ?? store.monos.first {
                    SettingsAction(icon: .bot, title: first.name, subtitle: "Adds a draft to the chat, you send it", trailing: .check(mono != nil)) { state.bugMono = first.id }
                    RowDivider()
                }
                SettingsAction(icon: .external, title: "GitHub issue", subtitle: "Public, anyone can read it", trailing: .check(mono == nil)) { state.bugMono = nil }
            }
        } footer: {
            BugSendButton(store: store, variant: .primary)
        }
        .onAppear { if state.bugMono == nil, state.bugText.isEmpty { state.bugMono = store.monos.first?.id } }
    }
}

/// S222: the text exactly as it leaves.
struct BugPreviewScreen: View {
    let store: AppStore
    @State private var diagnostics: BugReport.Diagnostics?

    var body: some View {
        let state = store.computerSettings
        Page(title: "What will be sent", subtitle: "Report a bug") {
            if let diagnostics {
                let report = BugReport(what: state.bugText, diagnostics: diagnostics, includesErrors: state.bugIncludesErrors)
                Text(report.text).type(.code, Tone.soft).textSelection(.enabled)
                    .padding(.horizontal, 14).padding(.vertical, 12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                FootNote("Tokens, e-mail addresses and file paths are removed.").padding(.top, 14)
                if state.bugMono == nil {
                    Banner(icon: .warning, title: "GitHub is public", subtitle: "Check it for anything private first.", style: .warning).padding(.top, 16)
                }
            }
        } footer: {
            BugSendButton(store: store, variant: .secondary)
        }
        .task { diagnostics = await store.computerSettingsBackend?.diagnostics() }
    }
}

private struct BugSendButton: View {
    let store: AppStore
    let variant: PillButtonStyle.Variant
    @Environment(\.openURL) private var openURL

    var body: some View {
        let state = store.computerSettings
        let mono = store.monos.first { $0.id == state.bugMono }
        WideButton(label: mono.map { "Add to \($0.name)'s chat" } ?? "Open GitHub issue", icon: mono == nil ? .external : nil, variant: variant,
                   disabled: state.bugText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) {
            Task {
                guard let backend = store.computerSettingsBackend else { return }
                let report = BugReport(what: state.bugText, diagnostics: await backend.diagnostics(), includesErrors: state.bugIncludesErrors)
                if let mono {
                    store.drafts[mono.chat] = report.text
                    store.path = []
                    store.open(mono.chat)
                } else if let url = report.issueURL {
                    openURL(url)
                }
            }
        }
        .padding(.horizontal, Metric.margin).padding(.bottom, variant == .primary ? 0 : 10)
    }
}
