import SwiftUI
import ZptahShared

/// What the share sheet has to say above the message (S263 to S265, S267). Each replaces nothing the person wrote.
public enum ShareNotice: Hashable, Sendable {
    case tooMany(chosen: Int)
    case tooLarge(Int)
    case unsupported
    case working(String)
    case wake
    case notSent
    case gone
    case noComputer
    case offline(String)
    case noConnection(String)
    case revoked
    case readOnly(String)
    case refused(String)
    /// `canAsk` is false when the computer could not even be asked again.
    case unknown(canAsk: Bool)
}

/// One notice, with its action word when something can be done about it.
public struct ShareNoticeBanner: View {
    let notice: ShareNotice
    var run: (() -> Void)?

    public init(notice: ShareNotice, run: (() -> Void)? = nil) {
        self.notice = notice
        self.run = run
    }

    public var body: some View {
        let look = self.look
        // A word without something behind it is not shown.
        Banner(icon: look.icon, title: look.title, subtitle: look.line, style: look.style, action: run == nil ? nil : look.action, run: run)
    }

    private var look: (icon: IconName, title: String, line: String, style: Banner.Style, action: String?) {
        switch notice {
        case .tooMany(let chosen): (.layers, "Too many files", "\(ShareLimits.maxFiles) fit in one message. You chose \(chosen).", .warning, nil)
        case .tooLarge(let count): (.warning, count == 1 ? "This file is too large" : "\(count) files are too large", "One message can carry about 6 MB.", .danger, nil)
        case .unsupported: (.file, "This kind cannot be shared", "Text, links, images and files only.", .warning, nil)
        case .working(let name): (.hourglass, "\(name) is working", "It reads this after the current turn.", .info, nil)
        case .wake: (.cloudOff, "The cloud instance is stopped", "Waking it starts billing again.", .warning, "Wake")
        case .notSent: (.wifiOff, "Not sent", "The connection was lost. Try again.", .danger, "Retry")
        case .gone: (.archive, "This session is gone", "It was deleted. Pick another one.", .danger, "Choose")
        case .noComputer: (.computer, "No computer paired", "Pair one in zptah first.", .info, "Open")
        case .offline(let name): (.computerOff, "\(name) is offline", "Nothing was sent. Your text stays.", .danger, "Retry")
        case .noConnection(let message): (.wifiOff, "Could not connect", message, .danger, "Retry")
        case .revoked: (.keyhole, "This phone lost its access", "Ask again in zptah.", .danger, nil)
        case .readOnly(let name): (.eye, "This phone can only read", "\(name) has to give it Control.", .warning, nil)
        case .refused(let message): (.warning, "Not sent", message, .danger, nil)
        case .unknown(let canAsk): (.wifiOff, "Not known if it was sent", canAsk ? "No answer came back. It may have arrived." : "The computer cannot be asked now.", .warning, nil)
        }
    }
}
