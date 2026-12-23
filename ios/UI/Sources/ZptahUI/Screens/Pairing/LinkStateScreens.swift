import SwiftUI

// S139 to S144: the computer does not let this phone in, or cannot be trusted. None of them has a "trust it anyway".

/// S139.
public struct KeyChangedScreen: View {
    let computer: String
    /// Lowercase hex, cut to what fits a row.
    let trusted: String
    let now: String
    let scan: () -> Void
    let switchComputer: () -> Void

    public init(computer: String, trusted: String, now: String, scan: @escaping () -> Void, switchComputer: @escaping () -> Void) {
        self.computer = computer
        self.trusted = trusted
        self.now = now
        self.scan = scan
        self.switchComputer = switchComputer
    }

    public var body: some View {
        AuthPage(title: computer, subtitle: "Blocked", back: switchComputer, lift: 8) {
            Hero(icon: .shieldAlert, color: Tone.danger, fill: Tone.dangerFill, title: "The key of \(computer) changed",
                 message: "This happens after a reinstall. It can also\nbe someone pretending to be your computer.", size: 80)
                .padding(.top, 19)
            RowGroup([false, true], id: \.self) { current in
                if current {
                    ListRow(icon: .warning, title: "Now", value: grouped(now), valueColor: Tone.danger, iconColor: Tone.danger, trailing: .none)
                } else {
                    ListRow(icon: .keyhole, title: "Trusted before", value: grouped(trusted), trailing: .none)
                }
            }
            .padding(.top, 18)
            Text("On \(computer) open Settings, Devices, Web app and choose Verify on another device. Then scan that code here.")
                .type(.body, Tone.muted).padding(.top, 16)
        } buttons: {
            WideButton(label: "Scan the check code", icon: .qr, action: scan)
            WideButton(label: "Switch computer", variant: .secondary, action: switchComputer)
        }
    }
}

/// S140: the code from the computer matched the key; the person still compares it before the pin is replaced.
public struct VerifyKeyScreen: View {
    let computer: String
    let fingerprint: String
    let back: () -> Void
    let trust: () -> Void
    let reject: () -> Void
    @State private var compared: Bool

    public init(computer: String, fingerprint: String, compared: Bool = false, back: @escaping () -> Void,
                trust: @escaping () -> Void, reject: @escaping () -> Void) {
        self.computer = computer
        self.fingerprint = fingerprint
        _compared = State(initialValue: compared)
        self.back = back
        self.trust = trust
        self.reject = reject
    }

    public var body: some View {
        AuthPage(title: "Verify \(computer)", back: back, lift: 8) {
            VStack(spacing: 0) {
                Icon(.fingerprint, size: 35).foregroundStyle(Tone.accent)
                    .frame(width: 80, height: 80)
                    .background(Tone.accentFill, in: Circle())
                    .accessibilityHidden(true)
                Text("Is this the same on the computer?").type(.title).multilineTextAlignment(.center)
                    .padding(.top, 16).accessibilityAddTraits(.isHeader)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 19)
            FingerprintWell(hex: fingerprint).padding(.top, 16)
            Text("On \(computer) open Settings, Devices, Web app. Compare it group by group.").type(.body, Tone.muted).padding(.top, 16)
            TickRow(title: "This matches my computer", note: "Trust stays off until you tick this", on: $compared).padding(.top, 16)
        } buttons: {
            WideButton(label: "Trust this key", disabled: !compared, action: trust)
            WideButton(label: "It does not match", variant: .destructive, action: reject)
        }
    }
}

/// S141: how checking the key can end.
public struct VerifyResultScreen: View {
    public enum Result: Hashable, Sendable { case verified, mismatch, incomplete, notFound, unreachable }

    let computer: String
    /// One in the app; the design draws them all.
    let results: [Result]
    let back: () -> Void
    let actionLabel: String
    let action: () -> Void

    public init(computer: String, results: [Result], back: @escaping () -> Void, actionLabel: String, action: @escaping () -> Void) {
        self.computer = computer
        self.results = results
        self.back = back
        self.actionLabel = actionLabel
        self.action = action
    }

    public var body: some View {
        AuthPage(title: "Verify \(computer)", back: back, lift: 10) {
            if results.contains(.verified) {
                SectionLabel(title: "When it matches")
                banner(.verified)
            }
            let wrong = results.filter { $0 != .verified }
            if !wrong.isEmpty {
                SectionLabel(title: "When something is wrong").padding(.top, results.contains(.verified) ? 20 : 0)
                VStack(spacing: 12) { ForEach(wrong, id: \.self) { banner($0) } }
            }
        } buttons: {
            WideButton(label: actionLabel, action: action)
        }
    }

