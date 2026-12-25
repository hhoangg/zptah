import SwiftUI
import ZptahUI

/// The states of part 3.4, one per design screen.
extension SampleBackend {
    /// Puts the app in the state of one design screen, "s05" and on. False for a name it does not know.
    @discardableResult
    public func show(_ screen: String) -> Bool {
        self.screen = screen
        return showTranscript(screen) || showComposer(screen) || showApprovals(screen) || showSessions(screen) || showComputers(screen) || showMonos(screen) || showChief(screen) || showPairing(screen) || showVault(screen) || showFiles(screen) || showChanges(screen) || showPreferences(screen) || showComputerSettings(screen) || showTerminal(screen) || showCloud(screen)
    }

    /// A chat on top of the tabs, in a chosen state.
    func openChat(_ ref: ChatRef, opensAtTop: Bool = true, _ setup: @escaping (ChatStore) -> Void) {
        setups[ref] = { chat in
            chat.opensAtTop = opensAtTop
            setup(chat)
        }
        store.path = [.chat(ref)]
    }

    private func showTranscript(_ screen: String) -> Bool {
        let pixel = Samples.pixel
        let atlas = Samples.atlas
        let login = Samples.login
        switch screen {
        case "s05":
            store.path = [.chat(login), .transcript(.activity(Samples.activity))]
        case "s27":
            openChat(pixel) { chat in
                chat.subtitle = "Online · storefront"
                chat.items = [
                    ChatItem(id: "ask", .user("Is the release ready?")),
                    ChatItem(id: "who", .speaker(name: "Pixel", look: Samples.ghost, time: "9:40")),
                    ChatItem(id: "answer", .text("Yes. All 43 tests pass and the notes are written. I am waiting for your go before I publish.")),
                ]
                chat.sheet = .actions(item: "answer")
            }
        case "s29":
            openChat(atlas) { chat in
                chat.subtitle = "Online · notes-app"
                chat.items = [
                    ChatItem(id: "who", .speaker(name: "Atlas", look: Samples.atlasLook, time: "9:12")),
                    ChatItem(id: "text", .text("Sign-ups grew 18% this week. Most of it came from the new landing page.")),
                    ChatItem(id: "chart", .visual(Samples.signups)),
                    ChatItem(id: "doc", .document(DocumentCard(ref: DocumentRef(chat: atlas, documentId: "growth", title: "Weekly growth report", byline: "Document by Atlas"), note: "Document · 4 min read"))),
                    ChatItem(id: "session", .sessions([SessionCardNote(chat: ChatRef(.session, id: "sample-copy", title: "Tidy the landing page copy"), note: "Session started by Atlas · Done")])),
                    ChatItem(id: "choices", .choices(["Compare with last month", "Share it"])),
                ]
            }
        case "s30":
            store.path = [.chat(pixel), .transcript(.image(FileRef(chat: pixel, path: "checkout.png")))]
        case "s31":
            store.path = [.chat(pixel), .transcript(.document(DocumentRef(chat: pixel, documentId: "release", title: "Release notes 2.4", byline: "Document by Pixel")))]
        case "s38":
            openChat(pixel) { chat in
                chat.subtitle = "Online · storefront"
                let relay = MonoLook(.robot, MonoLook.blue)
                chat.items = [
                    ChatItem(id: "day", .day("Today")),
                    ChatItem(id: "in", .fromMono(MonoNote(from: "Relay", fromLook: relay, to: "Pixel", toLook: Samples.ghost, time: "9:28", text: "The build on main is green. You can publish the notes now."))),
                    ChatItem(id: "who", .speaker(name: "Pixel", look: Samples.ghost, time: "9:29")),
                    ChatItem(id: "text", .text("Relay says the build is green, so I published the 2.4 notes.")),
                    ChatItem(id: "doc", .document(DocumentCard(ref: DocumentRef(chat: pixel, documentId: "release", title: "Release notes 2.4", byline: "Document by Pixel"), note: "Document · 3 min read"))),
                    ChatItem(id: "out", .fromMono(MonoNote(from: "Pixel", fromLook: Samples.ghost, to: "Relay", toLook: relay, time: "9:30", text: "Published. Please watch the error rate for the next hour."))),
                    ChatItem(id: "switch", .monoMessages(on: true)),
                ]
            }
        case "s62":
            openChat(login) { chat in
                chat.subtitle = "storefront · fix/login-timeout"
                chat.isWorking = true
                chat.items = [
                    ChatItem(id: "ask", .user("The login test fails about one run in five. Find out why and fix it.")),
                    ChatItem(id: "text", .text("The test signs in just before the session expires. I moved the refresh earlier and added a test for it.")),
                    ChatItem(id: "live", .live(LiveWork(title: "Working for 2m 4s", steps: [
                        WorkStepRow(id: "1", kind: .read, label: "Read 4 files", note: "0.8s"),
                        WorkStepRow(id: "2", kind: .edit, label: "Edited session.ts", note: "+12 −4"),
                        WorkStepRow(id: "3", kind: .edit, label: "Added login.spec.ts", note: "+31"),
                        WorkStepRow(id: "4", kind: .run, label: "Running npm test", note: "24s"),
                    ]))),
                    ChatItem(id: "changes", .changes([
                        ChangeRow(kind: .changes, note: "fix/login-timeout", stat: "+43 −4"),
                        ChangeRow(kind: .pullRequest, note: "Not created yet"),
                    ])),
                ]
                chat.chips = SessionChips(model: "Sonnet 5.6", access: "Supervised", context: 42)
            }
        case "s154", "s155":
            store.path = [.chat(atlas), .transcript(.html(FileRef(chat: atlas, path: "report.html", byline: "Made by Atlas", showsImages: screen == "s155")))]
        case "s156":
            store.path = [.chat(pixel), .transcript(.diagram(DiagramRef(chat: pixel, title: "Login flow", byline: "Diagram by Pixel", source: Samples.loginDiagram + "\n  style B fill:accent")))]
        case "s157":
            // Two states on one screen, as the design draws them: too large, and a mistake in the source.
            store.path = [.chat(pixel), .transcript(.diagram(DiagramRef(chat: pixel, title: "Login flow", byline: "Diagram by Pixel", source: Samples.loginDiagram + "\n  D --> E" + String(repeating: "\n", count: 520), alsoShows: "Line 4: an arrow has no end.")))]
        case "s160":
            openChat(pixel) { chat in
                chat.subtitle = "Online · storefront"
                chat.items = [
                    ChatItem(id: "who", .speaker(name: "Pixel", look: Samples.ghost, time: "9:32")),
                    ChatItem(id: "text", .text("The guide for the date picker is here.")),
                ]
                chat.sheet = URL(string: "http://docs.example/date-picker/start").map { .link($0) }
            }
        case "s161":
            openChat(login) { chat in
                chat.subtitle = "Failed · storefront"
                chat.items = [
                    ChatItem(id: "ask", .user("Run the tests and fix what fails")),
                    ChatItem(id: "stopped", .stopped("Stopped after 2m 4s")),
                    ChatItem(id: "failed", .failure(Failure(message: "The model did not answer in time."))),
                    ChatItem(id: "caption", .caption("When the account is gone")),
                    ChatItem(id: "account", .failure(Failure(title: "Account unavailable", message: "It was removed from Studio Mac.", accountGone: true, canRetry: true))),
                ]
            }
        case "s162":
            openChat(pixel) { chat in
                chat.subtitle = "Online · storefront"
                chat.items = [
                    ChatItem(id: "who", .speaker(name: "Pixel", look: Samples.ghost, time: "9:32")),
                    ChatItem(id: "text", .text("Both failures are fixed and all 43 tests pass.")),
                ]
                chat.sheet = .metrics(Samples.metrics)
            }
        case "s163":
            openChat(atlas) { chat in
                chat.subtitle = "Online · notes-app"
                chat.items = [
                    ChatItem(id: "who", .speaker(name: "Atlas", look: Samples.atlasLook, time: "9:20")),
                    ChatItem(id: "text", .text("Pick a price and see what changes.")),
                    ChatItem(id: "pricing", .visual(Samples.pricing)),
                ]
                chat.throttled = true
            }
        case "s164":
            let long = ChatRef(.mono, id: "sample-planner", title: "Quarterly planning assistant for the storefront")
            openChat(long) { chat in
                let look = MonoLook(.rocket, Color(hex: 0xF0883E))
                chat.subtitle = "Online · storefront-web-and-mobile-app"
                chat.hasOlder = true
                chat.jumpVisible = true
                chat.items = [
                    ChatItem(id: "day", .day("Today")),
                    ChatItem(id: "ask", .user("Compare the plans of the last four quarters, list what slipped and why, then draft a plan for the next one with owners and dates for each item on the list.")),
                    ChatItem(id: "who", .speaker(name: "Quarterly planning assistant for the storefront", look: look, time: "9:32")),
                    ChatItem(id: "text", .text("Three things slipped twice: the import tool, the new checkout and the date picker. All three waited for the same review.")),
                    ChatItem(id: "doc", .document(DocumentCard(ref: DocumentRef(chat: long, documentId: "plan", title: "Plan for the next quarter, with owners"), note: "Document · 12 min read"))),
                    ChatItem(id: "session", .sessions([SessionCardNote(chat: ChatRef(.session, id: "sample-reviews", title: "Collect the open review requests"), note: "Session started by this Mono · Done")])),
                ]
            }
        default:
            return false
        }
        return true
    }
}

