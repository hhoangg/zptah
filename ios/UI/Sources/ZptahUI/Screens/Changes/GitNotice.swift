import SwiftUI

/// Why a Git action did not happen, or has not yet.
struct GitNotice: View {
    let problem: GitFailure
    let computer: String

    var body: some View {
        switch problem {
        case .pending: Banner(icon: .hourglass, title: "Still working", subtitle: "Check the Git status in a moment.", style: .info)
        case .emptyMessage: Banner(icon: .edit, title: "Write a commit message", subtitle: "It cannot be empty.", style: .warning)
        case .noRemote: Banner(icon: .link, title: "No remote to push to", subtitle: "Add one on \(computer).", style: .warning)
        case .noGitHubCLI: Banner(icon: .pr, title: "GitHub CLI is not installed", subtitle: "Install gh on \(computer).", style: .warning)
        case .pushOff: Banner(icon: .keyhole, title: "Pushing is off for phones", subtitle: "Turn it on in \(computer)'s settings.", style: .warning)
        case .notRepository: Banner(icon: .branch, title: "This is not a git repository", subtitle: "Files still work.", style: .danger)
        case .moved: Banner(icon: .warning, title: "The repository changed", subtitle: "This attempt did not run. Check the Git status on \(computer) and confirm again.", style: .warning)
        case .offline: Banner(icon: .warning, title: "Connection lost", subtitle: "Check the Git status before trying again.", style: .danger)
        case .other(let said): Banner(icon: .warning, title: "Git could not finish", subtitle: said, style: .danger)
        }
    }
}

/// Every notice of the Git actions at once (S200), for the samples.
struct GitProblemGallery: View {
    let computer: String

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("After Commit, Sync or Create PR").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.bottom, -4)
            ForEach(Array([GitFailure.pending, .emptyMessage, .noRemote, .noGitHubCLI, .pushOff, .notRepository].enumerated()), id: \.offset) {
                GitNotice(problem: $0.element, computer: computer)
            }
        }
        .padding(.top, 14)
    }
}
