import SwiftUI
import ZptahUI

/// The screens of parts 3.1 and 3.2 that come before there is a computer, or stand in its place. Every code and name is made up.
public struct SampleStandalone: View {
    private let screen: String
    private static let screens: Set<String> = ["s21", "s114", "s115", "s116", "s117", "s118", "s119", "s120", "s121", "s122",
                                              "s12", "s16", "s17", "s18", "s22", "s23", "s24", "s131", "s132", "s133", "s134", "s135", "s139", "s140", "s141", "s142", "s143", "s144"]
    @State private var toast: String?
    @State private var code = "K7Q4  M29X"
    @State private var asks = true
    @State private var finished = true
    @State private var monos = true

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
        case "s12": CodeExpiredScreen(back: say("back"), scan: say("scan"), type: say("type a code"))
        case "s16": NotificationsStepScreen(asks: $asks, finished: $finished, monos: $monos, turnOn: say("ask to notify"), skip: say("not now"))
        case "s17": StayConnectedScreen(allow: say("ask for location"), skip: say("skip"))
        case "s18": ScanScreen(code: $code, back: say("back"), done: say("continue")) { SampleCameraView() }
        case "s22": ApproveComputerScreen(request: Self.request, link: .matches, replaces: "Office PC", back: say("back"), approve: { _ in toast = "Sample: passkey" }, deny: say("deny"))
        case "s23": WaitingScreen(computer: "Studio Mac", fingerprint: "9c41e07d52ba", back: say("back"), actionLabel: "Cancel request", action: say("cancel"))
        case "s24": SelectionScreen(computer: "Studio Mac", canWiden: true, selection: .sample, back: say("back"), save: { _ in toast = "Sample: save" })
        case "s131": FingerprintDiffersScreen(linked: "3f9a07c2e51b", actual: "a80d41bc09f7", deny: say("deny"))
        case "s132": ApproveComputerScreen(request: Self.request, link: .noFingerprint, compared: true, back: say("back"), approve: { _ in toast = "Sample: passkey" }, deny: say("deny"))
        case "s133": ApprovedScreen(name: "Studio Mac", back: say("back"), done: say("continue"))
        case "s134": CameraOffScreen(code: .constant("K7Q4 M29X"), back: say("back"), openSettings: say("open Settings"), done: say("continue"))
        case "s135": EnterCodeScreen(code: "K7Q4 M2", problem: "That is not a pairing link or code of this app.", typeAtOnce: true,
                                     back: say("back"), done: { _ in toast = "Sample: continue" }, help: say("show where"))
        case "s139": KeyChangedScreen(computer: "Studio Mac", trusted: "3f9a07c2e51b", now: "a80d41bc09f7", scan: say("scan"), switchComputer: say("switch"))
        case "s140": VerifyKeyScreen(computer: "Studio Mac", fingerprint: "a80d41bc09f7", compared: true, back: say("back"), trust: say("trust"), reject: say("reject"))
        case "s141": VerifyResultScreen(computer: "Studio Mac", results: [.verified, .mismatch, .incomplete, .notFound, .unreachable],
                                        back: say("back"), actionLabel: "Open Studio Mac", action: say("open"))
        case "s142": AccessRevokedScreen(computer: "Studio Mac", askAgain: say("ask again as a new device"), switchComputer: say("switch"))
        case "s143": ComputerGoneScreen(computer: "Studio Mac", pair: say("pair"), computers: say("see computers"))
        case "s144": RefusedScreen(computer: "Studio Mac", reasons: [.requestFailed, .notAccepted, .closed, .accountBlocked], retry: say("try again"), switchComputer: say("switch"))
        default: NewCodesScreen(back: say("back"), generate: say("make codes"), signOut: say("sign out"))
        }
    }

    private static let request = ApproveComputerScreen.Request(code: "K7Q4 M29X", name: "Studio Mac", system: "macOS", fingerprint: "3f9a07c2e51b")
}

extension PhoneSelection {
    static var sample: PhoneSelection {
        var selection = PhoneSelection(
            projects: [
                .init(id: "demo-storefront", name: "storefront", note: "~/code/storefront", shared: true),
                .init(id: "demo-notes", name: "notes-app", note: "~/code/notes-app", shared: true),
                .init(id: "demo-infra", name: "infra", shared: false),
            ],
            monos: [
                .init(id: "demo-pixel", name: "Pixel", note: "Release notes and QA", shared: true),
                .init(id: "demo-relay", name: "Relay", note: "Watches CI and reviews", shared: true),
            ],
            grantedProjects: ["demo-storefront", "demo-notes"], grantedMonos: ["demo-pixel", "demo-relay"])
        selection.shareNewProjects = false
        return selection
    }
}

/// Stands where the camera would be: the sample app has no camera. A made-up pattern, not a code.
private struct SampleCameraView: View {
    var body: some View {
        Canvas { context, size in
            let origin = CGPoint(x: (size.width - 200) / 2, y: 50)
            let ink = GraphicsContext.Shading.color(Color(white: 0.36))
            func square(_ x: CGFloat, _ y: CGFloat, _ side: CGFloat, _ radius: CGFloat) -> Path {
                Path(roundedRect: CGRect(x: origin.x + x, y: origin.y + y, width: side, height: side), cornerRadius: radius)
            }
            for (x, y) in [(0.0, 0.0), (145, 0), (0, 145)] {
                context.stroke(square(x + 4, y + 4, 47, 8), with: ink, lineWidth: 8)
                context.fill(square(x + 17, y + 17, 21, 4), with: ink)
            }
            let columns: [CGFloat] = [0, 15.5, 31, 46.5, 62, 77.5, 93, 108.5, 124, 139.5, 155, 170.5, 186]
            let cells: [[Int]] = [[5, 6, 7, 8], [5, 6], [6, 8], [5, 6, 7], [8], [0, 5, 9, 11], [2, 8, 11, 12], [1, 2, 4, 7, 9, 10, 11], [0, 1, 3, 6, 7, 8, 11, 12],
                                  [5, 7], [5, 6, 9], [5, 6, 8, 9, 11, 12], [5, 6, 8, 9, 10]]
            for (row, filled) in cells.enumerated() {
                for column in filled { context.fill(square(columns[column], columns[row], 12, 3), with: ink) }
            }
        }
    }
}
