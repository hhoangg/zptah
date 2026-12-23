import SwiftUI

/// S48: what a Mono changed, why, and who approved it.
struct MonoLogScreen: View {
    let store: AppStore
    let mono: String
    @State private var page: MonoLogPage?
    @State private var kind: String?
    @State private var outcome: String?
    @State private var failure: String?
    @State private var loadingOlder = false

    var body: some View {
        let name = store.mono(mono)?.name ?? "Mono"
        Page(title: "Action log", subtitle: "\(name) · last 180 days") {
            HStack(spacing: 8) {
                chip("All actions", page?.classes ?? [], $kind)
                chip("All outcomes", page?.outcomes ?? [], $outcome)
            }
            if let failure {
                Banner(icon: .warning, title: "Could not load", subtitle: failure, style: .danger).padding(.top, 14)
            } else if let page {
                if page.entries.isEmpty { FootNote("Nothing in the log.").padding(.top, 16) }
                ForEach(Array(page.entries.enumerated()), id: \.element.id) { index, entry in
                    if index == 0 || page.entries[index - 1].day != entry.day {
                        SectionLabel(title: entry.day).padding(.top, 14).padding(.bottom, -10)
                    }
                    card(entry).padding(.top, 10)
                }
                if page.more {
                    Button("Show older") { older() }.buttonStyle(PillButtonStyle(variant: .ghost)).disabled(loadingOlder).padding(.top, 8)
                }
            } else {
                HStack(spacing: 8) { Spinner(); Text("Asking \(store.computer.name)…").type(.meta, Tone.muted) }.frame(maxWidth: .infinity, minHeight: 60)
            }
        }
        .task(id: [kind, outcome]) {
            guard let backend = store.monosBackend else { return }
            failure = nil
            do {
                let loaded = try await backend.log(of: mono, kind: kind, outcome: outcome, before: nil)
                if !Task.isCancelled { page = loaded }
            } catch {
                if !Task.isCancelled { failure = error.localizedDescription }
            }
        }
    }

    private func chip(_ all: String, _ choices: [MonoLogChoice], _ selected: Binding<String?>) -> some View {
        Menu {
            Button(all) { selected.wrappedValue = nil }
            ForEach(choices) { choice in Button(choice.label) { selected.wrappedValue = choice.id } }
        } label: {
            HStack(spacing: 6) {
                Text(choices.first { $0.id == selected.wrappedValue }?.label ?? all).type(.label).lineLimit(1)
                Icon(.chevronDown, size: 14)
            }
            .foregroundStyle(Tone.text)
            .padding(.horizontal, 14)
            .frame(minHeight: 36)
            .background(Tone.surface, in: Capsule())
        }
    }

    private func card(_ entry: MonoLogEntry) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text(entry.what).type(.label).frame(maxWidth: .infinity, alignment: .leading)
                StatusPill(text: entry.outcome, style: entry.tone == .done ? .success : entry.tone == .bad ? .danger : .neutral)
            }
            if let why = entry.why { Text("Why: \(why)").type(.meta, Tone.soft) }
            Text(entry.meta).type(.caption, Tone.muted)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func older() {
        guard let backend = store.monosBackend, let last = page?.entries.last?.id, !loadingOlder else { return }
        loadingOlder = true
        let asked = (kind, outcome)
        Task {
            defer { loadingOlder = false }
            do {
                let next = try await backend.log(of: mono, kind: asked.0, outcome: asked.1, before: last)
                guard asked == (kind, outcome) else { return }
                page?.entries += next.entries
                page?.more = next.more
            } catch {
                store.toast = error.localizedDescription
            }
        }
    }
}
