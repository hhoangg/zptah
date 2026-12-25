import SwiftUI

/// What stands above or instead of the message box: the queue, a message that did not go, what could not be added,
/// a usage limit and a phone that may only read.
struct QueueList: View {
    @Bindable var chat: ChatStore
    let sendNow: () -> Void
    let edit: (QueuedMessage) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(title: "Sends after this turn", link: "Send now", action: sendNow).padding(.bottom, -8)
            ForEach(chat.queued) { message in
                HStack(spacing: 12) {
                    Icon(.queue, size: 18).foregroundStyle(Tone.muted)
                    Text(message.text).type(.labelRegular).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading)
                    button(.edit, "Edit") { edit(message) }
                    button(.close, "Remove") { chat.queued.removeAll { $0.id == message.id } }
                }
                .padding(.leading, 14)
                .padding(.trailing, 6)
                .frame(minHeight: 48)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
            }
            Text("Stop ends the current turn. Queued messages stay here.").type(.meta, Tone.muted).padding(.horizontal, 4)
        }
        .padding(.horizontal, Metric.margin)
    }

    private func button(_ icon: IconName, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Icon(icon, size: 18).foregroundStyle(Tone.muted).frame(width: 36, height: 44).contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(label)
    }
}

/// The message that stayed on the phone, and why.
struct UnsentView: View {
    let message: UnsentMessage
    let retry: () -> Void
    /// Offered for a message that would otherwise stay until the chat shows it.
    var discard: (() -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .trailing, spacing: 4) {
                if !message.text.isEmpty { UserBubble(text: message.text) }
                Button(action: retry) {
                    let files = message.attachments.count
                    let kept = files == 0 ? "" : files == 1 ? " · 1 file" : " · \(files) files"
                    Text("\(message.mayHaveArrived ? "May have been sent" : "Not sent")\(kept). Tap to try again").type(.meta, message.mayHaveArrived ? Tone.warning : Tone.danger).touchTarget(height: 18)
                }
                .buttonStyle(PressableStyle())
                if message.mayStillShow, let discard {
                    Button(action: discard) { Text("Discard").type(.meta, Tone.muted).touchTarget(height: 18) }
                        .buttonStyle(PressableStyle())
                }
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
            if message.problems.count > 1 { Text("Why a message can fail").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 2).padding(.bottom, -4) }
            ForEach(message.problems) { problem in
                Banner(icon: icon(problem), title: problem.title, subtitle: problem.message, style: problem.isError ? .danger : .warning)
            }
        }
    }

    private func icon(_ problem: SendProblem) -> IconName {
        switch problem.cause {
        case .busy: .hourglass
        case .notShared: .folder
        case .sendingOff, .access: .keyhole
        case .tooLarge: .file
        case .cloud: .cloud
        case .update: .download
        case .unconfirmed: .wifiOff
        case .other: .alert
        }
    }
}

struct NoticeList: View {
    let notices: [ComposerNotice]
    let openSettings: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if notices.count > 1 { Text("When something cannot be added").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.bottom, -4) }
            ForEach(notices) { notice in
                if notice.opensSettings {
                    Button(action: openSettings) { banner(notice) }.buttonStyle(PressableStyle())
                } else {
                    banner(notice)
                }
            }
        }
    }

    private func banner(_ notice: ComposerNotice) -> some View {
        Banner(icon: icon(notice), title: notice.title, subtitle: notice.message, style: notice.isError ? .danger : .warning, action: notice.opensSettings ? "Settings" : nil)
    }

    private func icon(_ notice: ComposerNotice) -> IconName {
        switch notice.kind {
        case .tooMany: .link
        case .tooLarge, .unreadable: .file
        case .photos: .image
        case .camera: .camera
        case .microphone, .dictation: .mic
        }
    }
}

struct UsageLimitCard: View {
    let limit: UsageLimit
    let now: Date
    let canSend: Bool
    /// `nil` when the chat has no other account to switch to.
    let switchAccount: (() -> Void)?
    let resume: (_ atReset: Bool, _ enabled: Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Icon(.clock, size: 20).foregroundStyle(Tone.warning)
                Text("Usage limit reached").type(.headline).accessibilityAddTraits(.isHeader)
            }
            .frame(minHeight: 24)
            Text(limit.message(now: now) + (limit.resumeAtReset ? " It goes on by itself then." : "")).type(.labelRegular, Tone.soft)
            HStack(spacing: 9) {
                if let switchAccount {
                    Button("Switch account", action: switchAccount).buttonStyle(PillButtonStyle(variant: .secondary))
                }
                if limit.canResume {
                    Button("Resume") { resume(false, true) }.buttonStyle(PillButtonStyle())
                } else if limit.resumeAtReset {
                    Button("Do not resume") { resume(true, false) }.buttonStyle(PillButtonStyle(variant: .secondary))
                } else if limit.canAutoResume {
                    Button("Resume at reset") { resume(true, true) }.buttonStyle(PillButtonStyle())
                }
            }
            .disabled(!canSend)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
    }
}

/// The accounts the chat could move to, with how much of each is used.
struct OtherAccounts: View {
    let accounts: [ModelCatalog.Account]
    let usage: [String: AccountUsage]
    let choose: (ModelCatalog.Account) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionLabel(title: "Other accounts")
            RowGroup(accounts) { account in
                Button { choose(account) } label: {
                    HStack(spacing: 14) {
                        Icon(.account)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(account.label).type(.row).lineLimit(1)
                            if let reset = usage[account.id]?.reset { Text(reset).type(.meta, Tone.muted).lineLimit(1) }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        if let used = usage[account.id]?.usedPercent {
                            StatusPill(text: "\(used)% used", style: used >= 80 ? .danger : .success)
                        }
                        Icon(.chevronRight, size: 18).foregroundStyle(Tone.faint)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    .frame(minHeight: 66)
                }
                .buttonStyle(RowButtonStyle())
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// Instead of the message box on a phone that may only read.
struct ReadOnlyBar: View {
    /// `nil` when the phone cannot ask for control from here.
    let request: (() -> Void)?
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // The largest sizes leave no room beside the button: the words came out one letter to a line.
        let row = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6)) : AnyLayout(HStackLayout(spacing: 12))
        row {
            Icon(.keyhole).foregroundStyle(Tone.muted)
            VStack(alignment: .leading, spacing: 0) {
                Text("Read only").type(.label)
                Text("You can read, not send").type(.meta, Tone.muted)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let request {
                Button(action: request) {
                    Text("Request control").type(.metaMedium).lineLimit(1).fixedSize()
                        .padding(.horizontal, 14)
                        .frame(minHeight: 36)
                        .background(Tone.raised, in: Capsule())
                        .touchTarget(height: 36)
                }
                .buttonStyle(PressableStyle())
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 10)
        .frame(minHeight: 60)
        .glass(RoundedRectangle(cornerRadius: 20, style: .continuous), elevation: .bar)
        .padding(.horizontal, Metric.margin)
        .padding(.bottom, -4)
        // It stands over the chat: the very largest sizes would leave none of it.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
}

/// A short word about the last thing added.
struct InfoChip: View {
    let text: String

    var body: some View {
        HStack(spacing: 8) {
            Icon(.success, size: 18).foregroundStyle(Tone.success)
            Text(text).type(.labelRegular)
        }
        .padding(.leading, 14)
        .padding(.trailing, 18)
        .frame(minHeight: 44)
        .background(Tone.raised, in: Capsule())
        .accessibilityElement(children: .combine)
    }
}
