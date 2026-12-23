import SwiftUI
import ZptahUI

/// The screens of part 3.1, which come before there is a computer. Every code and name is made up.
public struct SampleStandalone: View {
    private let screen: String
    private static let screens: Set<String> = ["s21", "s114", "s115", "s116", "s117", "s118", "s119", "s120", "s121", "s122"]
    @State private var toast: String?

    public init?(screen: String) {
        guard Self.screens.contains(screen) else { return nil }
        self.screen = screen
    }

    public var body: some View {
        content.overlay(alignment: .top) {
            if let toast { Text(toast).font(.footnote).padding(8).background(.thinMaterial, in: Capsule()).padding(.top, 60) }
        }
    }

    /// The sample does nothing for real; it says what the button would do.
    private func say(_ text: String) -> () -> Void { { toast = "Sample: \(text)" } }

    @ViewBuilder private var content: some View {
        switch screen {
        case "s21": SignInScreen(signIn: say("sign in"), createAccount: say("create an account"), recover: say("recover"))
        case "s122": SignInScreen(signedOut: true, lastAccount: "sam-demo", signIn: say("sign in"), createAccount: say("create an account"), recover: say("recover"))
        case "s114": RegisterScreen(invite: "DEMO-INVITE-0000", handle: "sam-demo", displayName: "Sam Demo", back: say("back"), create: { _, _, _ in toast = "Sample: create a passkey" })
        case "s115": RegisterScreen(invite: "DEMO-INVITE-0000", handle: "Sam Demo!", displayName: "Sam Demo",
                                    problems: .init(invite: true, handle: true, cancelled: true), back: say("back"), create: { _, _, _ in toast = "Sample: create a passkey" })
        case "s116": RecoveryCodesScreen(codes: (0..<10).map { String(format: "demo-code-%02d", $0) }, saved: true, back: say("back"),
                                         copy: say("copy"), save: say("save"), done: say("continue"))
        case "s117": SecondPasskeyScreen(back: say("back"), add: say("add a passkey"), skip: say("skip"))
        case "s118": SignInProblemScreen(problems: [.cancelled, .unknownPasskey, .blocked, .unreachable, .tooMany(minutes: 4)],
                                         back: say("back"), retry: say("try again"), recover: say("recover"), createAccount: say("create an account"))
        case "s119": RecoverScreen(handle: "sam-demo", code: "demo-code-03", back: say("back"), recover: { _, _ in toast = "Sample: recover" })
        case "s120": RecoverPasskeyScreen(back: say("back"), add: say("add a passkey"), cancel: say("sign out"))
        default: NewCodesScreen(back: say("back"), generate: say("make codes"), signOut: say("sign out"))
        }
    }
}
