import SwiftUI
import UIKit
import ZptahUI

/// The invented activity, visuals, page and pictures of the part 3.4 screens.
extension Samples {
    static let login = ChatRef(.session, id: "sample-login", title: "Fix flaky login test")
    static let atlasLook = MonoLook(.cat, MonoLook.green)

    static let metrics = TurnMetrics(tokensPerSecond: 58, durationMs: 124_000, inputTokens: 12_480, outputTokens: 5_610, cacheReadTokens: 184_000, cacheHitPercent: 91, finishedAt: SampleBackend.now)

    static let activity: ActivityDetail = {
        // The design's "58 tok/s" and "18K tokens" are its own numbers; speed follows from them here.
        ActivityDetail(
            subtitle: "Turn of 9:32 · 12 steps", headline: "Worked for 2m 4s",
            steps: [WorkStepRow(id: "1", kind: .read, label: "Read 4 files"), WorkStepRow(id: "2", kind: .run, label: "Ran npm test")],
            files: [FileDiff(path: "src/auth/session.ts", added: 3, removed: 2, lines: [
                DiffLine(21, .context, "const session = await open(user)"),
                DiffLine(22, .removed, "const ttl = 3600"),
                DiffLine(23, .removed, "refreshAt(ttl)"),
                DiffLine(22, .added, "const ttl = env.SESSION_TTL"),
                DiffLine(23, .added, "refreshAt(ttl - 60)"),
                DiffLine(24, .added, "keepAlive(session)"),
                DiffLine(25, .context, "return session"),
            ])],
            changedFiles: 2,
            commands: ["$ npm test\n\nPASS  session.spec.ts   12 tests\nPASS  login.spec.ts     31 tests\n\n43 passed in 24.1s"],
            preview: .init(address: "localhost:3000/login", note: "Signed in after 0.4 s", image: FileRef(chat: login, path: "login.png")),
            metrics: metrics
        )
    }()

