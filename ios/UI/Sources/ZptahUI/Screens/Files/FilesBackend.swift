import Foundation

/// What the Files pages ask of the computer. Every read is refused there for hidden files and paths outside the
/// working copy.
@MainActor public protocol FilesBackend: Backend {
    func projectFolder(_ ref: ProjectRef, path: String) async throws -> [ProjectEntry]
    func projectSearch(_ ref: ProjectRef, query: String) async throws -> [FileMatch]
    func projectFile(_ ref: ProjectRef, path: String) async throws -> ProjectFile
    /// The status letter of each changed file, by path.
    func projectMarks(_ ref: ProjectRef) async throws -> [String: String]
}

extension AppStore {
    public var filesBackend: (any FilesBackend)? { backend as? any FilesBackend }

    private func failure(_ error: any Error) -> FileFailure { error as? FileFailure ?? .unreadable }

    /// Reads a folder. What is on screen stays through a failed read.
    func loadFolder(_ ref: ProjectRef, _ path: String) async {
        // Asked for by a walk over folders of a project that is not open any more.
        guard project.ref == ref else { return }
        guard let backend = filesBackend, computer.status == .online else {
            if project.folders[path]?.value == nil { project.folders[path] = .failed(.offline) }
            return
        }
        if project.folders[path]?.value == nil { project.folders[path] = .loading }
        do {
            let entries = try await backend.projectFolder(ref, path: path)
            if project.ref == ref { project.folders[path] = .value(entries) }
        } catch {
            if project.ref == ref, project.folders[path]?.value == nil { project.folders[path] = .failed(failure(error)) }
        }
    }

    /// The root, the open folders and the status letters.
    func refreshFiles(_ ref: ProjectRef) async {
        await loadFolder(ref, "")
        for path in project.expanded.sorted() { await loadFolder(ref, path) }
        // Where changes are read too, the letters come with them.
        if changesBackend == nil, let marks = try? await filesBackend?.projectMarks(ref), project.ref == ref { project.marks = marks }
    }

    func searchFiles(_ ref: ProjectRef, _ query: String) async {
        guard let backend = filesBackend else { return }
        project.matches = .loading
        do {
            let matches = try await backend.projectSearch(ref, query: query)
            if project.ref == ref, project.query == query { project.matches = .value(matches) }
        } catch {
            if project.ref == ref, project.query == query { project.matches = .failed(failure(error)) }
        }
    }
}
