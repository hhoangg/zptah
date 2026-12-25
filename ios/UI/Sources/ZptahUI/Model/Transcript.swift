import Foundation

// The entries of a chat beyond plain text, and what the pages a chat opens show (part 3.4).
// Optional fields are what the computer does not send today: the views leave them out, never fill them in.

public struct TurnMetrics: Hashable, Sendable {
    public var durationMs: Double?
    public var inputTokens: Int?
    public var outputTokens: Int?
    public var cacheReadTokens: Int?
    public var cacheWriteTokens: Int?
    public var cacheHitPercent: Double?
    public var finishedAt: Date?
    /// The computer's own figure, when it gives one.
    public var tokensPerSecond: Int?

    public init(tokensPerSecond: Int? = nil, durationMs: Double? = nil, inputTokens: Int? = nil, outputTokens: Int? = nil, cacheReadTokens: Int? = nil, cacheWriteTokens: Int? = nil, cacheHitPercent: Double? = nil, finishedAt: Date? = nil) {
        self.tokensPerSecond = tokensPerSecond
        self.durationMs = durationMs
        self.inputTokens = inputTokens
        self.outputTokens = outputTokens
        self.cacheReadTokens = cacheReadTokens
        self.cacheWriteTokens = cacheWriteTokens
        self.cacheHitPercent = cacheHitPercent
        self.finishedAt = finishedAt
    }

    /// Output tokens a second, when both numbers are known.
    public var outputSpeed: Int? {
        if let tokensPerSecond { return tokensPerSecond }
        guard let outputTokens, let durationMs, durationMs > 0 else { return nil }
        return Int((Double(outputTokens) / (durationMs / 1000)).rounded())
    }

    public var totalTokens: Int? {
        let parts = [inputTokens, outputTokens].compactMap { $0 }
        return parts.isEmpty ? nil : parts.reduce(0, +)
    }
}

/// One step of a turn's work, as a label. `note` ("0.8s", "+12 −4") only when the computer says.
public struct WorkStepRow: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case read, edit, run, agent, search, other }

    public var id: String
    public var kind: Kind
    public var label: String
    public var note: String?
    public var failed: Bool

    public init(id: String, kind: Kind, label: String, note: String? = nil, failed: Bool = false) {
        self.id = id
        self.kind = kind
        self.label = label
        self.note = note
        self.failed = failed
    }
}

/// The turn that runs now, step by step.
public struct LiveWork: Hashable, Sendable {
    public var title: String
    public var steps: [WorkStepRow]
    /// The turn ended and its steps stay listed.
    public var finished: Bool
    /// The summary line stands under the steps instead of above them.
    public var titleBelow = false

    public init(title: String, steps: [WorkStepRow], finished: Bool = false) {
        self.title = title
        self.steps = steps
        self.finished = finished
    }
}

public struct DiffLine: Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case context, added, removed }

    public var number: Int
    public var kind: Kind
    public var text: String

    public init(_ number: Int, _ kind: Kind, _ text: String) {
        self.number = number
        self.kind = kind
        self.text = text
    }
}

public struct FileDiff: Hashable, Sendable {
    public var path: String
    public var added: Int
    public var removed: Int
    public var lines: [DiffLine]

    public init(path: String, added: Int, removed: Int, lines: [DiffLine]) {
        self.path = path
        self.added = added
        self.removed = removed
        self.lines = lines
    }
}

/// S05: what a turn did.
public struct ActivityDetail: Hashable, Sendable {
    public struct Preview: Hashable, Sendable {
        public var address: String
        public var note: String
        public var image: FileRef?

        public init(address: String, note: String, image: FileRef?) {
            self.address = address
            self.note = note
            self.image = image
        }
    }

    /// "Turn of 9:32 · 12 steps"
    public var subtitle: String
    /// "Worked for 2m 4s"
    public var headline: String
    public var steps: [WorkStepRow]
    /// Diffs and command output are not sent to a phone today: empty from the real link.
    public var files: [FileDiff]
    /// How many files changed, when that is more than the diffs that came.
    public var changedFiles: Int?
    public var commands: [String]
    public var preview: Preview?
    public var metrics: TurnMetrics?

    public init(subtitle: String, headline: String, steps: [WorkStepRow], files: [FileDiff] = [], changedFiles: Int? = nil, commands: [String] = [], preview: Preview? = nil, metrics: TurnMetrics? = nil) {
        self.subtitle = subtitle
        self.headline = headline
        self.steps = steps
        self.files = files
        self.changedFiles = changedFiles
        self.commands = commands
        self.preview = preview
        self.metrics = metrics
    }
}

/// A file named in a chat, opened as an image or a page.
public struct FileRef: Hashable, Sendable {
    public var chat: ChatRef
    public var path: String
    /// "Made by Atlas"
    public var byline: String?
    /// Opens with the list of the page's images, for S155.
    public var showsImages: Bool

    public init(chat: ChatRef, path: String, byline: String? = nil, showsImages: Bool = false) {
        self.chat = chat
        self.path = path
        self.byline = byline
        self.showsImages = showsImages
    }

    public var name: String { String(path.split(separator: "/").last ?? "File") }
}

