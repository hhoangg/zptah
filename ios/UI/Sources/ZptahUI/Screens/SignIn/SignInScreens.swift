import SwiftUI

/// Why a sign-in did not work.
public enum SignInProblem: Hashable, Sendable {
    case cancelled
    case unknownPasskey
    case blocked
    case unreachable
    /// `minutes` until it may be tried again, when the server says.
    case tooMany(minutes: Int?)
    /// Anything else, in the server's or the system's words.
    case other(String)

    var banner: (icon: IconName, title: String, subtitle: String, warns: Bool) {
        switch self {
        case .cancelled: (.fingerprint, "Sign-in was cancelled", "Try again when you are ready.", true)
        case .unknownPasskey: (.key, "That passkey was not recognised", "Try again or use a recovery code.", false)
        case .blocked: (.keyhole, "This account is blocked", "Ask who runs the server to unblock it.", false)
        case .unreachable: (.wifiOff, "Cannot reach zptah", "Check your connection and try again.", false)
        case .tooMany(let minutes):
            (.hourglass, "Too many requests", minutes.map { "Try again in \($0) \($0 == 1 ? "minute" : "minutes")." } ?? "Try again in a few minutes.", true)
        case .other(let message): (.warning, "Sign-in did not work", message, false)
        }
    }
}

/// S21, and S122 after a sign-out.
public struct SignInScreen: View {
    let busy: Bool
    let signedOut: Bool
    let lastAccount: String?
    /// Says where accounts are made and recovered when this app cannot.
    let note: String?
    /// What the sign-out that led here could not do.
    let notice: String?
    let signIn: () -> Void
    let createAccount: () -> Void
    let recover: () -> Void
    let settings: (() -> Void)?

    public init(busy: Bool = false, signedOut: Bool = false, lastAccount: String? = nil, note: String? = nil, notice: String? = nil,
                signIn: @escaping () -> Void, createAccount: @escaping () -> Void, recover: @escaping () -> Void, settings: (() -> Void)? = nil) {
        self.busy = busy
        self.signedOut = signedOut
        self.lastAccount = lastAccount
        self.note = note
        self.notice = notice
        self.signIn = signIn
        self.createAccount = createAccount
        self.recover = recover
        self.settings = settings
    }

    public var body: some View {
        AuthPage(lift: signedOut ? 0 : 54) {
            if signedOut {
                Banner(icon: .logout, title: "You were signed out", subtitle: "Sign in to go back to your chat.", style: .warning).padding(.top, 15)
            }
            VStack(spacing: 0) {
                PixelMono(MonoLook(.ghost, MonoLook.yellow), size: 80).accessibilityHidden(true)
                Text("Sign in to zptah").type(signedOut ? .title : .display).padding(.top, signedOut ? 26 : 32).accessibilityAddTraits(.isHeader)
                Text(signedOut ? "The copy saved on this phone was removed.\nIt loads again from your computer." : "Use the passkey saved on this device.")
                    .type(.body, Tone.muted).padding(.top, 8)
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.top, signedOut ? 46 : 103)
            if signedOut {
                if let lastAccount {
                    Card { ListRow(icon: .account, title: "Last account", value: lastAccount, trailing: .none) }.padding(.top, 24)
                }
            } else {
                Card {
                    ListRow(icon: .computer, title: "Your computer does the work", subtitle: "This phone only shows and steers it", trailing: .none)
                    RowDivider()
                    ListRow(icon: .keyhole, title: "Encrypted between your devices", subtitle: "The relay cannot read your chats", trailing: .none)
                }
                .padding(.top, 40)
            }
            if let notice { Banner(icon: .warning, title: "Not all of it is done", subtitle: notice, style: .warning).padding(.top, 14) }
            if let note { FootNote(note).padding(.top, 14).padding(.horizontal, 4) }
        } buttons: {
            WideButton(label: busy ? "Signing in…" : "Sign in with passkey", icon: .fingerprint, disabled: busy, action: signIn)
            if signedOut {
                WideButton(label: "Lost your passkey?", variant: .secondary, action: recover)
                WideButton(label: "Create an account with an invite", variant: .ghost, action: createAccount)
            } else {
                WideButton(label: "Create an account with an invite", variant: .secondary, action: createAccount)
                Button("Lost your passkey?", action: recover).buttonStyle(PillButtonStyle(variant: .ghost)).padding(.top, -4)
            }
        }
        .overlay(alignment: .topTrailing) {
            if let settings { GlassIconButton(icon: .settings, label: "Server and settings", action: settings).padding(.trailing, Metric.margin) }
        }
    }
}

