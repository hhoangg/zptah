import SwiftUI

/// S162 Turn metrics.
struct MetricsSheet: View {
    let metrics: TurnMetrics
    let onDone: () -> Void

    private struct Line: Hashable { let icon: IconName; let title: String; let value: String }

    var body: some View {
        SheetScaffold(title: "Turn metrics", onDone: onDone) {
            VStack(alignment: .leading, spacing: 12) {
                if let at = metrics.finishedAt {
                    Text("Finished at \(at.formatted(.dateTime.hour(.defaultDigits(amPM: .omitted)).minute()))").type(.meta, Tone.muted)
                }
                group([
                    metrics.durationMs.map { Line(icon: .clock, title: "Duration", value: Format.elapsed(milliseconds: $0)) },
                    metrics.outputSpeed.map { Line(icon: .bolt, title: "Output speed", value: "\($0) tok/s") },
                    metrics.cacheHitPercent.map { Line(icon: .layers, title: "Cache hit", value: "\(Int($0.rounded()))%") },
                ])
                group([
                    metrics.inputTokens.map { Line(icon: .arrowDown, title: "Input", value: Format.grouped($0)) },
                    metrics.outputTokens.map { Line(icon: .arrowUp, title: "Output", value: Format.grouped($0)) },
                    metrics.cacheReadTokens.map { Line(icon: .download, title: "Cache read", value: Format.grouped($0)) },
                    metrics.cacheWriteTokens.flatMap { $0 > 0 ? Line(icon: .upload, title: "Cache write", value: Format.grouped($0)) : nil },
                ])
            }
        }
    }

    @ViewBuilder private func group(_ lines: [Line?]) -> some View {
        let shown = lines.compactMap { $0 }
        if !shown.isEmpty {
            RowGroup(shown, id: \.self, fill: Tone.raised) { line in ListRow(icon: line.icon, title: line.title, value: line.value, trailing: .none) }
        }
    }
}

/// S160 Open a link.
struct LinkSheet: View {
    let url: URL
    let onDone: () -> Void
    let onCopied: () -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Icon(.external, size: 28)
                    .frame(width: 64, height: 64)
                    .background(Tone.raised, in: Circle())
                    .padding(.top, 18)
                Text("Open this link?").type(.title).padding(.top, 16).accessibilityAddTraits(.isHeader)
                Text("It opens in your browser, outside zptah.").type(.body, Tone.soft).padding(.top, 10).multilineTextAlignment(.center)
                VStack(spacing: 0) {
                    ListRow(icon: .globe, title: url.host() ?? url.absoluteString, subtitle: Self.shown(url), trailing: .none)
                    if url.scheme?.lowercased() == "http" {
                        Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset)
                        ListRow(icon: .warning, title: "Not encrypted", subtitle: "This address starts with http", iconColor: Tone.warning, trailing: .none)
                    }
                }
                .background(Tone.raised, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                .padding(.top, 20)
                Button { UIApplication.shared.open(url); onDone() } label: { HStack(spacing: 8) { Icon(.external, size: 18); Text("Open link") } }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .padding(.top, 16)
                Button { UIPasteboard.general.string = url.absoluteString; onDone(); onCopied() } label: { HStack(spacing: 8) { Icon(.copy, size: 18); Text("Copy link") } }
                    .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                    .padding(.top, 10)
            }
            .padding(.horizontal, Metric.margin)
            .padding(.bottom, 8)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    /// The address as read, without the scheme; a very long one keeps its start, where the site is.
    static func shown(_ url: URL) -> String {
        var text = url.absoluteString
        if let range = text.range(of: "://") { text = String(text[range.upperBound...]) }
        return text.count > 120 ? String(text.prefix(120)) + "…" : text
    }
}

/// The whole of an error the computer sent.
struct FailureSheet: View {
    let failure: Failure
    let onDone: () -> Void

    var body: some View {
        SheetScaffold(title: failure.title, onDone: onDone) {
            Text(failure.message).type(.body, Tone.soft).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// What a sheet of the chat shows, and how tall the design draws it.
struct ChatSheetView: View {
    let store: AppStore
    let chat: ChatStore
    let sheet: ChatSheet
    let close: () -> Void

    var body: some View {
        switch sheet {
        case .metrics(let turn): MetricsSheet(metrics: turn, onDone: close)
        case .link(let url): LinkSheet(url: url, onDone: close, onCopied: { store.toast = "Link copied" })
        case .failure(let failure): FailureSheet(failure: failure, onDone: close)
        case .actions: EmptyView()
        case .alwaysAllow(let request):
            AlwaysAllowSheet(request: request) {
                close()
                Task { await store.answer(request, with: .allowForSession) }
            } onOnce: {
                close()
                Task { await store.answer(request, with: .allowOnce) }
            }
        case .commands: CommandsSheet(store: store, chat: chat, close: close)
        case .context: ContextSheet(store: store, chat: chat, close: close)
        case .model: ModelSheet(store: store, chat: chat, close: close)
        case .wake(let request):
            WakeSheet(request: request) {
                close()
                wake(request)
            } cancel: { close() }
        }
    }

    static func height(_ sheet: ChatSheet) -> CGFloat {
        switch sheet {
        case .metrics: 560
        case .link: 500
        case .commands: 716
        case .context: 560
        case .model: 772
        case .wake: 520
        case .alwaysAllow: 700
        default: 420
        }
    }

    /// The user agreed to start the instance.
    private func wake(_ request: WakeRequest) {
        switch request.action {
        case .send(let text, let attachments):
            guard let backend = store.backend else { return }
            Task {
                let sent = await chat.deliver(text, attachments, wake: true, with: backend, computer: store.computer.name) {
                    if ChatStore.message(chat.draft, replyingTo: chat.replyTo) == text { chat.draft = "" }
                    chat.replyTo = nil
                    if chat.unsent?.text == text { chat.unsent = nil }
                    chat.attachments.removeAll { file in attachments.contains { $0.id == file.id } }
                }
                // The instance was asked to start: its old state is not repeated until the computer reports again.
                if sent != false {
                    chat.wakeSent = sent == true
                    store.cloudRequested(.resume, in: chat)
                }
            }
        case .resume(let atReset):
            guard let composer = store.composer else { return }
            Task {
                await chat.run {
                    try await composer.resumeUsage(chat, atReset: atReset, enabled: true, wake: true)
                    store.cloudRequested(.resume, in: chat)
                }
            }
        }
    }
}
