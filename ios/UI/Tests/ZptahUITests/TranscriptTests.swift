import XCTest
@testable import ZptahUI
@testable import ZptahWire

final class TranscriptTests: XCTestCase {
    private func object(_ text: String) throws -> Wire.Object { try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? Wire.Object) }

    func testFlowchart() throws {
        let graph = try FlowGraph.parse("""
        %% a comment
        flowchart LR
          A[Start] --> B{Signed in?}
          B -- yes --> C((Done))
          B -->|no| A
          C -. later .-> D
          style C fill:positive
        """)
        XCTAssertTrue(graph.horizontal)
        XCTAssertEqual(graph.nodes.map(\.label), ["Start", "Signed in?", "Done", "D"])
        XCTAssertEqual(graph.nodes.map(\.shape), [.box, .decision, .box, .box])
        XCTAssertEqual(graph.nodes[2].color, "positive")
        XCTAssertEqual(graph.edges.map(\.label), [nil, "yes", "no", "later"])
        XCTAssertEqual(graph.edges.map(\.dashed), [false, false, false, true])
        XCTAssertEqual(graph.ranks, ["A": 0, "B": 1, "C": 2, "D": 3], "the edge back to A is not counted")
    }

    func testDiagramsThePhoneCannotDraw() {
        func problem(_ source: String) -> FlowGraph.Problem? {
            do { _ = try FlowGraph.parse(source); return nil } catch { return error as? FlowGraph.Problem }
        }
        XCTAssertEqual(problem("sequenceDiagram\n A->>B: hi"), .otherType("sequenceDiagram"))
        XCTAssertEqual(problem("graph TD\n A -->"), .mistake(line: 2, "an arrow has no end"))
        XCTAssertEqual(problem("graph TD\n" + String(repeating: "A --> B\n", count: FlowGraph.maxLines)), .tooLarge)
        XCTAssertEqual(problem(""), .mistake(line: 1, "the diagram is empty"))
    }

    func testMarkdownBlocks() {
        XCTAssertEqual(MarkdownBlock.parse("""
        # Title
        two
        lines

        - one
          2. two
        > said
        > twice
        | a | b |
        |---|:-:|
        | 1 |   |
        ---
        ```swift
        # not a heading
        ```
        """), [
            .heading(level: 1, "Title"), .paragraph("two\nlines"), .item(marker: "•", depth: 0, "one"), .item(marker: "2.", depth: 1, "two"),
            .quote("said\ntwice"), .table([["a", "b"], ["1", ""]]), .rule, .code(language: "swift", "# not a heading"),
        ])
        XCTAssertEqual(MarkdownBlock.parse("```\nopen"), [.code(language: "", "open")], "a fence that is still streaming")
    }

    func testTurnCardsAndFailure() throws {
        let turns = try XCTUnwrap(try object("""
        {"turns":[{"id":"t","items":[
          {"type":"header","id":"h","live":false,"durationMs":5000,"entries":[{"type":"phase","kind":"edit","title":"Changed cart.ts","steps":[{"id":"1","failed":true}]}]},
          {"type":"document","id":"d","documentId":"doc","title":"Plan"},
          {"type":"choices","id":"c","options":["a","b"],"chosen":"b"},
          {"type":"visual","id":"v","title":"Board","tree":null},
          {"type":"sessions","id":"s","sessions":[{"id":"s1","title":"Fix","state":"input"}]},
          {"type":"notice","id":"n","text":"Using a removed provider account","error":true}]}]}
        """)["turns"] as? [Wire.Object])
        let ref = ChatRef(.session, id: "x", title: "X")
        let chat = Wire.chat(turns: turns, speaker: nil, ref: ref, now: Date(timeIntervalSince1970: 0))
        XCTAssertEqual(chat.map(\.content), [
            .document(DocumentCard(ref: DocumentRef(chat: ref, documentId: "doc", title: "Plan", byline: nil), note: "Document")),
            .choices(["a", "b"], chosen: "b"),
            .notice("Board. Open it on the computer.", isError: false),
            .sessions([SessionCardNote(chat: ChatRef(.session, id: "s1", title: "Fix"), note: "Session started by a Mono · Needs input")]),
            .stopped("Stopped after 5s"),
            .failure(Failure(title: "Account unavailable", message: "The account used for this conversation has been removed.", accountGone: true)),
        ], "a turn that failed shows why it stopped in place of its work line")
    }

    func testMetricsOfAFinishedTurn() throws {
        let metrics = Wire.metrics(try object(#"{"durationMs":2000,"completedAt":1800000000000,"metrics":{"inputTokens":10,"outputTokens":116,"cacheHitPercent":90}}"#))
        XCTAssertEqual(metrics?.outputTokens, 116)
        XCTAssertEqual(metrics?.outputSpeed, 58)
        XCTAssertNil(Wire.metrics(try object(#"{"metrics":{"inputTokens":0}}"#)), "nothing was counted")
        XCTAssertNil(Wire.metrics(try object("{}")))
    }

    func testVisualTree() throws {
        let tree = Wire.visual(try object("""
        {"kind":"card","children":[
          {"kind":"stat","label":"Paid","value":"12"},
          {"kind":"hologram"},
          {"kind":"flow","graph":{"direction":"LR","nodes":[{"id":"a"},{"id":"a"},{"label":"no id"}],"edges":[{"from":"a","to":"a"}]}}]}
        """))
        XCTAssertEqual(tree, .group(.card, [
            .stat(label: "Paid", value: "12", detail: nil, delta: nil, color: "ink"),
            .unsupported("hologram"),
            .flow(FlowGraph(horizontal: true, nodes: [.init(id: "a", label: "a")], edges: [.init(from: "a", to: "a")]), title: nil),
        ]))
        var deep: Wire.Object = ["kind": "text"]
        for _ in 0..<20 { deep = ["kind": "column", "children": [deep]] }
        func depth(_ node: VisualNode?) -> Int {
            guard case .group(_, let children) = node else { return 0 }
            return 1 + depth(children.first)
        }
        XCTAssertEqual(depth(Wire.visual(deep)), 12, "a tree that never ends is cut")
    }

    func testDocument() throws {
        XCTAssertEqual(Wire.document(try object(#"{"kind":"html","body":""}"#)).notice, "This is a visual document. Open it on the computer to see it.")
        let long = Wire.document(["body": String(repeating: "word ", count: 500)])
        XCTAssertNil(long.notice)
        XCTAssertEqual(long.readMinutes, 3)
        XCTAssertEqual(Wire.document([:]).notice, "Open this document on the computer to read it.")
    }

    @MainActor func testReplyQuotesTheMessage() {
        XCTAssertEqual(ChatStore.message(" yes \n", replyingTo: nil), "yes")
        XCTAssertEqual(ChatStore.message("yes", replyingTo: "a\nb"), "> a\n> b\n\nyes")
        XCTAssertTrue(ChatStore.message("yes", replyingTo: String(repeating: "x", count: 300)).hasPrefix("> " + String(repeating: "x", count: 280) + "…\n"))
    }

    func testMarksStayOnThePhone() throws {
        let name = "zptah-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        let marks = LocalMarks(defaults: defaults)
        let chat = ChatRef(.mono, id: "m", title: "Pixel")
        marks.setUnread(true, chat)
        marks.setReactions(["item": "❤️"], in: chat)
        XCTAssertTrue(LocalMarks(defaults: defaults).isUnread(chat))
        XCTAssertFalse(marks.isUnread(ChatRef(.session, id: "m", title: "Pixel")))
        XCTAssertEqual(marks.reactions(in: chat), ["item": "❤️"])
        marks.setUnread(false, chat)
        XCTAssertFalse(marks.isUnread(chat))
    }
}
