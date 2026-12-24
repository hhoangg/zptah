import SwiftUI

/// The pages of part 3.2 that open on top of the tabs. The rest of the part comes before there is a computer, or
/// stands in its place, and takes values instead of the store.
public enum PairingRoute: Hashable, Sendable {
    case pair
    case selection
}

struct PairingDestination: View {
    let store: AppStore
    let route: PairingRoute

    var body: some View {
        switch route {
        case .pair: PairPage(store: store)
        case .selection: SelectionSettingsScreen(store: store)
        }
    }
}

/// Only a backend that can pair leads here, and only the sample one can.
private struct PairPage: View {
    let store: AppStore
    @State private var code = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScanScreen(code: $code, back: { dismiss() }, done: { store.toast = "Sample: pair \(code)" }) { Color.clear }
            .swipeToGoBack()
    }
}

/// S137: asking the computer for Control.
struct ControlRequestSheet: View {
    let store: AppStore

    var body: some View {
        VStack(spacing: 0) {
            Spinner(size: 28).foregroundStyle(Tone.accent)
                .frame(width: 64, height: 64)
                .background(Tone.accentFill, in: Circle())
                .padding(.top, 16)
            Text("Confirm on \(store.computer.name)").type(.title).padding(.top, 16).accessibilityAddTraits(.isHeader)
            Text("Open zptah there and approve\nmore access for this phone.").type(.body, Tone.muted).padding(.top, 10)
            VStack(spacing: 0) {
                ListRow(icon: .shield, title: "Asking for", value: "Control", trailing: .none)
                RowDivider()
                ListRow(icon: .fingerprint, title: "This phone", value: grouped(store.controlRequest?.fingerprint ?? ""), trailing: .none)
            }
            .background(Tone.raised, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .padding(.top, 20)
            Button { store.toast = "Sample: asked again" } label: { Label { Text("Ask again") } icon: { Icon(.refresh, size: 18) } }
                .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                .padding(.top, 16)
            Button("Keep read only") { store.showsControlRequest = false }.buttonStyle(PillButtonStyle(variant: .ghost)).padding(.top, 10)
            Spacer(minLength: 0)
        }
        .multilineTextAlignment(.center)
        .padding(.horizontal, Metric.margin)
    }
}
