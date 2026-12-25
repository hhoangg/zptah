import SwiftUI

/// The commit sheet (S69) and the question asked before anything is pushed (S198, S199).
struct WorkSheetView: View {
    let store: AppStore
    let ref: ProjectRef
    let sheet: WorkSheet
    @FocusState private var typing: Bool

    private var project: ProjectState { store.project }
    private var git: GitStatus? { project.git.value }

    var body: some View {
        switch sheet {
        case .commit: commit
        case .confirm(let step): confirm(step)
        case .link(let url): LinkSheet(url: url, onDone: { project.sheet = nil }, onCopied: { store.toast = "Link copied" })
        }
    }

    private var staged: Int { project.changes.value?.committed.count ?? 0 }
    private var stagedHidden: [ChangedFile] { project.changes.value?.committed.filter(\.hidden) ?? [] }

    private var commit: some View {
        @Bindable var project = store.project
        return ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ZStack {
                    Text(staged == 1 ? "Commit 1 file" : "Commit \(staged) files").type(.headline).accessibilityAddTraits(.isHeader)
                    HStack {
                        Button { project.sheet = nil } label: { Text("Cancel").type(.row, Tone.muted).touchTarget(height: 21) }
                            .buttonStyle(PressableStyle())
                        Spacer()
                    }
                }
                .frame(height: 44)
                Text("Commit message").type(.metaMedium, Tone.soft).padding(.top, 12)
                TextField("What changed", text: $project.message, axis: .vertical)
                    .lineLimit(1...5)
                    .type(.body)
                    .focused($typing)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .frame(minHeight: 50)
                    .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(typing ? Tone.accent : Tone.border, lineWidth: 1))
                    .padding(.top, 7)
                if let file = stagedHidden.first {
                    Banner(
                        icon: .warning, title: "A hidden file is staged",
                        subtitle: "\(HiddenText.name(file.path))\(stagedHidden.count > 1 ? " and \(stagedHidden.count - 1) more" : "") will be committed, and sent if you push.",
                        style: .warning
                    )
                    .padding(.top, 10)
                }
                if let problem = project.problem { GitNotice(problem: problem, computer: store.computer.name).padding(.top, 10) }
                if git?.canGenerate == true {
                    Button(project.working ? "Working…" : "Write a message for me") {
                        Task { if let message = await store.runGit(ref, .generate)?.message { project.message = message } }
                    }
                    .buttonStyle(PillButtonStyle(variant: .ghost))
                    .disabled(project.working)
                    .padding(.top, 4)
                }
                HStack(spacing: 41) {
                    Button("Commit") {
                        Task {
                            if let reply = await store.runGit(ref, .commit(message: project.message, push: false), expected: project.commitSeen?.expectation), !reply.pending {
                                project.message = ""
                                project.sheet = nil
                                store.succeeded = "Committed"
                                store.toast = store.succeeded
                            }
                        }
                    }
                    .buttonStyle(PillButtonStyle(variant: .secondary, padding: 6))
                    if store.canPushGit, git?.remote.isEmpty == false, git?.detached != true {
                        Button("Commit and push") {
                            if project.message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                project.problem = .emptyMessage
                            } else {
                                typing = false
                                Task { await store.askPush(ref, .commitAndPush) }
                            }
                        }
                        .buttonStyle(PillButtonStyle(padding: 6))
                    }
                }
                .disabled(project.working)
                .padding(.top, 10)
                Text(git?.detached == true ? "No branch is checked out, so the commit cannot be pushed from here." : store.canPushGit ? "Pushing makes the change visible to other people." : "Pushing is off for phones on \(store.computer.name).")
                    .type(.meta, Tone.muted).padding(.top, 12)
            }
            .padding(.horizontal, Metric.margin)
        }
        .scrollBounceBehavior(.basedOnSize)
        .task {
            try? await Task.sleep(for: .milliseconds(450))
            typing = true
        }
    }

    @ViewBuilder private func confirm(_ step: PushStep) -> some View {
        if let git = project.asked ?? git {
            let question = PushQuestion(step, git, computer: store.computer.name)
            ConfirmSheet(
                icon: question.toDefault ? .shieldAlert : .upload, color: question.toDefault ? Tone.danger : Tone.accent, fill: question.toDefault ? Tone.dangerFill : Tone.accentFill,
                title: question.title, message: question.message
            ) {
                if project.askedAgain {
                    Banner(icon: .warning, title: "The branch changed", subtitle: "Check it again before you send.", style: .warning)
                        .multilineTextAlignment(.leading)
                        .padding(.top, 14)
                }
                if let problem = project.problem {
                    GitNotice(problem: problem, computer: store.computer.name).multilineTextAlignment(.leading).padding(.top, 14)
                }
                if let sends = question.sends {
                    RowGroup([0], id: \.self, fill: Tone.raised) { _ in
                        ListRow(icon: .commit, title: "Sends", value: sends, trailing: .none)
                    }
                    .padding(.top, 20)
                }
            } buttons: {
                Button(question.button) { Task { await store.push(ref, step) } }
                    .buttonStyle(PillButtonStyle(variant: question.toDefault ? .destructive : .primary, height: 50))
                    .disabled(!store.canPushGit || project.working)
                Button("Cancel") { project.sheet = nil }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
        }
    }
}
