import SwiftUI

// S12, S18, S22 and S131 to S135: adding a computer to the account. Approving one needs a fresh passkey check, so
// these take values and actions; the real app uses only the parts that need no passkey.

/// S12: a code works once and for ten minutes.
public struct CodeExpiredScreen: View {
    let back: () -> Void
    let scan: () -> Void
    let type: () -> Void

    public init(back: @escaping () -> Void, scan: @escaping () -> Void, type: @escaping () -> Void) {
        self.back = back
        self.scan = scan
        self.type = type
    }

    public var body: some View {
        AuthPage(title: "Pair a computer", back: back, lift: 6) {
            EmptyState(icon: .clock, iconColor: Tone.warning, title: "This code has expired", message: "Pairing codes work once and last 10 minutes. Make a new one on your computer.", spacing: 10, width: 345)
                .padding(.top, 93)
            RowGroup([0, 1], id: \.self) { row in
                if row == 0 {
                    ListRow(icon: .computer, title: "On the computer", subtitle: "Settings, Devices, Web app, Pair", trailing: .none)
                } else {
                    ListRow(icon: .qr, title: "On this phone", subtitle: "Scan the new code or type it", trailing: .none)
                }
            }
            .padding(.top, 26)
        } buttons: {
            WideButton(label: "Scan a new code", icon: .qr, action: scan)
            WideButton(label: "Enter a code", variant: .secondary, action: type)
        }
    }
}

/// S18: the camera, with a box for typing the code instead. `camera` draws what the camera sees.
public struct ScanScreen<Camera: View>: View {
    let title: String
    let message: String
    let fieldLabel: String
    let foot: String
    @Binding var code: String
    let back: () -> Void
    let done: () -> Void
    let camera: Camera

    public init(title: String = "Pair a computer",
                message: String = "On your computer open zptah, then Settings, Devices, Web app, and choose Pair. Point the camera at the code.",
                fieldLabel: String = "Or enter the pairing link or code", foot: String = "Codes work once and expire after 10 minutes.",
                code: Binding<String>, back: @escaping () -> Void, done: @escaping () -> Void, @ViewBuilder camera: () -> Camera) {
        self.title = title
        self.message = message
        self.fieldLabel = fieldLabel
        self.foot = foot
        _code = code
        self.back = back
        self.done = done
        self.camera = camera()
    }

    public var body: some View {
        AuthPage(title: title, back: back, lift: 24) {
            Text(message).type(.body, Tone.muted)
            ZStack {
                camera
                ScanFrame()
            }
            .frame(height: 300)
            .frame(maxWidth: .infinity)
            .background(Tone.surface)
            .clipShape(RoundedRectangle(cornerRadius: Metric.sheetRadius, style: .continuous))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Camera, looking for a code")
            .padding(.top, 14)
            Text(fieldLabel).type(.metaMedium, Tone.muted).padding(.top, 18).padding(.leading, 4)
            TextField("", text: $code)
                .font(.system(size: code.count > 12 ? 17 : 26, weight: .medium, design: .monospaced))
                .multilineTextAlignment(.center)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .onSubmit(done)
                .padding(.horizontal, 16)
                .frame(height: 56)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .accessibilityLabel(fieldLabel)
                .padding(.top, 8)
            Text(foot).type(.meta, Tone.muted).padding(.top, 12)
        } buttons: {
            WideButton(label: "Continue", disabled: code.trimmingCharacters(in: .whitespaces).isEmpty, action: done)
        }
    }
}

/// The corners and the line over the camera.
private struct ScanFrame: View {
    var body: some View {
        ZStack {
            Canvas { context, size in
                let box = CGRect(x: (size.width - 245) / 2, y: 28, width: 245, height: 244)
                for (x, y, dx, dy) in [(box.minX, box.minY, 1.0, 1.0), (box.maxX, box.minY, -1, 1), (box.minX, box.maxY, 1, -1), (box.maxX, box.maxY, -1, -1)] {
                    var path = Path()
                    path.move(to: CGPoint(x: x + dx * 32, y: y))
                    path.addLine(to: CGPoint(x: x, y: y))
                    path.addLine(to: CGPoint(x: x, y: y + dy * 32))
                    context.stroke(path, with: .color(Tone.text), style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round))
                }
            }
            Capsule().fill(Tone.accent).frame(width: 241, height: 2).offset(y: -1)
        }
        .allowsHitTesting(false)
    }
}

