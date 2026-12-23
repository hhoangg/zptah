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
        }
    }

    private var staged: Int { project.changes.value?.staged.count ?? 0 }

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
                            if let reply = await store.runGit(ref, .commit(message: project.message, push: false)), !reply.pending {
                                project.message = ""
                                project.sheet = nil
                                store.succeeded = "Committed"
                                store.toast = store.succeeded
                            }
                        }
                    }
                    .buttonStyle(PillButtonStyle(variant: .secondary, padding: 6))
                    if store.canPushGit, git?.remote.isEmpty == false {
                        Button("Commit and push") {
                            if project.message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                project.problem = .emptyMessage
                            } else {
                                typing = false
                                project.sheet = .confirm(.commitAndPush)
                            }
                        }
                        .buttonStyle(PillButtonStyle(padding: 6))
                    }
                }
                .disabled(project.working)
                .padding(.top, 10)
                Text(store.canPushGit ? "Pushing makes the change visible to other people." : "Pushing is off for phones on \(store.computer.name).")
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
        if let git {
            let toDefault = git.onDefaultBranch && step != .pullRequest
            ConfirmSheet(
                icon: toDefault ? .shieldAlert : .upload, color: toDefault ? Tone.danger : Tone.accent, fill: toDefault ? Tone.dangerFill : Tone.accentFill,
                title: title(step, git), message: message(step, git)
            ) {
                if !toDefault, step != .pullRequest {
                    RowGroup([0], id: \.self, fill: Tone.raised) { _ in
                        ListRow(icon: .commit, title: "Sends", value: sends(step, git), trailing: .none)
                    }
                    .padding(.top, 20)
                }
            } buttons: {
                Button(action(step, toDefault)) { Task { await store.push(ref, step) } }
                    .buttonStyle(PillButtonStyle(variant: toDefault ? .destructive : .primary, height: 50))
                    .disabled(!store.canPushGit || project.working)
                Button("Cancel") { project.sheet = nil }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
        }
    }

    private func title(_ step: PushStep, _ git: GitStatus) -> String {
        switch step {
        case .pullRequest: "Create a pull request?"
        case .publish: "Publish \(git.branch)?"
        case .commitAndPush, .sync: git.onDefaultBranch ? "Push to \(git.branch)?" : "Push \(git.branch)?"
        }
    }

    private func message(_ step: PushStep, _ git: GitStatus) -> String {
        if step == .pullRequest { return "Pushes \(git.branch) to \(git.remote) if needed, then asks to merge it into \(git.defaultBranch)." }
        var lines: [String] = []
        if step != .publish, git.behind > 0 {
            lines.append("First brings in \(commits(git.behind)) from \(git.remote), with a merge if needed.")
        }
        if git.onDefaultBranch {
            lines.append("\(git.branch) is the default branch. Your commits go to everyone who uses the repository.")
        } else {
            lines.append("This sends your work to \(git.remote).\nOther people can see it.")
        }
        return lines.joined(separator: " ")
    }

    private func sends(_ step: PushStep, _ git: GitStatus) -> String {
        if step == .publish { return "The branch" }
        return commits(git.ahead + (step == .commitAndPush ? 1 : 0))
    }

    private func commits(_ count: Int) -> String { count == 1 ? "1 commit" : "\(count) commits" }

    private func action(_ step: PushStep, _ toDefault: Bool) -> String {
        if step == .pullRequest { return "Create pull request" }
        if toDefault { return "Push to default branch" }
        return step == .publish ? "Publish" : "Push"
    }
}
