import SwiftUI
import ZptahShared
import ZptahUI

/// Invented state for the widgets of the design screens and the tests.
public enum SampleWidgets {
    static func ago(_ minutes: Double, from now: Date) -> Date { now.addingTimeInterval(-minutes * 60) }

    public static let monos = [
        WidgetMono(id: "sample-pixel", name: "Pixel", mascot: "ghost", color: 0xF4BF25),
        WidgetMono(id: "sample-relay", name: "Relay", mascot: "robot", color: 0x459CF7),
        WidgetMono(id: "sample-atlas", name: "Atlas", mascot: "invader", color: 0x39C363),
        WidgetMono(id: "sample-scout", name: "Scout", mascot: "dino", color: 0x8B63E9),
    ]

    public static func computer(now: Date = SampleBackend.now, read minutes: Double = 0, online: Bool = true, empty: Bool = false, manySessions: Bool = false, monos: [WidgetMono] = SampleWidgets.monos) -> WidgetComputer {
        func session(_ id: String, _ title: String, _ project: String, _ status: WidgetSession.Status, _ age: Double) -> WidgetSession {
            WidgetSession(id: id, title: title, project: project, status: status, at: ago(age + minutes, from: now))
        }
        var sessions = [
            session("sample-login", "Fix flaky login test", "storefront", .working, 2),
            session("sample-cart", "Rework the empty cart", "storefront", .working, 9),
        ]
        if manySessions {
            sessions.insert(session("sample-dates", "Upgrade the date picker", "storefront", .needsYou, 4), at: 0)
            sessions += [
                session("sample-notes", "Write release notes", "notes-app", .done, 18),
                session("sample-orders", "Import old orders", "infra", .failed, 120),
                session("sample-copy", "Checkout copy", "storefront", .done, 180),
            ]
        }
        let needs = [
            WidgetNeed(id: "sample-login", mono: false, title: "Push to main", detail: "Fix flaky login test · high risk", question: false, at: ago(1, from: now)),
            WidgetNeed(id: "sample-login-question", mono: false, title: "Which login flow to cover?", detail: "Fix flaky login test · question", question: true, at: ago(4, from: now)),
            WidgetNeed(id: "sample-pixel", mono: true, title: "Run npm install", detail: "Pixel · approval", question: false, at: ago(6, from: now)),
        ]
        return WidgetComputer(id: "studio", name: "Studio Mac", online: online, savedAt: ago(minutes, from: now),
                              needs: empty ? [] : needs, sessions: empty ? [] : sessions, monos: monos)
    }

    public static func state(_ computer: WidgetComputer) -> WidgetState {
        WidgetState(paired: [WidgetPaired(id: "studio", name: "Studio Mac"), WidgetPaired(id: "build", name: "build-box", server: true)], computers: [computer])
    }
}

/// The widget screens of the design: the widgets at their size on a page that stands for the home or lock screen.
public struct SampleWidgetScreen: View {
    private let screen: String
    private let now = SampleBackend.now

    public init?(screen: String) {
        guard ["s268", "s269", "s270", "s271", "s272", "s282", "s283", "s284", "s285", "s286", "s287", "s297"].contains(screen) else { return nil }
        self.screen = screen
    }

    private var lock: Bool { ["s272", "s284", "s286", "s297"].contains(screen) }

    public var body: some View {
        ZStack(alignment: .topLeading) {
            Color(hex: lock ? 0x141414 : 0x2A2A2A)
            if lock { lockScreen } else { homeScreen }
        }
        .ignoresSafeArea()
        .preferredColorScheme(.dark)
    }

    // MARK: Widgets

    private func face(_ computer: WidgetComputer?, concealed: Bool = false) -> WidgetFace {
        .of(state: computer.map(SampleWidgets.state), options: WidgetOptions(), computer: nil, now: now, concealed: concealed)
    }