/// S134: the camera is off for this app, or there is none.
public struct CameraOffScreen: View {
    let title: String
    let fieldLabel: String
    @Binding var code: String
    let back: () -> Void
    var openSettings: (() -> Void)?
    let done: () -> Void

    public init(title: String = "Pair a computer", fieldLabel: String = "Pairing link or code", code: Binding<String>,
                back: @escaping () -> Void, openSettings: (() -> Void)?, done: @escaping () -> Void) {
        self.title = title
        self.fieldLabel = fieldLabel
        _code = code
        self.back = back
        self.openSettings = openSettings
        self.done = done
    }

    public var body: some View {
        AuthPage(title: title, back: back, lift: 8) {
            EmptyState(icon: .camera, iconColor: Tone.muted, title: "zptah cannot use the camera", message: "Allow it in Settings to scan the code, or type the code instead.", spacing: 10)
                .padding(.top, 43)
            LabeledField(label: fieldLabel, text: $code, verbatim: true).padding(.top, 24)
        } buttons: {
            if let openSettings { WideButton(label: "Open Settings", icon: .settings, action: openSettings) }
            WideButton(label: "Continue with the code", variant: openSettings == nil ? .primary : .secondary,
                       disabled: code.trimmingCharacters(in: .whitespaces).isEmpty, action: done)
        }
    }
}

/// S135: the code typed by hand.
public struct EnterCodeScreen: View {
    @State private var code: String
    let problem: String?
    let back: () -> Void
    let done: (String) -> Void
    let help: () -> Void
    let typeAtOnce: Bool

    public init(code: String = "", problem: String? = nil, typeAtOnce: Bool = false, back: @escaping () -> Void, done: @escaping (String) -> Void, help: @escaping () -> Void) {
        _code = State(initialValue: code)
        self.problem = problem
        self.typeAtOnce = typeAtOnce
        self.back = back
        self.done = done
        self.help = help
    }

    @FocusState private var typing: Bool

    public var body: some View {
        AuthPage(title: "Pair a computer", back: back) {
            Text("Type the 8 characters or paste the link shown on the computer.").type(.body, Tone.muted)
            LabeledField(label: "Pairing link or code", text: $code, error: problem, verbatim: true).focused($typing).padding(.top, 14)
            WideButton(label: "Continue", disabled: code.isEmpty) { done(code) }.padding(.top, 16)
            Button(action: help) { ListRow(icon: .computer, title: "Where is the code?", subtitle: "Settings, Devices, Web app, Pair") }
                .buttonStyle(RowButtonStyle())
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                .padding(.top, 16)
        } buttons: { EmptyView() }
        .task { if typeAtOnce { typing = true } }
    }
}

/// S22 and S132: a computer asks to join the account. The fingerprint comes from the server's record of the request;
/// a link from the computer carries its own, and they have to be equal.
public struct ApproveComputerScreen: View {
    public enum Link: Sendable {
        /// The link's fingerprint is the same.
        case matches
        /// The link has none, so the person compares.
        case noFingerprint
    }

    public struct Request: Sendable {
        public var code: String
        public var name: String
        public var system: String
        public var fingerprint: String
        public init(code: String, name: String, system: String, fingerprint: String) {
            self.code = code
            self.name = name
            self.system = system
            self.fingerprint = fingerprint
        }
    }

    let request: Request
    let link: Link
    /// The computer this could be a new copy of.
    let replaces: String?
    let back: () -> Void
    let approve: (_ replacing: Bool) -> Void
    let deny: () -> Void
    @State private var replacing = false
    @State private var compared: Bool

    public init(request: Request, link: Link, replaces: String? = nil, compared: Bool = false, back: @escaping () -> Void,
                approve: @escaping (Bool) -> Void, deny: @escaping () -> Void) {
        self.request = request
        self.link = link
        self.replaces = replaces
        _compared = State(initialValue: compared)
        self.back = back
        self.approve = approve
        self.deny = deny
    }

    private struct Fact: Hashable {
        let icon: IconName
        let title: String
        let value: String
    }

    private var facts: [Fact] {
        var facts = [Fact(icon: .key, title: "Confirmation code", value: request.code)]
        if link == .noFingerprint { facts.append(Fact(icon: .laptop, title: "Name", value: request.name)) }
        facts.append(Fact(icon: .computer, title: "System", value: request.system))
        facts.append(Fact(icon: .fingerprint, title: "Fingerprint", value: grouped(request.fingerprint)))
        return facts
    }

