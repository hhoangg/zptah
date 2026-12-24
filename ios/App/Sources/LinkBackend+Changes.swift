import Foundation
import ZptahUI
import ZptahWire

/// Changes and Git over the real link. A push is offered only when the computer says remote devices may.
extension LinkBackend: ChangesBackend {
    var canPush: Bool { (model.desktopState["capabilities"] as? [String])?.contains("gitPush") == true }

    func projectChanges(_ ref: ProjectRef) async throws -> ProjectChanges {
        Wire.projectChanges(try await readCall("project.changes", Wire.projectParams(ref)))
    }

    func projectGit(_ ref: ProjectRef) async throws -> GitStatus {
        Wire.gitStatus(try await readCall("project.git", Wire.projectParams(ref)))
    }

    func gitAction(_ ref: ProjectRef, _ action: GitAction) async throws -> GitReply {
        let params = Wire.gitActionParams(ref, action)
        let computer = model.currentDesktop?.id
        do {
            let reply = try await LongCommand.finish(
                pause: { try await Task.sleep(for: .seconds(1)) },
                stillRunning: { error in
                    if case LinkError.Desktop(let message, _, _) = error { return message == CommandIds.notAnsweredYet }
                    return false
                }
            ) {
                // Another computer must never get the same action.
                guard model.currentDesktop?.id == computer else { throw GitFailure.offline }
                return try await model.request("project.gitAction", params)
            }
            return Wire.gitReply(reply)
        } catch LinkError.Desktop(let message, let code, _) {
            throw GitFailure.from(code: code ?? "", message: message)
        } catch {
            throw GitFailure.offline
        }
    }

    private func readCall(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        do {
            return try await model.request(method, params)
        } catch LinkError.Desktop(let message, let code, _) {
            throw FileFailure.from(code: code ?? "", message: message)
        } catch {
            throw FileFailure.offline
        }
    }
}