public struct DocumentRef: Hashable, Sendable {
    public var chat: ChatRef
    public var documentId: String
    public var title: String
    public var byline: String?

    public init(chat: ChatRef, documentId: String, title: String, byline: String? = nil) {
        self.chat = chat
        self.documentId = documentId
        self.title = title
        self.byline = byline
    }
}

public struct DiagramRef: Hashable, Sendable {
    public var chat: ChatRef
    public var title: String
    public var byline: String?
    public var source: String
    /// A second problem shown under a caption; only the sample screen S157, which draws two states, sets it.
    public var alsoShows: String?

    public init(chat: ChatRef, title: String, byline: String? = nil, source: String, alsoShows: String? = nil) {
        self.chat = chat
        self.title = title
        self.byline = byline
        self.source = source
        self.alsoShows = alsoShows
    }
}

public struct DocumentCard: Hashable, Sendable {
    public var ref: DocumentRef
    public var note: String

    public init(ref: DocumentRef, note: String) {
        self.ref = ref
        self.note = note
    }
}

public struct SessionCardNote: Identifiable, Hashable, Sendable {
    public var chat: ChatRef
    public var note: String

    public init(chat: ChatRef, note: String) {
        self.chat = chat
        self.note = note
    }

    public var id: String { chat.id }
}

/// A message between two Monos (S38). Not sent to a phone today.
public struct MonoNote: Hashable, Sendable {
    public var from: String
    public var fromLook: MonoLook
    public var to: String
    public var toLook: MonoLook
    public var time: String
    public var text: String

    public init(from: String, fromLook: MonoLook, to: String, toLook: MonoLook, time: String, text: String) {
        self.from = from
        self.fromLook = fromLook
        self.to = to
        self.toLook = toLook
        self.time = time
        self.text = text
    }
}

public struct Failure: Hashable, Sendable {
    public var title: String
    public var message: String
    /// The account of the conversation is gone: another one has to be picked.
    public var accountGone: Bool
    public var canRetry: Bool

    public init(title: String = "Couldn't continue", message: String, accountGone: Bool = false, canRetry: Bool = false) {
        self.title = title
        self.message = message
        self.accountGone = accountGone
        self.canRetry = canRetry
    }
}

/// A row that leads from a session to its changes or its pull request (part 4.4).
public struct ChangeRow: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case changes, pullRequest }

    public var kind: Kind
    public var note: String
    public var stat: String?
    /// "Pull request #128": a row with its own title stands alone as a card.
    public var title: String?

    public init(kind: Kind, note: String, stat: String? = nil, title: String? = nil) {
        self.title = title
        self.kind = kind
        self.note = note
        self.stat = stat
    }

    public var id: Kind { kind }
}

/// What a session runs with, as short words. A part that is not known is left out.
public struct SessionChips: Hashable, Sendable {
    public var model: String?
    public var access: String?
    /// How full the context window is, 0 to 100.
    public var context: Int?

    public init(model: String? = nil, access: String? = nil, context: Int? = nil) {
        self.model = model
        self.access = access
        self.context = context
    }
}

/// A native visual of the computer: a title-less tree of parts, data only.
public struct VisualCard: Hashable, Sendable {
    public var turnId: String
    public var itemId: String
    public var documentId: String?
    public var tree: VisualNode

    public init(turnId: String, itemId: String, documentId: String?, tree: VisualNode) {
        self.turnId = turnId
        self.itemId = itemId
        self.documentId = documentId
        self.tree = tree
    }
}

/// What a tap on a part of a visual sends.
public enum VisualValue: Hashable, Sendable {
    case none
    case bool(Bool)
    case number(Double)
    case text(String)
}

/// S31
public struct DocumentContent: Hashable, Sendable {
    public struct File: Hashable, Sendable {
        public var path: String
        public var stat: String

        public init(path: String, stat: String) {
            self.path = path
            self.stat = stat
        }
    }

    public var markdown: String
    public var tree: VisualNode?
    /// Why there is nothing to show.
    public var notice: String?
    public var files: [File]
    public var readMinutes: Int?

    public init(markdown: String, tree: VisualNode? = nil, notice: String? = nil, files: [File] = [], readMinutes: Int? = nil) {
        self.markdown = markdown
        self.tree = tree
        self.notice = notice
        self.files = files
        self.readMinutes = readMinutes
    }
}

public struct FileContent: Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case image, html, text, markdown, binary }

    public var kind: Kind
    public var data: Data
    public var size: Int
    /// Pictures an HTML page points at, by the path the page uses.
    public var assets: [String]

    public init(kind: Kind, data: Data, size: Int, assets: [String] = []) {
        self.kind = kind
        self.data = data
        self.size = size
        self.assets = assets
    }
}

/// A sheet over a chat. One at a time.
public enum ChatSheet: Hashable, Identifiable, Sendable {
    case actions(item: String)
    case link(URL)
    case metrics(TurnMetrics)
    case failure(Failure)
    case model
    case context
    case commands
    case wake(WakeRequest)
    case alwaysAllow(ApprovalRequest)

    public var id: Self { self }
}