/// S118: what a sign-in that did not work says, and the other ways in.
public struct SignInProblemScreen: View {
    let problems: [SignInProblem]
    let busy: Bool
    let back: () -> Void
    let retry: () -> Void
    let recover: () -> Void
    let createAccount: () -> Void

    public init(problems: [SignInProblem], busy: Bool = false, back: @escaping () -> Void, retry: @escaping () -> Void,
                recover: @escaping () -> Void, createAccount: @escaping () -> Void) {
        self.problems = problems
        self.busy = busy
        self.back = back
        self.retry = retry
        self.recover = recover
        self.createAccount = createAccount
    }

    public var body: some View {
        AuthPage(title: "Sign in", back: back, lift: 10) {
            Text("After you tap Sign in with passkey").type(.metaMedium, Tone.muted).padding(.horizontal, 4)
            VStack(spacing: 12) {
                ForEach(problems, id: \.self) { problem in
                    let banner = problem.banner
                    Banner(icon: banner.icon, title: banner.title, subtitle: banner.subtitle, style: banner.warns ? .warning : .danger)
                }
            }
            .padding(.top, 8)
            Text("Other ways in").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 20)
            Card {
                Button(action: recover) { ListRow(icon: .key, title: "Use a recovery code") }.buttonStyle(RowButtonStyle())
                RowDivider()
                Button(action: createAccount) { ListRow(icon: .ticket, title: "Create an account") }.buttonStyle(RowButtonStyle())
            }
            .padding(.top, 8)
        } buttons: {
            WideButton(label: busy ? "Signing in…" : "Try again", icon: .fingerprint, disabled: busy, action: retry)
        }
    }
}

/// S114 and S115.
public struct RegisterScreen: View {
    public struct Problems: Hashable, Sendable {
        public var invite = false
        public var handle = false
        public var cancelled = false
        public init(invite: Bool = false, handle: Bool = false, cancelled: Bool = false) {
            self.invite = invite
            self.handle = handle
            self.cancelled = cancelled
        }
    }

    @State private var invite: String
    @State private var handle: String
    @State private var displayName: String
    let problems: Problems
    let back: () -> Void
    let create: (_ invite: String, _ handle: String, _ displayName: String) -> Void

    public init(invite: String = "", handle: String = "", displayName: String = "", problems: Problems = Problems(),
                back: @escaping () -> Void, create: @escaping (String, String, String) -> Void) {
        _invite = State(initialValue: invite)
        _handle = State(initialValue: handle)
        _displayName = State(initialValue: displayName)
        self.problems = problems
        self.back = back
        self.create = create
    }