    private func widget(_ subject: WidgetSubject, _ shape: WidgetShape, _ face: WidgetFace, x: CGFloat, y: CGFloat) -> some View {
        let size: CGSize = switch shape {
        case .small: CGSize(width: 158, height: 158)
        case .medium: CGSize(width: 338, height: 158)
        case .large: CGSize(width: 338, height: 354)
        case .rectangular: CGSize(width: 160, height: 64)
        case .circular: CGSize(width: 72, height: 72)
        case .inline: CGSize(width: 390, height: 22)
        }
        return ZptahWidgetView(subject: subject, shape: shape, face: face, now: now)
            .frame(width: size.width, height: size.height)
            .background {
                if shape == .circular { Circle().fill(Color(hex: 0x2A2A2A)) } else if !shape.onLockScreen { RoundedRectangle(cornerRadius: 22, style: .continuous).fill(Color(hex: 0x141414)) }
            }
            .offset(x: x, y: y)
    }

    @ViewBuilder private var homeWidgets: some View {
        let shown = face(SampleWidgets.computer())
        let left: CGFloat = 26
        switch screen {
        case "s268":
            widget(.running, .small, shown, x: left, y: 62)
            widget(.needsYou, .small, shown, x: 206, y: 62)
            widget(.message, .small, shown, x: left, y: 234)
        case "s269":
            widget(.running, .medium, shown, x: left, y: 62)
            widget(.needsYou, .medium, shown, x: left, y: 234)
            widget(.message, .medium, shown, x: left, y: 406)
        case "s270": widget(.overview, .large, shown, x: left, y: 62)
        case "s271": widget(.running, .large, face(SampleWidgets.computer(manySessions: true)), x: left, y: 62)
        case "s282":
            let nothing = face(SampleWidgets.computer(empty: true))
            widget(.running, .small, nothing, x: left, y: 62)
            widget(.needsYou, .small, nothing, x: 206, y: 62)
            widget(.needsYou, .medium, nothing, x: left, y: 234)
            widget(.message, .medium, face(SampleWidgets.computer(monos: [])), x: left, y: 406)
        case "s283":
            let away = face(SampleWidgets.computer(read: 21, online: false))
            widget(.running, .small, away, x: left, y: 62)
            widget(.needsYou, .medium, away, x: left, y: 234)
            widget(.running, .medium, face(SampleWidgets.computer(read: 25)), x: left, y: 406)
        case "s285":
            widget(.running, .small, face(nil), x: left, y: 62)
            widget(.running, .medium, face(nil), x: left, y: 234)
            widget(.running, .medium, .noComputer, x: left, y: 406)
        case "s287":
            let hidden = face(SampleWidgets.computer(), concealed: true)
            widget(.needsYou, .small, hidden, x: left, y: 62)
            widget(.running, .medium, hidden, x: left, y: 234)
        default: EmptyView()
        }
    }

    // MARK: The pages around them

    private var homeScreen: some View {
        let rows: CGFloat? = ["s268", "s287"].contains(screen) ? 414 : ["s270", "s271"].contains(screen) ? 438 : nil
        return ZStack(alignment: .topLeading) {
            if let rows {
                ForEach(0..<12, id: \.self) { index in
                    let x: CGFloat = [28, 119.3, 210.6, 301.9][index % 4]
                    let y = rows + CGFloat(index / 4) * 92
                    if index == 1 {
                        RoundedRectangle(cornerRadius: 15).fill(Color(hex: 0x141414)).frame(width: 60, height: 60)
                            .overlay { SampleMascot().frame(width: 31, height: 31) }.offset(x: x, y: y)
                        Text("zptah").type(.caption).frame(width: 80).offset(x: x - 10, y: y + 64)
                    } else {
                        RoundedRectangle(cornerRadius: 15).fill(Color(hex: 0x323232)).frame(width: 60, height: 60).offset(x: x, y: y)
                        Capsule().fill(Color(hex: 0x323232)).frame(width: 36, height: 6).offset(x: x + 12, y: y + 69)
                    }
                }
            }
            RoundedRectangle(cornerRadius: 32).fill(Color(hex: 0x3A3A3A)).frame(width: 366, height: 88).offset(x: 12, y: 736)
            ForEach(0..<4, id: \.self) { index in
                RoundedRectangle(cornerRadius: 15).fill(Color(hex: 0x323232)).frame(width: 60, height: 60).offset(x: 34 + CGFloat(index) * 87, y: 750)
            }
            homeWidgets
        }
    }