    private func banner(_ result: Result) -> Banner {
        switch result {
        case .verified: Banner(icon: .success, title: "\(computer) is verified", subtitle: "This phone trusts the new key.", style: .success)
        case .mismatch: Banner(icon: .shieldAlert, title: "Do not continue", subtitle: "This code does not match the key.", style: .danger)
        case .incomplete: Banner(icon: .link, title: "This link is incomplete", subtitle: "Make a new one on the computer.", style: .warning)
        case .notFound: Banner(icon: .computerOff, title: "Computer not found", subtitle: "It may have been removed.", style: .warning)
        case .unreachable: Banner(icon: .wifiOff, title: "Could not load the key", subtitle: "Check your connection and try again.", style: .danger)
        }
    }
}

/// S142.
public struct AccessRevokedScreen: View {
    let computer: String
    /// `nil` where the passkey check it needs cannot be done.
    var forget: (() -> Void)?
    let switchComputer: () -> Void

    public init(computer: String, forget: (() -> Void)?, switchComputer: @escaping () -> Void) {
        self.computer = computer
        self.forget = forget
        self.switchComputer = switchComputer
    }

    public var body: some View {
        AuthPage(title: computer, subtitle: "No access", back: switchComputer, lift: 8) {
            EmptyState(icon: .keyhole, iconColor: Tone.danger, title: "This phone lost its access",
                       message: forget == nil ? "\(computer) removed it. Nothing from it is kept on this phone." : "\(computer) removed it. The saved copy on this phone was deleted.",
                       spacing: 10)
                .padding(.top, 33)
            SectionLabel(title: "To get access again").padding(.top, 24)
            ConnectSteps(steps: [
                .init(state: .pending, title: "Forget this phone", note: forget == nil ? "In the web app, with your passkey" : "It loses access to every computer"),
                .init(state: .pending, title: "Open \(computer) again", note: "It asks for access as a new device"),
                .init(state: .pending, title: "Compare and confirm", note: "Both fingerprints must match"),
            ])
        } buttons: {
            if let forget { WideButton(label: "Forget this phone", variant: .destructive, action: forget) }
            WideButton(label: "Switch computer", variant: .secondary, action: switchComputer)
        }
    }
}

/// S143.
public struct ComputerGoneScreen: View {
    let computer: String
    var pair: (() -> Void)?
    let computers: () -> Void

    public init(computer: String, pair: (() -> Void)?, computers: @escaping () -> Void) {
        self.computer = computer
        self.pair = pair
        self.computers = computers
    }

    public var body: some View {
        AuthPage(title: computer, back: computers) {
            EmptyState(icon: .computerOff, iconColor: Tone.muted, title: "Not in your account any more",
                       message: "It was removed or revoked.\nPair it again to use it here.", spacing: 10, width: 345)
                .padding(.top, 73)
            VStack(spacing: 10) {
                if let pair { WideButton(label: "Pair a computer", icon: .qr, action: pair) }
                WideButton(label: "See my computers", variant: pair == nil ? .primary : .secondary, action: computers)
            }
            .padding(.top, 24)
        } buttons: { EmptyView() }
    }
}

/// S144.
public struct RefusedScreen: View {
    public enum Reason: Hashable, Sendable {
        case requestFailed, notAccepted, closed, accountBlocked
        /// The server's record of the computer does not add up.
        case badKey
    }

    let computer: String
    let reasons: [Reason]
    let retry: () -> Void
    let switchComputer: () -> Void

    public init(computer: String, reasons: [Reason], retry: @escaping () -> Void, switchComputer: @escaping () -> Void) {
        self.computer = computer
        self.reasons = reasons
        self.retry = retry
        self.switchComputer = switchComputer
    }

    public var body: some View {
        AuthPage(title: computer, back: switchComputer) {
            SectionLabel(title: "When it does not let this phone in")
            VStack(spacing: 12) { ForEach(reasons, id: \.self) { banner($0) } }
            VStack(spacing: 10) {
                WideButton(label: "Try again", icon: .refresh, action: retry)
                WideButton(label: "Switch computer", variant: .secondary, action: switchComputer)
            }
            .padding(.top, 20)
        } buttons: { EmptyView() }
    }

    private func banner(_ reason: Reason) -> Banner {
        switch reason {
        case .requestFailed: Banner(icon: .wifiOff, title: "Access could not be requested", subtitle: "Check your connection and try again.", style: .danger)
        case .notAccepted: Banner(icon: .computerOff, title: "This phone was not accepted", subtitle: "It may be busy or restarting.", style: .warning)
        case .closed: Banner(icon: .keyhole, title: "The connection was closed", subtitle: "Check it, then open it again.", style: .warning)
        case .accountBlocked: Banner(icon: .account, title: "This account is blocked", subtitle: "Ask who runs the server.", style: .danger)
        case .badKey: Banner(icon: .shieldAlert, title: "The computer's key does not add up", subtitle: "The server sent a wrong key. Do not continue.", style: .danger)
        }
    }
}
