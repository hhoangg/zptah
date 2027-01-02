import SwiftUI

/// Hex in groups of four, as the computer shows it.
func grouped(_ hex: String) -> String {
    stride(from: 0, to: hex.count, by: 4).map { start in
        let from = hex.index(hex.startIndex, offsetBy: start)
        return String(hex[from..<(hex.index(from, offsetBy: 4, limitedBy: hex.endIndex) ?? hex.endIndex)])
    }.joined(separator: " ")
}

/// A fingerprint or a code to compare, large and monospaced. A full fingerprint wraps at four groups a line.
struct FingerprintWell: View {
    var label: String?
    let hex: String

    var body: some View {
        let groups = grouped(hex).split(separator: " ").map(String.init)
        let long = groups.count > 4
        VStack(spacing: 4) {
            if let label { Text(label).type(.meta, Tone.muted) }
            VStack(spacing: 2) {
                ForEach(Array(stride(from: 0, to: groups.count, by: 4)), id: \.self) { start in
                    Text(groups[start..<min(start + 4, groups.count)].joined(separator: " "))
                        .font(.system(size: long ? 18 : 26, weight: .medium, design: .monospaced))
                        .lineLimit(1)
                        .minimumScaleFactor(0.6)
                }
            }
            .frame(minHeight: 34)
        }
        .padding(.vertical, label == nil ? 15 : 8)
        .padding(.horizontal, 12)
        .frame(maxWidth: .infinity)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

/// The steps of getting a computer connected.
struct ConnectSteps: View {
    enum State { case done, running, waiting, pending }
    struct Step: Hashable {
        let state: State
        let title: String
        var note: String?
    }

    let steps: [Step]

    var body: some View {
        RowGroup(steps, id: \.self) { step in
            HStack(spacing: 14) {
                Group {
                    switch step.state {
                    case .done: Icon(.success).foregroundStyle(Tone.success)
                    case .running: Spinner(size: 22).foregroundStyle(Tone.accent)
                    case .waiting: Icon(.alert).foregroundStyle(Tone.warning)
                    case .pending: Icon(.circle).foregroundStyle(Tone.faint)
                    }
                }
                .frame(width: 22, height: 22)
                VStack(alignment: .leading, spacing: 0) {
                    Text(step.title).type(.row, step.state == .pending ? Tone.muted : Tone.text)
                    if let note = step.note { Text(note).type(.caption, Tone.muted) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 52)
            .accessibilityElement(children: .combine)
        }
    }
}

/// "Tick this before the button works."
struct TickRow: View {
    let title: String
    let note: String
    @Binding var on: Bool

    var body: some View {
        Button { on.toggle() } label: {
            HStack(spacing: 12) {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(on ? Tone.text : .clear)
                    .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(on ? Tone.text : Tone.faint, lineWidth: 1.5))
                    .overlay { if on { Icon(.check, size: 16).foregroundStyle(Tone.inverse) } }
                    .frame(width: 20, height: 20)
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).type(.row)
                    Text(note).type(.meta, Tone.muted)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 4)
            .frame(minHeight: 50)
            .background(on ? Tone.raised : .clear, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(on ? Tone.muted : Tone.border, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
