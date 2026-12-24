import SwiftUI

/// The branch and its pull request (S70).
struct GitTab: View {
    let store: AppStore
    let ref: ProjectRef
    let showChanges: () -> Void

    private var project: ProjectState { store.project }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let problem = project.problem, project.sheet == nil { GitNotice(problem: problem, computer: store.computer.name).padding(.top, 12) }
            switch project.git {
            case .loading:
                RowGroup([0, 1, 2, 3], id: \.self) { _ in SkeletonRow(dot: 22) }.padding(.top, 16)
                    .accessibilityElement().accessibilityLabel("Loading the branch")
            case .failed(let failure):
                ReadFailed(failure: failure, computer: store.computer.name) { Task { await store.loadChanges(ref) } }.padding(.top, 14)
            case .value(let git):
                if let pr = git.pullRequest { card(pr, git).padding(.top, 16) }
                SectionLabel(title: "Branch").padding(.top, 16)
                rows(git)
                if git.pullRequest != nil {
                    Text("Checks, reviews and merging are on the web page.").type(.meta, Tone.muted).padding(.top, 18)
                } else if !store.canPushGit, store.canWriteGit, !git.remote.isEmpty {
                    GitNotice(problem: .pushOff, computer: store.computer.name).padding(.top, 14)
                }
            }
        }
    }

    private func card(_ pr: GitStatus.PullRequest, _ git: GitStatus) -> some View {
        VStack(alignment: .leading, spacing: 11.5) {
            Text("Pull request #\(pr.number)").type(.label, Tone.accent)
            Text("Pull request ready").type(.headline)
            Text("\(git.branch) into \(git.defaultBranch)").type(.meta, Tone.muted)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(16)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func rows(_ git: GitStatus) -> some View {
        RowGroup([0, 1, 2, 3, 4], id: \.self) { index in
            switch index {
            case 0: ListRow(icon: .branch, title: "Branch", value: git.detached ? "Detached at \(git.branch)" : git.branch, trailing: .none)
            case 1: ListRow(icon: .branch, title: "Default branch", value: git.defaultBranch.isEmpty ? "Unknown" : git.defaultBranch, trailing: .none)
            case 2: ListRow(icon: .link, title: "Upstream", value: git.detached ? "No branch checked out" : git.upstream ? "Tracking" : git.remote.isEmpty ? "No remote" : "Not published", trailing: .none)
            case 3: ListRow(icon: .commit, title: "Ahead / behind", value: "\(git.ahead) / \(git.behind)", trailing: .none)
            default:
                Button(action: showChanges) { ListRow(icon: .file, title: "Changed files", value: "\(git.changedFiles)") }
                    .buttonStyle(RowButtonStyle())
            }
        }
    }
}

/// The buttons at the bottom of the Git tab.
struct GitFooter: View {
    let store: AppStore
    let ref: ProjectRef
    let git: GitStatus

    var body: some View {
        VStack(spacing: 10) {
            if let url = git.pullRequest?.url {
                Button("Open pull request on the web") { store.project.sheet = .link(url) }.buttonStyle(PillButtonStyle(height: 50))
            } else if store.canPushGit, git.canCreatePullRequest {
                Button("Create pull request") { Task { await store.askPush(ref, .pullRequest) } }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .disabled(store.project.working)
            }
            if store.canPushGit, let step = git.syncStep {
                Button { Task { await store.askPush(ref, step) } } label: {
                    Label { Text(store.project.working ? "Working…" : step == .publish ? "Publish branch" : "Sync") } icon: { Icon(.refresh, size: 18) }
                }
                .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                .disabled(store.project.working)
            }
        }
        .padding(.horizontal, Metric.margin)
        .padding(.bottom, -2)
    }
}
