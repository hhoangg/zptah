import SwiftUI

/// S20: how busy the computer is. Read only.
struct HealthScreen: View {
    let store: AppStore
    @State private var health: ComputerHealth?
    @State private var failure: String?
    @State private var readAt: Date?

    var body: some View {
        let name = store.computer.name
        let updated = readAt.map { " · updated \(Format.ago($0, now: store.clock()).replacingOccurrences(of: "just now", with: "now"))" } ?? ""
        Page(title: "Computer health", subtitle: name + updated, action: (.refresh, "Read again", { Task { await read() } })) {
            if let health {
                figures(health, name: name)
            } else if let failure {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read it", message: failure).padding(.top, 80)
            } else {
                RowGroup(Array(0..<4), id: \.self) { _ in SkeletonRow() }
            }
        }
        .task { await read() }
    }

    private func read() async {
        guard let backend = store.computersBackend else { return }
        do {
            health = try await backend.health()
            readAt = store.clock()
            failure = nil
        } catch {
            health = nil
            failure = error.localizedDescription
        }
    }

    @ViewBuilder private func figures(_ health: ComputerHealth, name: String) -> some View {
        if let warning = health.warning(computer: name) {
            Banner(icon: .ram, title: warning.title, subtitle: warning.message, style: .warning).padding(.bottom, 14)
        }
        HStack(spacing: 9) {
            gauge("CPU", health.cpuPercent, note: health.cores.map { "\($0) cores" }, high: health.reasons.contains("cpu"))
            gauge("Memory", health.memoryPercent, note: memory(health), high: health.reasons.contains("memory"))
        }
        let rows = [
            health.load.isEmpty ? nil : (IconName.cpu, "Load", health.load.map { String(format: "%.1f", $0) }.joined(separator: " · ")),
            health.responseMs.map { (IconName.clock, "Response time", "\($0) ms") },
        ].compactMap { $0 }
        if !rows.isEmpty {
            RowGroup(rows, id: \.1) { row in ListRow(icon: row.0, title: row.1, value: row.2, trailing: .none) }.padding(.top, 14)
        }
        if !health.processes.isEmpty {
            SectionLabel(title: "Heavy processes of your sessions").padding(.top, 18)
            RowGroup(health.processes) { process in
                ListRow(icon: .cpu, title: process.title, subtitle: process.note, value: "\(ComputerHealth.gigabytes(process.bytes)) GB", valueColor: Tone.text, trailing: .none)
            }
        }
        Text("Stop a process from the computer. This phone only shows them.").type(.meta, Tone.muted).padding(.top, 18)
    }

    private func memory(_ health: ComputerHealth) -> String? {
        guard let used = health.usedBytes, let total = health.totalBytes else { return nil }
        return "\(ComputerHealth.gigabytes(used)) of \(ComputerHealth.gigabytes(total)) GB"
    }

    private func gauge(_ title: String, _ percent: Double?, note: String?, high: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title).type(.metaMedium, Tone.soft)
            Text(percent.map { "\(Int($0.rounded()))%" } ?? "–").type(.number, high ? Tone.warning : Tone.text).padding(.top, 2)
            Text(note ?? " ").type(.caption, Tone.muted).padding(.top, 2)
            GeometryReader { space in
                Capsule().fill(Tone.raised)
                    .overlay(alignment: .leading) {
                        Capsule().fill(high ? Tone.warning : Tone.success).frame(width: space.size.width * min(1, max(0, (percent ?? 0) / 100)))
                    }
            }
            .frame(height: 6)
            .padding(.top, 8)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, minHeight: 112, alignment: .topLeading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([title, percent.map { "\(Int($0.rounded())) percent" } ?? "no reading", note].compactMap { $0 }.joined(separator: ", "))
    }
}