    static let signups = VisualCard(turnId: "t", itemId: "r1", documentId: "v1", tree: .group(.card, [
        .stat(label: "Sign-ups per day", value: "1,284", detail: nil, delta: "+18%", color: "ink"),
        .chart(type: "bar", series: [.init(label: "Sign-ups", values: [46, 58, 52, 74, 88, 64, 96])], labels: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"], height: 96),
    ]))

    static let pricing = VisualCard(turnId: "t", itemId: "r2", documentId: "v2", tree: .group(.card, [
        .text("Pricing check", size: "subtitle", color: "ink"),
        .tabs(labels: ["Free", "Team", "Large"], selected: 1, handler: "plan"),
        .slider(label: "Price per month", value: 24, min: 0, max: 44, step: 1, handler: "price", prefix: "$"),
        .group(.row, [
            .stat(label: "Monthly revenue", value: "$9.6K", detail: "Monthly revenue", delta: nil, color: "ink"),
            .stat(label: "Paying teams", value: "402", detail: "Paying teams", delta: nil, color: "ink"),
        ]),
        .button(label: "Use this price", handler: "use", disabled: false),
    ]))

    static let loginDiagram = """
    flowchart TD
      A[Sign in] --> B[Check token]
      B --> C{Expired?}
      C -- yes --> D[Refresh]
      C -- no --> E[Open Home]
    """

    static let report: String = {
        let bars = [60, 76, 68, 96, 112, 82, 124].map { "<i style=\"height:\($0)px\"></i>" }.joined()
        let rows = [("Landing page", "612"), ("Search", "381"), ("Referrals", "291")].map { "<div class=r><span>\($0.0)</span><b>\($0.1)</b></div>" }.joined()
        return """
        <style>body{margin:0;padding:22px;background:#f2f2f2;color:#111;font:15px/22px -apple-system}
        h1{font-size:22px;line-height:28px;margin:2px 0 6px}small{display:block;color:#666;font-size:13px;line-height:18px}p{font-weight:500;margin:15px 0 26px}
        .c{display:flex;align-items:flex-end;gap:13px;height:130px;border-bottom:1px solid #777;padding:0 4px}
        .c i{flex:1;background:#4c9ef5;border-radius:4px 4px 0 0}
        .r{display:flex;justify-content:space-between;border-bottom:1px solid #999;padding:6.5px 0}.c+.r{padding-top:18px}.r b{font-weight:500}
        .w{margin-top:25px;height:150px;border-radius:10px;background:#919191;display:flex;flex-direction:column;gap:8px;align-items:center;justify-content:center;font-size:13px}</style>
        <h1>Weekly growth</h1><small>15 to 21 December</small>
        <p>Sign-ups grew 18% this week. Most came from the new landing page.</p>
        <div class=c>\(bars)</div>\(rows)<div class=w><svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="#111" stroke-width="1.7"><rect x="3" y="3" width="18" height="18" rx="5"/><circle cx="8.5" cy="8.5" r="1.5"/><path d="M5 20c4-7 8-8 16-3"/></svg>Loading image…</div>
        """
    }()

    @MainActor static func png<V: View>(_ view: V, scale: CGFloat = 3) -> Data {
        let renderer = ImageRenderer(content: view.environment(\.colorScheme, .dark))
        renderer.scale = scale
        return renderer.uiImage?.pngData() ?? Data()
    }

    @MainActor static func picture(width: CGFloat, height: CGFloat) -> Data {
        png(LinearGradient(colors: [Color(hex: 0x2A2A2A), Color(hex: 0x4C9EF5)], startPoint: .topLeading, endPoint: .bottomTrailing).frame(width: width / 2, height: height / 2), scale: 2)
    }

    /// The screenshot of a checkout page that S30 shows.
    @MainActor static func checkout() -> Data {
        func item(_ name: String, _ price: String) -> some View {
            HStack(spacing: 12) {
                Icon(.gift, size: 22).foregroundStyle(Tone.soft)
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).font(.system(size: 15, weight: .medium)).foregroundStyle(Tone.text)
                    Text(price).font(.system(size: 13)).foregroundStyle(Tone.muted)
                }
                Spacer()
            }
            .padding(.horizontal, 12)
            .frame(height: 60)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
        func line(_ name: String, _ value: String) -> some View {
            HStack { Text(name).foregroundStyle(Tone.muted); Spacer(); Text(value).foregroundStyle(Tone.text) }.font(.system(size: 13))
        }
        return png(
            VStack(alignment: .leading, spacing: 10) {
                Text("Checkout").font(.system(size: 17, weight: .semibold)).foregroundStyle(Tone.text).padding(.horizontal, 4).padding(.vertical, 6)
                item("Canvas tote", "$24.00")
                item("Enamel mug", "$14.00")
                VStack(spacing: 10) { line("Subtotal", "$38.00"); line("Shipping", "$5.00") }.padding(.horizontal, 4).padding(.top, 10)
                Rectangle().fill(Tone.border).frame(height: 1)
                HStack { Text("Total"); Spacer(); Text("$43.00") }.font(.system(size: 17, weight: .semibold)).foregroundStyle(Tone.text).padding(.horizontal, 4)
                Spacer()
                Text("Place order").font(.system(size: 16, weight: .semibold)).foregroundStyle(Tone.accent)
                    .frame(maxWidth: .infinity).frame(height: 44)
                    .background(Tone.accentFill, in: Capsule())
                    .padding(6)
                    .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Tone.danger, lineWidth: 1))
            }
            .padding(14)
            .frame(width: 241, height: 492)
            .background(Color(hex: 0x131313), in: RoundedRectangle(cornerRadius: 24, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
        )
    }

    /// The thumbnail of a sign-in page on S05.
    @MainActor static func signIn() -> Data {
        png(
            VStack(alignment: .leading, spacing: 6) {
                Text("Sign in").font(.system(size: 15, weight: .medium)).foregroundStyle(Tone.text)
                RoundedRectangle(cornerRadius: 5).fill(Tone.raised).frame(height: 18)
                RoundedRectangle(cornerRadius: 5).fill(Tone.raised).frame(height: 18)
                Text("Continue").font(.system(size: 11, weight: .medium)).foregroundStyle(Tone.inverse).frame(maxWidth: .infinity).frame(height: 18).background(Tone.accent, in: RoundedRectangle(cornerRadius: 5))
            }
            .padding(13)
            .frame(width: 170, height: 111)
            .background(Color(hex: 0x131313))
        )
    }
}
