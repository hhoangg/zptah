import SwiftUI

/// S82: the accounts of the computer and their limits. Signing in happens on the computer.
struct UsageScreen: View {
    let store: AppStore
    @State private var accounts: [UsageAccount]?
    @State private var failure: String?
    @State private var reading = false

    var body: some View {
        let updated = accounts?.compactMap { $0.stale ? nil : $0.updatedAt }.max()
        Page(title: "Accounts and usage", subtitle: updated.map { "Updated \(Format.ago($0, now: store.clock()))" } ?? store.computer.name,
             action: (.refresh, "Read again", { Task { await read(refresh: true) } })) {
            if let accounts {
                if accounts.isEmpty {
                    EmptyState(icon: .account, title: "No accounts", message: "Add or sign in to accounts on the computer.").padding(.top, 80)
                } else {
                    let providers = accounts.map(\.provider).reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
                    ForEach(providers, id: \.self) { provider in
                        SectionLabel(title: provider).padding(.top, provider == providers.first ? 0 : 12)
                        VStack(spacing: 12) {
                            ForEach(accounts.filter { $0.provider == provider }) { card($0) }
                        }
                    }
                    FootNote("Add or sign in to accounts on the computer.").padding(.top, 12)
                }
            } else if let failure {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read it", message: failure).padding(.top, 80)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
        }
        .task { await read(refresh: false) }
    }

    private func card(_ account: UsageAccount) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(account.name).type(.headline).lineLimit(1)
                    if let note = note(account) { Text(note).type(.meta, Tone.muted) }
                }
                Spacer(minLength: 0)
                if account.almostFull {
                    StatusPill(text: "Almost full", style: .danger)
                } else if account.inUse {
                    StatusPill(text: "In use", style: .success)
                }
            }
            if account.meters.isEmpty {
                Text(account.problem ?? "No reading yet").type(.meta, Tone.muted).padding(.top, 12)
            }
            ForEach(account.meters, id: \.title) { meter in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(meter.title).type(.meta, Tone.soft)
                    Spacer(minLength: 0)
                    Text(meter.reset.isEmpty ? "\(meter.percent)%" : "\(meter.percent)% · \(meter.reset)").type(.meta, Tone.muted)
                }
                .padding(.top, meter == account.meters.first ? 11 : 15)
                GeometryReader { space in
                    Capsule().fill(Tone.raised)
                        .overlay(alignment: .leading) {
                            Capsule().fill(meter.percent >= 90 ? Tone.danger : meter.percent >= 80 ? Tone.warning : Tone.accent)
                                .frame(width: space.size.width * CGFloat(meter.percent) / 100)
                        }
                }
                .frame(height: 6)
                .padding(.top, 5)
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func note(_ account: UsageAccount) -> String? {
        if account.stale { return account.updatedAt.map { "Last known usage, \(Format.longAgo($0, now: store.clock()))" } ?? "Last known usage" }
        if account.isDefault { return "Default account" }
        return account.updatedAt.map { "Updated \(Format.ago($0, now: store.clock()))" }
    }

    private func read(refresh: Bool) async {
        guard !reading, let backend = store.computerSettingsBackend else { return }
        reading = true
        defer { reading = false }
        do {
            accounts = try await backend.usageAccounts(refresh: refresh && store.computer.canControl)
            failure = nil
        } catch {
            // What is on screen stays through a failed read.
            failure = error.localizedDescription
            if accounts != nil { store.toast = error.localizedDescription }
        }
    }
}
