import Foundation
import ZptahUI
import ZptahWire

/// Part 3.2 on the real link: what this phone sees of the computer.
extension LinkBackend: SelectionBackend {
    /// Adding needs a passkey ticket, which this app cannot get without the Apple developer program.
    var canWiden: Bool { false }
    var listsInSettings: Bool { true }

    func selection() async throws -> PhoneSelection {
        guard model.confirmed, model.desktopOnline else { throw BackendError("\(store.computer.name) cannot be reached now") }
        let json = try await model.request("device.selection", [:])
        return Wire.selection(json, workspace: model.lastWorkspaceJson.map(JSON.object) ?? [:])
    }

    func save(_ selection: PhoneSelection) async throws {
        let params = Wire.narrowing(selection)
        guard !params.isEmpty else { return }
        guard model.confirmed, model.desktopOnline else { throw BackendError("\(store.computer.name) cannot be reached now") }
        _ = try await model.request("device.selection", params)
        await model.refreshWorkspace()
    }
}