    public var body: some View {
        AuthPage(title: "Create your account", back: back) {
            if problems.invite {
                Banner(icon: .warning, title: "This invite is not valid", subtitle: "Ask for a new link.", style: .danger).padding(.bottom, 16)
            } else {
                Text("zptah is invite only. You sign in with a passkey, there is no password.").type(.body, Tone.muted).padding(.bottom, 14)
            }
            VStack(alignment: .leading, spacing: 14) {
                LabeledField(label: "Invite code", text: $invite, hint: "Filled in when you open the invite link.",
                             error: problems.invite ? "Used, expired or revoked." : nil, verbatim: true)
                LabeledField(label: "Handle", text: $handle, hint: "3 to 32 lowercase letters, digits, - or _. It cannot change.",
                             error: problems.handle ? "Use 3 to 32 lowercase letters, digits, - or _." : nil, verbatim: true)
                LabeledField(label: "Display name", text: $displayName)
            }
            if problems.cancelled {
                Banner(icon: .fingerprint, title: "Passkey creation was cancelled", subtitle: "Press Create passkey to try again.", style: .warning)
                    .padding(.top, 18)
            }
        } buttons: {
            WideButton(label: "Create passkey", icon: .fingerprint, disabled: invite.isEmpty || !validHandle || displayName.isEmpty) {
                create(invite, handle, displayName)
            }
            // A page that shows what was wrong keeps its button, so the picture is of the state it describes.
            WideButton(label: "I have an account", variant: .secondary, action: back)
        }
    }

    private var validHandle: Bool { handle.wholeMatch(of: #/[a-z0-9_-]{3,32}/#) != nil || problems.handle }
}

/// S116: the codes, shown once. They are never kept, logged or put anywhere but the pasteboard or a file the user picks.
public struct RecoveryCodesScreen: View {
    let codes: [String]
    let back: (() -> Void)?
    let copy: () -> Void
    let save: () -> Void
    let done: () -> Void
    @State private var saved: Bool
    @State private var copied = false
    @Environment(\.scenePhase) private var phase

    public init(codes: [String], saved: Bool = false, back: (() -> Void)? = nil, copy: @escaping () -> Void, save: @escaping () -> Void, done: @escaping () -> Void) {
        self.codes = codes
        _saved = State(initialValue: saved)
        self.back = back
        self.copy = copy
        self.save = save
        self.done = done
    }

    public var body: some View {
        AuthPage(title: "Save your recovery codes", back: back) {
            Text("They are the only way back in if you lose every passkey. Each code works once.").type(.body, Tone.muted)
            Banner(icon: .eye, title: "Shown only once", subtitle: "zptah cannot show them again.", style: .warning).padding(.top, 14)
            LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible())], alignment: .leading, spacing: 17) {
                ForEach(Array(codes.enumerated()), id: \.offset) { index, code in
                    HStack(spacing: 14) {
                        Text("\(index + 1)").type(.code, Tone.muted).fixedSize().frame(width: 16, alignment: .trailing)
                        Text(code).type(.code).lineLimit(1).minimumScaleFactor(0.7).privacySensitive()
                            .opacity(phase == .active ? 1 : 0)
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 16)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .padding(.top, 14)
            HStack(spacing: 9) {
                Button(copied ? "Copied" : "Copy") { copy(); copied = true }.buttonStyle(PillButtonStyle(variant: .secondary))
                Button("Save as file", action: save).buttonStyle(PillButtonStyle(variant: .secondary))
            }
            .padding(.top, 12)
            Card { SwitchRow(icon: .success, title: "I saved these codes", iconColor: Tone.success, isOn: $saved) }.padding(.top, 16)
        } buttons: {
            WideButton(label: "Continue", disabled: !saved, action: done)
        }
    }
}

/// S117.
public struct SecondPasskeyScreen: View {
    let back: () -> Void
    let add: () -> Void
    let skip: () -> Void

    public init(back: @escaping () -> Void, add: @escaping () -> Void, skip: @escaping () -> Void) {
        self.back = back
        self.add = add
        self.skip = skip
    }

