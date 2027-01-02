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
        let reply = try await readCall("project.git", Wire.projectParams(ref))
        model.gitResumes = reply["detached"] != nil
        return Wire.gitStatus(reply)
    }

    func gitAction(_ ref: ProjectRef, _ action: GitAction, expected: GitExpectation?) async throws -> GitReply {
        let params = Wire.gitActionParams(ref, action, expected: expected)
        do {
            return Wire.gitReply(try await model.gitAction(params, staged: expected?.staged == true))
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
