import Foundation
import Observation

/// What a shell printed, kept as plain lines. It is untrusted: the only escape codes that do anything are colours,
/// erasing and a new screen. The rest, with links, titles and clipboard writes (OSC 8, 0, 52), is dropped unread.
public struct TerminalBuffer: Equatable, Sendable {
    public enum Ink: Int, Sendable { case plain, black, red, green, yellow, blue, magenta, cyan, white, dim }

    public struct Cell: Equatable, Sendable {
        public var character: Character
        public var ink: Ink
    }

    public static let lineLimit = 2000
    public static let columnLimit = 500

    public private(set) var lines: [[Cell]] = [[]]
    /// The program asked for pasted text to be marked as pasted (DEC mode 2004).
    public private(set) var bracketedPaste = false
    private var column = 0
    private var ink = Ink.plain
    private enum Escape: Equatable { case none, start, control(String), string, stringEnd, skip }
    /// An escape code can arrive in two parts.
    private var escape = Escape.none

    public init() {}

    public var text: String { lines.map { String($0.map(\.character)) }.joined(separator: "\n") }

    public mutating func feed(_ output: String) {
        for scalar in output.unicodeScalars { feed(scalar) }
    }

    private mutating func feed(_ scalar: Unicode.Scalar) {
        switch escape {
        case .start:
            switch scalar {
            case "[": escape = .control("")
            // OSC, DCS, SOS, PM and APC carry text up to their end mark.
            case "]", "P", "X", "^", "_": escape = .string
            case "(", ")", "#": escape = .skip
            default: escape = .none
            }
        case .control(let parameters):
            if (0x40...0x7E).contains(scalar.value) {
                escape = .none
                control(parameters, Character(scalar))
            } else {
                escape = parameters.count < 64 ? .control(parameters + String(Character(scalar))) : .none
            }
        case .string:
            if scalar == "\u{07}" || scalar == "\u{9C}" { escape = .none } else if scalar == "\u{1B}" { escape = .stringEnd }
        case .stringEnd:
            escape = scalar == "\\" ? .none : .string
        case .skip:
            escape = .none
        case .none:
            switch scalar {
            case "\u{1B}": escape = .start
            case "\n": newLine()
            case "\r": column = 0
            case "\u{08}": column = max(0, column - 1)
            case "\t": for _ in 0..<(8 - column % 8) { put(" ") }
            default:
                // Other control characters, and the marks that reorder or hide text.
                let category = scalar.properties.generalCategory
                if category != .control, category != .format { put(Character(scalar)) }
            }
        }
    }

    private mutating func put(_ character: Character) {
        if column >= Self.columnLimit { newLine() }
        let at = lines.count - 1
        while lines[at].count < column { lines[at].append(Cell(character: " ", ink: .plain)) }
        let cell = Cell(character: character, ink: ink)
        if column < lines[at].count { lines[at][column] = cell } else { lines[at].append(cell) }
        column += 1
    }

    private mutating func newLine() {
        lines.append([])
        column = 0
        if lines.count > Self.lineLimit { lines.removeFirst(lines.count - Self.lineLimit) }
    }

    private mutating func control(_ parameters: String, _ command: Character) {
        let numbers = parameters.split(separator: ";", omittingEmptySubsequences: false).map { Int($0) ?? 0 }
        switch command {
        case "m":
            for number in numbers {
                switch number {
                case 0, 39: ink = .plain
                case 2, 90: ink = .dim
                case 30...37: ink = Ink(rawValue: number - 29) ?? .plain
                case 91...97: ink = Ink(rawValue: number - 89) ?? .plain
                default: break
                }
            }
        case "h" where parameters == "?2004": bracketedPaste = true
        case "l" where parameters == "?2004": bracketedPaste = false
        case "K":
            let at = lines.count - 1
            if column < lines[at].count { lines[at].removeSubrange(column...) }
        case "J" where numbers.first == 2 || numbers.first == 3:
            lines = [[]]
            column = 0
        default:
            break
        }
    }
}

public struct TerminalInfo: Identifiable, Equatable, Sendable {
    public enum Status: Equatable, Sendable {
        case connected, reconnecting, ended
    }

    public var id: String
    public var project: String
    public var number: Int
    public var status: Status
    /// "Working · npm test", "Idle for 15 minutes".
    public var note: String
    /// Why it ended, said on its own page.
    public var reason: String

    public init(id: String, project: String, number: Int = 1, status: Status = .connected, note: String = "", reason: String = "") {
        self.id = id
        self.project = project
        self.number = number
        self.status = status
        self.note = note
        self.reason = reason
    }
}

/// S206: why no terminal opened.
public enum TerminalRefusal: Error, Hashable, CaseIterable, Sendable {
    case passkeyCancelled, tooMany, readOnly, off, folder, noAnswer
}

/// The terminals on screen. Nothing of it is written to disk, and closing one drops what it printed.
@MainActor @Observable public final class TerminalState {
    public var terminals: [TerminalInfo] = [] {
        // What was typed for a connection that is gone is never sent over a new one.
        didSet { for id in queues.keys where !isLive(id) { drop(id) } }
    }
    /// Keys on their way, one after the other for each terminal.
    @ObservationIgnored private var queues: [String: Task<Void, Never>] = [:]
    /// Text of several lines that waits for a yes, since each line would run.
    public var pasting: String?
    public private(set) var buffers: [String: TerminalBuffer] = [:]
    public var refusal: TerminalRefusal?
    /// The id of the terminal a sheet asks about.
    public var closing: String?
    public var busy = false

    public init() {}

    public func output(_ text: String, of id: String) {
        guard terminals.contains(where: { $0.id == id }) else { return }
        buffers[id, default: TerminalBuffer()].feed(text)
    }

    public func isLive(_ id: String) -> Bool { terminals.first { $0.id == id }?.status == .connected }

    /// Sends after what was typed before it, and only while the terminal is live.
    func enqueue(_ id: String, _ send: @escaping @MainActor () async -> Void) {
        guard isLive(id) else { return }
        let before = queues[id]
        queues[id] = Task { [weak self] in
            await before?.value
            guard !Task.isCancelled, self?.isLive(id) == true else { return }
            await send()
        }
    }

    private func drop(_ id: String) {
        queues.removeValue(forKey: id)?.cancel()
    }

    public func remove(_ id: String) {
        drop(id)
        terminals.removeAll { $0.id == id }
        buffers[id] = nil
    }

    public func wipe() {
        terminals = []
        buffers = [:]
        pasting = nil
        refusal = nil
        closing = nil
        busy = false
    }
}