    public var body: some View {
        AuthPage(title: "Approve this computer?", back: back, lift: 8) {
            if link == .matches {
                Icon(.laptop, size: 36)
                    .frame(width: 80, height: 80)
                    .background(Tone.surface, in: Circle())
                    .frame(maxWidth: .infinity)
                    .padding(.top, 4)
                Text("\(request.name) wants to connect").type(.title).multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.top, 16)
                    .accessibilityAddTraits(.isHeader)
            } else {
                Banner(icon: .warning, title: "This link has no fingerprint", subtitle: "zptah cannot check the key for you.", style: .warning)
            }
            RowGroup(facts, id: \.self) { ListRow(icon: $0.icon, title: $0.title, value: $0.value, trailing: .none) }
                .padding(.top, 16)
            if link == .matches {
                Banner(icon: .success, title: "The fingerprint matches your link", subtitle: "It is the same on the computer.", style: .success).padding(.top, 14)
                if let replaces {
                    SectionLabel(title: "Add it as").padding(.top, 18)
                    RowGroup([false, true], id: \.self) { replacement in
                        Button { replacing = replacement } label: {
                            ListRow(icon: replacement ? .refresh : .add, title: replacement ? "A replacement for \(replaces)" : "A new computer", trailing: .check(replacing == replacement))
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                }
            } else {
                Text("Look at your computer. The code and the fingerprint must be exactly the same there. If anything differs, deny.")
                    .type(.body, Tone.muted).padding(.top, 14)
                TickRow(title: "Both match my computer", note: "Approve stays off until you tick this", on: $compared).padding(.top, 16)
            }
        } buttons: {
            WideButton(label: "Approve with passkey", icon: .fingerprint, disabled: link == .noFingerprint && !compared) { approve(replacing) }
            WideButton(label: "Deny", variant: .destructive, action: deny)
        }
    }
}

/// S131: the link and the server disagree. There is no way to approve from here.
public struct FingerprintDiffersScreen: View {
    let linked: String
    let actual: String
    let deny: () -> Void

    public init(linked: String, actual: String, deny: @escaping () -> Void) {
        self.linked = linked
        self.actual = actual
        self.deny = deny
    }

    public var body: some View {
        AuthPage(title: "Do not approve", back: deny, lift: 10) {
            Hero(icon: .shieldAlert, color: Tone.danger, fill: Tone.dangerFill, title: "The fingerprint is different",
                 message: "The link may have been changed, or it\nbelongs to another computer.", size: 80)
                .padding(.top, 23)
            RowGroup([false, true], id: \.self) { real in
                if real {
                    ListRow(icon: .computer, title: "From the computer", value: grouped(actual), valueColor: Tone.danger, iconColor: Tone.danger, trailing: .none)
                } else {
                    ListRow(icon: .link, title: "In your link", value: grouped(linked), trailing: .none)
                }
            }
            .padding(.top, 20)
            Banner(icon: .warning, title: "Do not approve it", subtitle: "Pair again to make a new code.", style: .danger).padding(.top, 18)
        } buttons: {
            WideButton(label: "Deny and go back", variant: .destructive, action: deny)
        }
    }
}

/// S133: approved; the computer still has to confirm this phone.
public struct ApprovedScreen: View {
    let name: String
    let back: () -> Void
    let done: () -> Void

    public init(name: String, back: @escaping () -> Void, done: @escaping () -> Void) {
        self.name = name
        self.back = back
        self.done = done
    }

    public var body: some View {
        AuthPage(title: "Pair a computer", back: back, lift: 10) {
            Hero(icon: .success, color: Tone.success, fill: Tone.successFill, title: "\(name) is approved",
                 message: "One more step: confirm this phone\nin zptah on the computer.")
                .padding(.top, 33)
            ConnectSteps(steps: [
                .init(state: .done, title: "Approved on this phone"),
                .init(state: .waiting, title: "Confirm on \(name)", note: "A window is open there"),
                .init(state: .pending, title: "Choose what to show"),
            ])
            .padding(.top, 24)
            Banner(icon: .keyhole, title: "New devices start as read only", subtitle: "Choose Control there to send.", style: .info).padding(.top, 18)
        } buttons: {
            WideButton(label: "Continue", action: done)
        }
    }
}