    public var body: some View {
        AuthPage(title: "Your account", back: back) {
            Hero(icon: .fingerprint, color: Tone.accent, fill: Tone.accentFill, title: "Add a second passkey",
                 message: "A passkey on another device keeps you\nfrom being locked out.")
                .padding(.top, 63)
            Card {
                ListRow(icon: .phone, title: "This phone", subtitle: "Your first passkey", trailing: .check(true))
                RowDivider()
                ListRow(icon: .laptop, title: "Another device", subtitle: "Tablet, laptop or security key", trailing: .none)
            }
            .padding(.top, 24)
        } buttons: {
            WideButton(label: "Add a second passkey", icon: .fingerprint, action: add)
            WideButton(label: "Skip for now", variant: .ghost, action: skip)
        }
    }
}

/// S119.
public struct RecoverScreen: View {
    @State private var handle: String
    @State private var code: String
    let back: () -> Void
    let recover: (_ handle: String, _ code: String) -> Void

    public init(handle: String = "", code: String = "", back: @escaping () -> Void, recover: @escaping (String, String) -> Void) {
        _handle = State(initialValue: handle)
        _code = State(initialValue: code)
        self.back = back
        self.recover = recover
    }

    public var body: some View {
        AuthPage(title: "Recover your account", back: back) {
            Text("Enter your handle and one of your recovery codes. You add a new passkey next.").type(.body, Tone.muted)
            LabeledField(label: "Handle", text: $handle, verbatim: true).padding(.top, 14)
            LabeledField(label: "Recovery code", text: $code, hint: "Spaces, dashes and lower case are fine.", verbatim: true, code: true).padding(.top, 14)
            WideButton(label: "Recover account", disabled: handle.isEmpty || code.isEmpty) { recover(handle, code) }.padding(.top, 16)
        } buttons: {
            EmptyView()
        }
    }
}

/// S120.
public struct RecoverPasskeyScreen: View {
    let back: () -> Void
    let add: () -> Void
    let cancel: () -> Void

    public init(back: @escaping () -> Void, add: @escaping () -> Void, cancel: @escaping () -> Void) {
        self.back = back
        self.add = add
        self.cancel = cancel
    }

    public var body: some View {
        AuthPage(title: "Recover your account", back: back) {
            Hero(icon: .success, color: Tone.success, fill: Tone.successFill, title: "Your recovery code worked",
                 message: "Add a passkey on this phone,\nthen sign in with it.")
                .padding(.top, 63)
            Banner(icon: .timer, title: "Open for 30 minutes", subtitle: "Nothing else opens until it is done.", style: .info).padding(.top, 26)
        } buttons: {
            WideButton(label: "Add a passkey", icon: .fingerprint, action: add)
            WideButton(label: "Cancel and sign out", variant: .secondary, action: cancel)
        }
    }
}

/// S121.
public struct NewCodesScreen: View {
    let busy: Bool
    let problem: String?
    let back: (() -> Void)?
    let generate: () -> Void
    let signOut: () -> Void

    public init(busy: Bool = false, problem: String? = nil, back: (() -> Void)? = nil, generate: @escaping () -> Void, signOut: @escaping () -> Void) {
        self.busy = busy
        self.problem = problem
        self.back = back
        self.generate = generate
        self.signOut = signOut
    }

    public var body: some View {
        AuthPage(title: "Your account", back: back) {
            Hero(icon: .key, color: Tone.warning, fill: Tone.warningFill, title: "Get new recovery codes",
                 message: "Only a few codes may be left. Create\na new set and save it to continue.")
                .padding(.top, 43)
            Card {
                ListRow(icon: .cancelCircle, title: "Old codes stop working", subtitle: "As soon as the new ones are made", trailing: .none)
                RowDivider()
                ListRow(icon: .chat, title: "Your chats are safe", subtitle: "They open again after this step", trailing: .none)
            }
            .padding(.top, 26)
            if let problem { Banner(icon: .warning, title: "Could not make new codes", subtitle: problem, style: .danger).padding(.top, 14) }
        } buttons: {
            WideButton(label: busy ? "Working…" : "Generate codes", icon: .fingerprint, disabled: busy, action: generate)
            WideButton(label: "Sign out", variant: .secondary, action: signOut)
        }
    }
}