extension SampleBackend: TranscriptBackend {
    public func loadOlder(_ chat: ChatStore) async {
        // S164 keeps showing the wait.
        try? await Task.sleep(for: .seconds(3600))
    }

    public func document(_ ref: DocumentRef) async throws -> DocumentContent {
        DocumentContent(
            markdown: """
            ## What is new

            This release fixes sign-in timeouts and makes checkout easier to use on small screens.

            ### Fixed

            - Long sessions no longer sign you out in the middle of an order.
            - The date picker opens on the right month.

            ### Changed

            - The cart total updates as you edit it.
            - The empty cart now explains what to do next.

            ```
            npm install storefront@2.4.0
            ```
            """,
            files: [.init(path: "CHANGELOG.md", stat: "+38"), .init(path: "src/auth/session.ts", stat: "+12 −4")],
            readMinutes: 3
        )
    }

    public func file(_ ref: FileRef, asset: String?) async throws -> FileContent {
        if ref.name.hasSuffix(".html") {
            if let asset {
                if asset == "map.svg" { throw BackendError("Not loaded") }
                // The page's third picture never arrives, so "Loading image…" stays on it.
                let data = Samples.picture(width: 634, height: 300)
                return FileContent(kind: .image, data: data, size: asset == "landing.png" ? 412 * 1024 : 208 * 1024)
            }
            return FileContent(kind: .html, data: Data(Samples.report.utf8), size: 84 * 1024, assets: ["landing.png", "channels.png", "map.svg"])
        }
        if asset == "thumbnail" { return FileContent(kind: .image, data: Samples.signIn(), size: 24 * 1024) }
        return FileContent(kind: .image, data: Samples.checkout(), size: 1_258_291)
    }

    public func dispatch(_ handler: String, _ value: VisualValue, on visual: VisualCard, in chat: ChatStore) async throws {
        chat.throttled = true
    }
}
