import SwiftUI
import ZptahUI

// The three pages of the design that are a specification for the app, not places in it: where a tap goes (S225), the
// banners (S234) and the Dynamic Island (S277). Only the sample app shows them; they draw what it hands in.

/// S225. The rows are the table the app routes by.
public struct TapDestinationsPage: View {
    public init() {}

    private static let rows: [(IconName, String, String)] = [
        (.shield, "Approval of a session", "Opens Approval detail, S53"),
        (.alert, "Question of a session", "Opens the question, S56"),
        (.success, "Agent finished", "Opens the session chat, S62"),
        (.chat, "Mono message or question", "Opens the Mono chat, S04"),
        (.globe, "Browser step or payment", "Opens S173, S54 or S55"),
        (.link, "Chief delivery", "Opens the session it went to, S62"),
        (.bell, "Test, or unreadable", "Opens Notifications, S77"),
    ]

    public var body: some View {
        SpecPage(title: "Where a tap goes", subtitle: "Spec for the app") {
            VStack(spacing: 0) {
                ForEach(Array(Self.rows.enumerated()), id: \.offset) { index, row in
                    HStack(spacing: 14) {
                        Icon(row.0)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(row.1).type(.row)
                            Text(row.2).type(.meta, Tone.muted)
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 16)
                    .frame(minHeight: 66)
                    .overlay(alignment: .top) { if index > 0 { Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset) } }
                    .accessibilityElement(children: .combine)
                }
            }
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            Text("Signed out: sign in first (S122), then the same place opens. No access: S142. Offline: the saved copy, S09.")
                .type(.meta, Tone.muted).padding(.top, 20)
        }
    }
}

/// S234: the words of each kind, as `NotificationText` writes them.
public struct BannerKindsPage: View {
    let kinds: [(String, NotificationPayload)]
    public init(_ kinds: [(String, NotificationPayload)]) { self.kinds = kinds }

    public var body: some View {
        SpecPage(title: "Banners", subtitle: "Spec for the app") {
            ForEach(Array(kinds.enumerated()), id: \.offset) { index, kind in
                Text(kind.0).type(.meta, Tone.muted).padding(.leading, 4).padding(.top, index == 0 ? 0 : 12).padding(.bottom, 8)
                banner(kind.1).padding(.horizontal, -4)
            }
        }
    }

    private func banner(_ payload: NotificationPayload) -> some View {
        let words = NotificationText.alert(payload)
        let held = HeldNotification.words(payload, signedIn: true, canControl: true, now: Date())
        return HStack(alignment: .top, spacing: 12) {
            Icon(held.icon, size: 20).foregroundStyle(Color(hex: held.tint))
                .frame(width: 42, height: 42)
                .background(Tone.background, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
            VStack(alignment: .leading, spacing: 2) {
                Text(words.title).type(.row).lineLimit(1)
                Text(words.body).type(.meta, Tone.soft).lineLimit(2)
            }
            .padding(.top, 3)
            Spacer(minLength: 8)
            Text("now").type(.caption, Tone.muted)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 19)
        .background(Color(hex: 0x2A2A2A), in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

/// S277: the compact and minimal views of each phase, drawn by the same code as the island's.
public struct IslandPage: View {
    let turns: [(String, String, TurnActivityParts)]
    public init(_ turns: [(String, String, TurnActivityParts)]) { self.turns = turns }

    public var body: some View {
        SpecPage(title: "Dynamic Island", subtitle: "Compact and minimal") {
            ForEach(Array(turns.enumerated()), id: \.offset) { index, turn in
                Text(turn.0).type(.meta, Tone.muted).padding(.leading, 4).padding(.top, index == 0 ? 6 : 16).padding(.bottom, 9)
                VStack(alignment: .leading, spacing: 14) {
                    HStack {
                        HStack {
                            turn.2.mark.frame(width: 20, height: 20)
                            Spacer()
                            turn.2.word
                        }
                        .padding(.horizontal, 14)
                        .frame(width: 232, height: 37)
                        .background(Tone.background, in: Capsule())
                        Spacer()
                        turn.2.minimal.frame(width: 37, height: 37).background(Tone.background, in: Circle())
                    }
                    Text(turn.1).type(.meta, Tone.soft)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 17)
                .background(Color(hex: 0x2A2A2A), in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            }
            Text("Minimal shows when another app uses the island too.").type(.meta, Tone.muted).padding(.top, 16)
        }
    }
}

private struct SpecPage<Content: View>: View {
    let title: String
    let subtitle: String
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) { content }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Metric.margin)
                .padding(.top, 8)
        }
        .safeAreaInset(edge: .top, spacing: 0) { PageHeader(title: title, subtitle: subtitle) }
        .background(Tone.background.ignoresSafeArea())
        .foregroundStyle(Tone.text)
        .preferredColorScheme(.dark)
    }
}