    private var lockScreen: some View {
        ZStack(alignment: .topLeading) {
            Text("Wednesday 23 December").type(.headline, Tone.soft).frame(width: 390).offset(y: 74)
            Text("9:41").font(.system(size: 84, weight: .semibold)).foregroundStyle(Tone.text).frame(width: 390, height: 92).offset(y: 100)
            lockWidgets
            ForEach([(44.0, IconName.flashOff), (296.0, IconName.camera)], id: \.0) { x, icon in
                Circle().fill(Color(hex: 0x2A2A2A)).frame(width: 50, height: 50).overlay { Icon(icon) }.offset(x: x, y: 760)
            }
        }
    }

    @ViewBuilder private var lockWidgets: some View {
        switch screen {
        case "s272":
            let shown = face(SampleWidgets.computer())
            widget(.needsYou, .inline, shown, x: 0, y: 196).multilineTextAlignment(.center)
            widget(.needsYou, .rectangular, shown, x: 20, y: 240)
            widget(.running, .circular, shown, x: 195, y: 236)
            widget(.message, .circular, shown, x: 282, y: 236)
            widget(.running, .rectangular, shown, x: 20, y: 332)
            widget(.needsYou, .circular, shown, x: 195, y: 328)
        case "s284":
            let away = face(SampleWidgets.computer(read: 21, online: false))
            widget(.needsYou, .rectangular, away, x: 20, y: 240)
            widget(.needsYou, .circular, away, x: 195, y: 236)
        case "s286":
            let hidden = face(SampleWidgets.computer(), concealed: true)
            widget(.needsYou, .rectangular, hidden, x: 20, y: 240)
            widget(.needsYou, .circular, hidden, x: 195, y: 236)
        case "s297":
            widget(.needsYou, .rectangular, face(nil), x: 20, y: 240)
            widget(.needsYou, .circular, face(nil), x: 195, y: 236)
        default: EmptyView()
        }
    }
}

/// The yellow ghost of the app icon.
private struct SampleMascot: View {
    private let rows = ["..####..", ".######.", "##.##.##", "########", "########", "########", "########", "#.##.##."]

    var body: some View {
        Canvas { context, size in
            let cell = size.width / 8
            for (y, row) in rows.enumerated() {
                for (x, character) in row.enumerated() where character == "#" {
                    context.fill(Path(CGRect(x: CGFloat(x) * cell, y: CGFloat(y) * cell, width: cell + 0.3, height: cell + 0.3)), with: .color(Color(hex: 0xF4BF25)))
                }
            }
        }
    }
}

extension SampleBackend: WidgetSettingsBackend {
    public func widgetSettings() -> WidgetSettings? { sampleWidgets }

    public func setWidgetOptions(_ options: WidgetOptions) { sampleWidgets.options = options }

    public func refreshWidgets() async { sampleWidgets.refreshedAt = Self.now }

    static var designWidgets: WidgetSettings {
        WidgetSettings(
            options: WidgetOptions(hiddenComputers: ["build"]),
            computers: SampleWidgets.state(SampleWidgets.computer()).paired, monos: SampleWidgets.monos, refreshedAt: now,
            // Drawn for S288; the app leaves these rows out until the Live Activity (5.5) is in.
            liveActivity: .init(shown: true, which: "Started here"))
    }
}
