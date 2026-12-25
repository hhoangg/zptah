import SwiftUI

/// One file, read only: its lines with numbers (S67), or why it does not open (S88).
struct FileScreen: View {
    let store: AppStore
    let ref: ProjectRef
    let path: String
    @State private var content: Loaded<ProjectFile> = .loading
    @State private var preview = false
    @State private var wraps = true

    private var name: String { ProjectPath.name(path) }
    private var folder: String { ProjectPath.folder(content.value?.path ?? path) }
    private var isMarkdown: Bool { ["md", "markdown"].contains((name as NSString).pathExtension.lowercased()) }

    var body: some View {
        if store.showsStateGallery {
            FileProblemGallery(project: ref.name)
        } else {
            Page(title: HiddenText.name(name), subtitle: folder.isEmpty ? ref.name : HiddenText.name(folder), action: share) {
                switch content {
                case .loading:
                    Spinner(size: 28).foregroundStyle(Tone.muted).frame(maxWidth: .infinity).padding(.top, 80).accessibilityLabel("Loading the file")
                case .failed(let failure):
                    FileProblem(store: store, ref: ref, path: path, failure: failure) { Task { await load() } }
                case .value(let file):
                    viewer(file)
                }
            }
            .task(id: path) { await load() }
        }
    }

    @ViewBuilder private func viewer(_ file: ProjectFile) -> some View {
        if isMarkdown {
            Segmented(options: [("code", "Code"), ("preview", "Preview")], selected: preview ? "preview" : "code") { preview = $0 == "preview" }
                .padding(.bottom, 14)
        }
        if file.truncated {
            Banner(icon: .warning, title: "Large file", subtitle: "Only the first part is shown.", style: .warning).padding(.bottom, 12)
        }
        if preview, isMarkdown {
            MarkdownView(text: file.text)
        } else {
            CodeView(lines: file.lines, wraps: wraps)
            HStack(spacing: 14) {
                Icon(.list)
                Toggle(isOn: $wraps) { Text("Wrap lines").type(.row) }.toggleStyle(PillToggleStyle())
            }
            .padding(.horizontal, 16)
            .frame(minHeight: 54)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .padding(.top, 12)
        }
    }

    /// Hands the file to another app. A file that is only partly here is not handed on as if it were whole.
    private var share: (icon: IconName, label: String, run: () -> Void)? {
        guard let file = content.value, !file.truncated else { return nil }
        return (.download, "Share this file", {
            if let url = ShareFile.url(name: ProjectPath.name(file.path), data: Data(file.text.utf8)) { ImageScreen.share(url) }
        })
    }

    private func load() async {
        guard let backend = store.filesBackend, store.computer.status == .online else {
            content = .failed(.offline)
            return
        }
        do {
            content = .value(try await backend.projectFile(ref, path: path))
        } catch {
            content = .failed(error as? FileFailure ?? .unreadable)
        }
    }
}
