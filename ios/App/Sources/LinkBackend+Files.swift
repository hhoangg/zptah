import Foundation
import ZptahUI
import ZptahWire

/// The files of a project over the real link.
extension LinkBackend: FilesBackend {
    func projectFolder(_ ref: ProjectRef, path: String) async throws -> [ProjectEntry] {
        var params = Wire.projectParams(ref)
        if !path.isEmpty { params["path"] = path }
        return Wire.projectEntries(try await fileCall("project.files", params))
    }

    func projectSearch(_ ref: ProjectRef, query: String) async throws -> [FileMatch] {
        var params = Wire.projectParams(ref)
        params["query"] = query
        return Wire.fileMatches(try await fileCall("project.search", params))
    }

    func projectFile(_ ref: ProjectRef, path: String) async throws -> ProjectFile {
        var params = Wire.projectParams(ref)
        params["path"] = path
        guard let file = Wire.projectFileContent(try await fileCall("project.file", params)) else { throw FileFailure.unreadable }
        return file
    }

    func projectMarks(_ ref: ProjectRef) async throws -> [String: String] {
        Wire.changeMarks(try await fileCall("project.changes", Wire.projectParams(ref)))
    }

    private func fileCall(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        do {
            return try await model.request(method, params)
        } catch LinkError.Desktop(let message, let code, _) {
            throw FileFailure.from(code: code ?? "", message: message)
        } catch {
            throw FileFailure.offline
        }
    }
}
