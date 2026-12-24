import SwiftUI
import UIKit

/// In place of a file that does not open: the computer's reason, and what can still be done.
struct FileProblem: View {
    let store: AppStore
    let ref: ProjectRef
    let path: String
    let failure: FileFailure
    let retry: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            EmptyState(icon: .file, title: title, message: message, spacing: 10, width: 300)
                .padding(.top, 83)
            actions.padding(.top, 28)
            if case .tooLarge = failure { others.padding(.top, 18) }
        }
    }

    private var title: String {
        switch failure {
        case .hidden: "Hidden by zptah"
        case .outside: "Outside this project"
        case .tooLarge: "Too large to preview"
        case .busy: "The computer is busy"
        case .offline: "\(store.computer.name) is offline"
        case .binary, .missing, .unreadable, .notRepository: "Could not open this file"
        }
    }

    private var message: String {
        switch failure {
        case .hidden: "Keys, tokens and .env files are not shown on the phone."
        case .outside: "Only files of this project open."
        case .tooLarge(let megabytes?): "Files over \(megabytes) MB open on the computer."
        case .tooLarge: "You can open files of this size on the computer."
        case .busy: "Try again in a moment."
        case .offline: "Files are read from the computer."
        case .binary: "It is not text."
        case .missing: "It may have moved."
        case .unreadable, .notRepository: "It may have moved, or is not text."
        }
    }

    private enum Choice: String, Identifiable { case retry, copy, ask; var id: String { rawValue } }

    private var choices: [Choice] {
        switch failure {
        case .busy, .offline, .unreadable: [.retry, .copy]
        case .tooLarge, .binary: store.monos.isEmpty ? [.copy] : [.copy, .ask]
        case .hidden, .outside, .missing, .notRepository: [.copy]
        }
    }

    private var actions: some View {
        RowGroup(choices) { choice in
            Button {
                switch choice {
                case .retry: retry()
                case .copy:
                    UIPasteboard.general.string = path
                    store.toast = "Copied"
                case .ask: ask()
                }
            } label: {
                switch choice {
                case .retry: ListRow(icon: .refresh, title: "Try again", trailing: .none)
                case .copy: ListRow(icon: .copy, title: "Copy path", subtitle: path, trailing: .none)
                case .ask: ListRow(icon: .chat, title: "Ask a Mono to summarize it", subtitle: "Starts a message with this file", trailing: .none)
                }
            }
            .buttonStyle(RowButtonStyle())
        }
    }

    /// Writes the message; sending it is the user's.
    private func ask() {
        guard let mono = store.monos.first else { return }
        store.drafts[mono.chat] = "Summarize \(path) in \(ref.name)."
        store.path.append(.chat(mono.chat))
    }

    private var others: some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionLabel(title: "Other reasons a file does not open")
            RowGroup([0, 1, 2], id: \.self) { index in
                switch index {
                case 0: ListRow(icon: .keyhole, title: "Hidden by zptah", subtitle: "Keys, tokens and .env files", trailing: .none)
                case 1: ListRow(icon: .folder, title: "Outside this conversation", subtitle: "Only files of this project open", trailing: .none)
                default: ListRow(icon: .clock, title: "The computer is busy", subtitle: "Try again in a moment", trailing: .none)
                }
            }
        }
    }
}

/// Every notice of the file pages at once (S203), for the samples.
struct FileProblemGallery: View {
    let project: String

    var body: some View {
        Page(title: "Files", subtitle: project) {
            VStack(alignment: .leading, spacing: 12) {
                label("Instead of the file")
                Banner(icon: .file, title: "Could not open this file", subtitle: "It may have moved, or is not text.", style: .danger)
                Banner(icon: .warning, title: "Large file", subtitle: "Only the first part is shown.", style: .warning)
                Banner(icon: .success, title: "No longer changed", subtitle: "It has no uncommitted changes.", style: .success)
                Banner(icon: .hourglass, title: "This file expired", subtitle: "Studio Mac can send it again.", style: .warning, action: "Again")
                label("Instead of the list").padding(.top, 8)
                Banner(icon: .cloud, title: "Files are not available", subtitle: "Cloud sessions keep them there.", style: .warning)
                Banner(icon: .folder, title: "Could not load this folder", subtitle: "Check the connection.", style: .danger, action: "Retry")
                Banner(icon: .folder, title: "This folder is empty", subtitle: "There is nothing to open.", style: .info)
            }
        }
    }

    private func label(_ text: String) -> some View {
        Text(text).type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.bottom, -4)
    }
}
