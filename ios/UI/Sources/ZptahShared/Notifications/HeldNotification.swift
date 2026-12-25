import SwiftUI
import ZptahUI

/// The expanded ("held") notification of the content extension (S235 to S242, S248, S249). Only words: the buttons
/// under it are drawn by iOS from `NotificationRules`.
public struct HeldNotification: View {
    let payload: NotificationPayload?
    let signedIn: Bool
    let canControl: Bool
    let now: Date

    public init(payload: NotificationPayload?, signedIn: Bool, canControl: Bool, now: Date = Date()) {
        self.payload = payload
        self.signedIn = signedIn
        self.canControl = canControl
        self.now = now
    }

    struct Words: Equatable {
        var icon: IconName
        var tint: UInt32
        var title: String
        var subtitle: String?
        var text: [HiddenText.Segment] = []
        var well: String?
        var note: String?
    }

    public var body: some View {
        let words = Self.words(payload, signedIn: signedIn, canControl: canControl, now: now)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 12) {
                Icon(words.icon, size: 20)
                    .foregroundStyle(Color(hex: words.tint))
                    .frame(width: 42, height: 42)
                    .background(Tone.background, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                VStack(alignment: .leading, spacing: 1) {
                    Text(words.title).type(.row).lineLimit(2)
                    if let subtitle = words.subtitle { Text(subtitle).type(.meta, Tone.muted).lineLimit(1) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if !words.text.isEmpty {
                MarkedText(segments: words.text).type(.labelRegular).fixedSize(horizontal: false, vertical: true).padding(.top, 12).padding(.bottom, 3)
            }
            if let well = words.well { RequestWell(text: well, color: Tone.text, fill: Tone.background, padding: 12).padding(.top, 10) }
            if let note = words.note { Text(note).type(.meta, Tone.muted).fixedSize(horizontal: false, vertical: true).padding(.top, 12) }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(hex: 0x2A2A2A))
    }

    static func shortAge(_ date: Date, now: Date) -> String {
        let seconds = max(0, now.timeIntervalSince(date))
        return switch seconds {
        case ..<60: "now"
        case ..<3600: "\(Int(seconds / 60))m"
        case ..<86_400: "\(Int(seconds / 3600))h"
        default: date.formatted(.dateTime.day().month(.abbreviated))
        }
    }

    static func words(_ payload: NotificationPayload?, signedIn: Bool, canControl: Bool, now: Date) -> Words {
        let soft: UInt32 = 0xB4B4B4, green: UInt32 = 0x6EE7B7, amber: UInt32 = 0xFBBF24, red: UInt32 = 0xF87171, blue: UInt32 = 0x459CF7
        // Signed out: nothing of the request is drawn, whatever the payload says.
        guard signedIn else { return Words(icon: .logout, tint: red, title: NotificationOutcome.signedOut.title, text: [.init(text: "Sign in to answer from this phone.", isMark: false)]) }
        guard let payload else { return Words(icon: .bell, tint: soft, title: NotificationText.unreadable.title, text: [.init(text: NotificationText.unreadable.body, isMark: false)]) }
        let age = payload.date.map { shortAge($0, now: now) }
        let chat = HiddenText.line(payload.chat.title)
        let place = [payload.project.map(HiddenText.line), HiddenText.line(payload.desktopName)].compactMap { $0 }.joined(separator: " · ")
        let asker = HiddenText.line(payload.asker ?? payload.chat.title)
        let join = { (parts: [String?]) in parts.compactMap { $0 }.joined(separator: " · ") }
        let marked = { (text: String?) in text.map { HiddenText.segments($0, max: 600) } ?? [] }
        let plain = { (text: String) in [HiddenText.Segment(text: text, isMark: false)] }

        if let result = payload.result {
            let (title, body) = NotificationText.outcome(payload, result)
            let icon: IconName = result.state.isDone ? .success : result.state == .notSent ? .computerOff : result.state == .alreadyAnswered ? .success : .warning
            var words = Words(icon: icon, tint: result.state.isDone || result.state == .alreadyAnswered ? green : red, title: title,
                              subtitle: join([chat, age]), text: plain(body))
            if payload.content, payload.showsAllOfIt { words.well = payload.detail }
            if result.state == .notSent { words.note = "Nothing is sent later on its own. Try again later." }
            return words
        }
        // Content off on the computer: the computer's name and that something happened.
        guard payload.content else {
            let (title, body) = NotificationText.alert(payload)
            return Words(icon: .bell, tint: soft, title: title, subtitle: age, text: plain(body), note: "Open zptah to read it.")
        }
        switch payload.kind {
        case .approval, .browser:
            let money = payload.isAboutMoney
            let icon: IconName = money ? .card : payload.risk == .low ? .edit : .shieldAlert
            var words = Words(icon: icon, tint: payload.risk == .low && !money ? green : payload.risk == .medium && !money ? amber : red,
                              title: HiddenText.line(payload.label ?? "Approval"), subtitle: join([money ? asker : chat, age]), text: marked(payload.summary))
            // What is cut is not shown as if it were all.
            if let detail = payload.detail {
                words.well = payload.showsAllOfIt ? detail : String(detail.split(separator: "\n", omittingEmptySubsequences: false).prefix(6).joined(separator: "\n").prefix(200)) + "…"
            }
            words.note = if !canControl { "This phone can read, not answer." }
            else if money { "Only the computer can approve a payment." }
            else if NotificationRules.offersAllow(payload, canControl: true) { "Low risk. Allow once covers only this step." }
            else if payload.kind == .approval, !payload.showsAllOfIt { "Not all of it fits here. To allow it, read it in zptah." }
            else if payload.risk == .medium { "Medium risk. To allow it, read it in zptah first." }
            else if payload.risk == .low { "To allow it, read it in zptah first." }
            else { "High risk. To allow it, read it in zptah first." }
            return words
        case .question:
            var words = Words(icon: .chat, tint: blue, title: "\(asker) has a question", subtitle: join([chat, age]), text: marked(payload.question?.prompt))
            if canControl, payload.question?.answerable == true, payload.question?.options.isEmpty == false { words.note = "Tap an answer to send it." }
            else if canControl, payload.question?.answerable != true { words.note = "Open zptah to answer this one." }
            return words
        case .finished:
            return Words(icon: .success, tint: green, title: chat, subtitle: join(["Finished", age]), text: marked(payload.text), note: place)
        case .failed:
            return Words(icon: .warning, tint: red, title: chat, subtitle: join(["Failed", age]), text: marked(payload.text), note: place)
        case .resolved:
            return Words(icon: .success, tint: green, title: "Already answered", subtitle: join([chat, age]),
                         text: plain("It was answered on \(HiddenText.line(payload.desktopName))."))
        case .message, .delivery, .test:
            let (title, body) = NotificationText.alert(payload)
            return Words(icon: .chat, tint: blue, title: title, subtitle: age, text: plain(body))
        }
    }
}
