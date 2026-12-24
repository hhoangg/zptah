import SwiftUI

/// S05 Activity detail. The computer sends one label per step; diffs, output and the preview show when it sends them.
struct ActivityScreen: View {
    let store: AppStore
    let activity: ActivityDetail
    @State private var showsSteps: Bool
    @State private var metrics: ChatSheet?

    init(store: AppStore, activity: ActivityDetail) {
        self.store = store
        self.activity = activity
        // With nothing else to show, the steps are the page.
        _showsSteps = State(initialValue: activity.files.isEmpty && activity.commands.isEmpty)
    }

    var body: some View {
        Page(title: "Activity", subtitle: activity.subtitle) {
            Button { showsSteps.toggle() } label: {
                HStack(spacing: 8) {
                    Icon(showsSteps ? .chevronDown : .chevronRight, size: 18).foregroundStyle(Tone.muted)
                    Text(activity.headline).type(.label, Tone.soft)
                    Spacer(minLength: 0)
                }
                .frame(minHeight: 36)
                .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .disabled(activity.steps.isEmpty)
            .padding(.top, 2)
            if showsSteps, !activity.steps.isEmpty { StepList(steps: activity.steps).padding(.bottom, 4) }

            if !activity.files.isEmpty {
                label("Changed \(Format.plural(activity.changedFiles ?? activity.files.count, "file"))", top: 6)
                VStack(spacing: 8) {
                    ForEach(activity.files, id: \.path) { DiffCard(file: $0) }
                }
            }
            if !activity.commands.isEmpty {
                label(activity.commands.count == 1 ? "Ran a command" : "Ran \(activity.commands.count) commands")
                VStack(spacing: 8) {
                    ForEach(Array(activity.commands.enumerated()), id: \.offset) { _, output in CodeBlock(text: output) }
                }
            }
            if let preview = activity.preview {
                label("Opened the preview", top: 14)
                PreviewCard(store: store, preview: preview)
            }
            if activity.files.isEmpty, activity.commands.isEmpty {
                Text("File changes and command output of a step can be seen on the computer.").type(.meta, Tone.muted).padding(.top, 12).padding(.horizontal, 4)
            }
            if let turn = activity.metrics {
                Button { metrics = .metrics(turn) } label: {
                    ListRow(icon: .chart, title: "Turn metrics", value: summary(turn))
                }
                .buttonStyle(RowButtonStyle())
                .background(Tone.surface)
                .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                .padding(.top, 12)
            }
        }
        .bottomSheet(item: $metrics, height: ChatSheetView.height) { sheet in
            if case .metrics(let turn) = sheet { MetricsSheet(metrics: turn, onDone: { metrics = nil }) }
        }
    }

    private func label(_ text: String, top: CGFloat = 12) -> some View {
        Text(text).type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, top).padding(.bottom, 8).accessibilityAddTraits(.isHeader)
    }

    private func summary(_ turn: TurnMetrics) -> String {
        let tokens = turn.totalTokens.map { $0 >= 1000 ? "\($0 / 1000)K tokens" : "\($0) tokens" }
        return [tokens, turn.durationMs.map { Format.elapsed(milliseconds: $0) }].compactMap { $0 }.joined(separator: " · ")
    }
}

private struct DiffCard: View {
    let file: FileDiff

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Icon(.code, size: 18).foregroundStyle(Tone.muted)
                Text(file.path).type(.metaMedium).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 4)
                Text("+\(file.added) −\(file.removed)").type(.codeSmall, Tone.muted)
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 40)
            VStack(spacing: 1) {
                ForEach(Array(file.lines.enumerated()), id: \.offset) { _, line in
                    HStack(spacing: 0) {
                        Text("\(line.number)").type(.codeSmall, Tone.muted).frame(minWidth: 15, alignment: .leading).padding(.trailing, 11)
                        Text(sign(line.kind)).type(.codeSmall, color(line.kind)).frame(width: 8, alignment: .leading).padding(.trailing, 6)
                        Text(line.text).type(.codeSmall, color(line.kind)).lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 8)
                    .frame(minHeight: 20)
                    .background(fill(line.kind))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel("Line \(line.number), \(line.kind == .added ? "added" : line.kind == .removed ? "removed" : "unchanged"): \(line.text)")
                }
            }
        }
        .padding(.bottom, 10)
        .background(Tone.surface)
        .clipShape(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
    }

    private func sign(_ kind: DiffLine.Kind) -> String { kind == .added ? "+" : kind == .removed ? "-" : " " }
    private func color(_ kind: DiffLine.Kind) -> Color { kind == .added ? Tone.success : kind == .removed ? Tone.danger : Tone.soft }
    private func fill(_ kind: DiffLine.Kind) -> Color { kind == .added ? Tone.successFill : kind == .removed ? Tone.dangerFill : .clear }
}

private struct PreviewCard: View {
    let store: AppStore
    let preview: ActivityDetail.Preview
    @State private var image: UIImage?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // Picture beside words does not fit at the largest sizes.
        let row = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 12)) : AnyLayout(HStackLayout(spacing: 16))
        row {
            if let image {
                Image(uiImage: image).resizable().scaledToFill()
                    .frame(width: 170, height: 111)
                    .clipShape(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                    .accessibilityLabel("The preview")
            }
            VStack(alignment: .leading, spacing: 4) {
                Text(preview.address).type(.meta, Tone.soft).lineLimit(1).truncationMode(.middle)
                Text(preview.note).type(.caption, Tone.muted)
                if let ref = preview.image {
                    Button { store.path.append(.transcript(.image(ref))) } label: {
                        Text("View image").type(.metaMedium)
                            .frame(minWidth: 120, minHeight: 32)
                            .background(Tone.raised, in: Capsule())
                            .touchTarget(height: 32)
                    }
                    .buttonStyle(PressableStyle())
                    .padding(.top, 30)
                }
            }
            .padding(.top, 4)
            .frame(maxWidth: .infinity, maxHeight: typeSize.isAccessibilitySize ? nil : .infinity, alignment: .topLeading)
        }
        .padding(12)
        .fixedSize(horizontal: false, vertical: true)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .task {
            guard let ref = preview.image, let file = try? await store.transcript?.file(ref, asset: "thumbnail") else { return }
            image = UIImage(data: file.data)
        }
    }
}
