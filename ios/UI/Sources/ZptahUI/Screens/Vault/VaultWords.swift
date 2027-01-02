import SwiftUI

/// The words of the vault's banners (S113, S294, S296). They are the app's own.
struct VaultNotice {
    let icon: IconName
    let title: String
    let subtitle: String
    let style: Banner.Style
    var action: String?

    /// `saving` words the two that matter differently when something typed was not saved.
    static func of(_ failure: VaultFailure, computer: String, saving: Bool) -> VaultNotice {
        switch failure {
        case .passkeyCancelled:
            VaultNotice(icon: .fingerprint, title: "Passkey was cancelled", subtitle: saving ? "Not saved. Try again to continue." : "Try again to continue.", style: .warning)
        case .rateLimited: VaultNotice(icon: .hourglass, title: "Too many attempts", subtitle: "Wait a few minutes, then try again.", style: .warning)
        case .gone: VaultNotice(icon: .trash, title: saving ? "This entry is gone" : "That entry is gone", subtitle: "It was deleted on another device.", style: saving ? .danger : .warning)
        case .updateNeeded: VaultNotice(icon: .cloudDownload, title: "Update zptah on the computer", subtitle: "Its version has no vault for phones.", style: .warning)
        case .unreadable: VaultNotice(icon: .warning, title: "Could not read the vault", subtitle: "Check \(computer), then try again.", style: .warning)
        case .offline:
            VaultNotice(icon: .computerOff, title: "\(computer) went offline", subtitle: saving ? "Not saved. The form stays open." : "Try again when it is back.", style: .danger, action: saving ? "Retry" : nil)
        case .lostControl: VaultNotice(icon: .eye, title: "This phone lost Control", subtitle: "\(computer) has to allow it again.", style: .warning)
        case .full: VaultNotice(icon: .key, title: "The vault is full", subtitle: "It holds at most 500 entries.", style: .danger)
        case .notSaved: VaultNotice(icon: .warning, title: "Could not save the entry", subtitle: "Check \(computer), then try again.", style: .danger)
        case .maybeSaved: VaultNotice(icon: .warning, title: "It may have been saved", subtitle: "The answer was lost. Check the list before saving again.", style: .warning)
        case .field(let errors):
            errors.name?.contains("already exists") == true
                ? VaultNotice(icon: .warning, title: "This name is already used", subtitle: "Give the entry another name.", style: .danger)
                : VaultNotice(icon: .warning, title: "Not saved", subtitle: "Check the fields below.", style: .danger)
        }
    }
}

struct VaultBanner: View {
    let notice: VaultNotice
    var retry: (() -> Void)?

    var body: some View {
        let banner = Banner(icon: notice.icon, title: notice.title, subtitle: notice.subtitle, style: notice.style, action: notice.action)
        if notice.action != nil, let retry {
            Button(action: retry) { banner }.buttonStyle(PressableStyle())
        } else {
            banner
        }
    }
}
