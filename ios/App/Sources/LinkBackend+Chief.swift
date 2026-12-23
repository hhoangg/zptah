import Foundation
import ZptahUI
import ZptahWire

/// Part 3.7 over the link. The computer decides whether a phone may send: `chief.proposal.send` needs control and the
/// computer's own "Send from the web" switch.
extension LinkBackend: ChiefBackend {
    var offersPhoneSelection: Bool { false }

    func chiefProfile() async throws -> ChiefProfile? { Wire.chiefProfile(try await ask("chief.profile", [:])) }

    func chiefCommands() async throws -> ChiefCommands { Wire.chiefCommands(try await ask("chief.proposals", [:])) }

    func chief(_ action: ChiefCommandAction, on proposal: ChiefProposal) async throws -> ChiefProposal {
        var params: [String: Any] = ["proposalId": proposal.id]
        let method: String
        switch action {
        case .send(let instruction):
            method = "chief.proposal.send"
            // The text this phone showed: the computer refuses when it was changed there since.
            params["expectedInstruction"] = proposal.instruction
            if let instruction { params["instruction"] = instruction }
        case .edit(let instruction):
            method = "chief.proposal.edit"
            params["instruction"] = instruction
        case .cancel:
            method = "chief.proposal.cancel"
        }
        let answer = try await ask(method, params)
        guard let answered = (answer["proposal"] as? [String: Any]).flatMap(Wire.chiefProposal) else { throw BackendError("The computer sent no command back") }
        return answered
    }

    func updateChief(_ change: ChiefChange) async throws -> ChiefProfile {
        guard let profile = Wire.chiefProfile(try await ask("chief.update", Wire.chiefParams(change))) else { throw BackendError("The Chief is off") }
        return profile
    }

    func chiefMachineList() async throws -> [ChiefMachine] {
        // An older computer does not know the method: it lists no machines.
        guard let answer = try? await ask("chief.machines", [:]) else { return [] }
        chiefMachines = answer["machines"] as? [[String: Any]] ?? []
        return Wire.chiefMachines(answer, now: Date())
    }
}
