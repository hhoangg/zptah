import Foundation
import ZptahUI

/// The states of part 3.7.
extension SampleBackend {
    func showChief(_ screen: String) -> Bool {
        store.chief = Samples.chiefRow
        switch screen {
        case "s37":
            store.chiefCommands = Samples.chatCommands
            openChat(ChatRef(.mono, id: Chief.id, title: "Chief")) { chat in
                chat.items = [
                    ChatItem(id: "ask", .user("Ask Pixel to publish the notes when the build is green")),
                    ChatItem(id: "who", .speaker(name: "Chief", look: Samples.chiefRow.look, time: "9:44")),
                    ChatItem(id: "say", .text("Ready. Check the command before it goes out.")),
                ]
            }
        case "s169":
            store.chiefCommands = Samples.commands
            store.path = [.chief(.commands)]
        case "s170": store.path = [.chief(.details)]
        case "s171": store.path = [.chief(.machines)]
        case "s172":
            chiefIsOff = true
            store.path = [.chief(.details)]
        default:
            return false
        }
        return true
    }
}

extension Samples {
    static let chatCommands = ChiefCommands(proposals: [
        ChiefProposal(id: "c1", via: "Pixel", project: "notes-app", instruction: "Publish the 2.4 release notes once the build on main is green.",
                      note: "Pixel is busy and will take it after its current turn.", state: "awaitingOwner", open: true),
        ChiefProposal(id: "c2", via: nil, startsSession: true, project: "storefront", instruction: "Upgrade the date picker and run the browser tests.", state: "sent"),
    ], openCount: 1, allowsSend: true)

    static let commands = ChiefCommands(proposals: [
        ChiefProposal(id: "d1", via: "Pixel", sessionNumber: 12, sessionTitle: "Release", project: "storefront", instruction: "Rename the release and post the notes.",
                      note: "Waking the cloud sandbox costs money.", state: "awaitingOwner", open: true),
        ChiefProposal(id: "d2", via: nil, sessionNumber: 9, sessionTitle: "Import", project: "infra", instruction: "Run the import again with the new file.",
                      note: "Waits for the current turn.", state: "queuedInSession"),
        ChiefProposal(id: "d3", via: "Relay", sessionNumber: 4, sessionTitle: "Build", project: "storefront", instruction: "Merge the date picker.",
                      note: "The desktop refused it: the session is read only.", state: "refused"),
        ChiefProposal(id: "d4", via: "Atlas", sessionNumber: 2, sessionTitle: "Notes", project: "notes-app", instruction: "Send the weekly report.",
                      note: "The session was deleted.", state: "failed"),
        ChiefProposal(id: "d5", via: "Pixel", sessionNumber: 8, sessionTitle: "Copy", project: "storefront", instruction: "Shorten the checkout copy.", state: "sent"),
    ], openCount: 1, allowsSend: true)

    static let chiefProfile = ChiefProfile(
        name: "Chief", look: MonoLook(.rocket, MonoLook.orange), status: "Idle", allowsSend: true, tellsWhenDelivered: true,
        runsWithTitle: "Account", runsWith: "Work"
    )

    static let machines = [
        ChiefMachine(
            id: "build", name: "build-box", isServer: true, note: "Monos as of 9:12", state: "Can command", tone: .good,
            monos: [.init(id: "ledger", name: "Ledger", line: "Checks the nightly import", working: true, look: MonoLook(.frog, MonoLook.teal), age: "now")],
            sessions: [
                .init(id: "1", title: "Nightly import", place: "infra", busy: true, age: "4m"),
                .init(id: "2", title: "Clean old exports", place: "infra · main", busy: false, age: "2h"),
            ]
        ),
        ChiefMachine(
            id: "office", name: "Office PC", note: "Last seen yesterday 18:20", state: "Offline", tone: .neutral,
            monos: [.init(id: "scout", name: "Scout", line: "No messages yet", working: false, look: MonoLook(.dino, MonoLook.violet), age: "1d")]
        ),
    ]
}

extension SampleBackend: ChiefBackend {
    public var offersPhoneSelection: Bool { true }

    public func chiefProfile() async throws -> ChiefProfile? { chiefIsOff ? nil : Samples.chiefProfile }

    public func chiefCommands() async throws -> ChiefCommands { store.chiefCommands ?? Samples.chatCommands }

    public func chief(_ action: ChiefCommandAction, on proposal: ChiefProposal) async throws -> ChiefProposal {
        var answered = proposal
        switch action {
        case .send(let text): answered.instruction = text ?? answered.instruction; answered.state = "sent"; answered.open = false; answered.note = nil
        case .edit(let text): answered.instruction = text
        case .cancel: answered.state = "cancelled"; answered.open = false; answered.note = nil
        }
        if var commands = store.chiefCommands, let at = commands.proposals.firstIndex(where: { $0.id == answered.id }) {
            commands.proposals[at] = answered
            commands.openCount = commands.proposals.filter(\.open).count
            store.chiefCommands = commands
        }
        return answered
    }

    public func updateChief(_ change: ChiefChange) async throws -> ChiefProfile {
        var profile = Samples.chiefProfile
        switch change {
        case .name(let name): profile.name = name
        case .look(let look): profile.look = look
        case .model(let model): profile.model = model
        case .tellsWhenDelivered(let on): profile.tellsWhenDelivered = on
        }
        return profile
    }

    public func chiefMachineList() async throws -> [ChiefMachine] { Samples.machines }
}
