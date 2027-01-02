import Foundation
import ZptahUI

/// An invented working copy.
extension Samples {
    static let storefront = ProjectRef(projectId: "storefront", name: "storefront", branch: "fix/login-timeout")

    static let projectFolders: [String: [ProjectEntry]] = {
        func dir(_ name: String) -> ProjectEntry { ProjectEntry(name: name, isDirectory: true) }
        func file(_ name: String) -> ProjectEntry { ProjectEntry(name: name, isDirectory: false) }
        return [
            "": [dir("src"), dir("tests"), file("package.json"), file("README.md")],
            "src": [dir("auth"), dir("checkout"), dir("dates")],
            "src/auth": [file("login.tsx"), file("session.ts"), file("token.ts")],
            "src/checkout": [file("cart.ts")],
            "src/dates": [file("format.ts")],
            "tests": [file("login.spec.ts")],
        ]
    }()

    static let sessionFile: ProjectFile = {
        let keyword: UInt32 = 0xC4B5FD, comment: UInt32 = 0x6EE7B7
        let source: [(String, UInt32?)] = [
            ("import { env } from \"../env\"", keyword), ("import { open, keepAlive } from \"./store\"", keyword), ("", nil),
            ("export async function start(user) {", keyword), ("  const session = await open(user)", nil), ("  const ttl = env.SESSION_TTL", nil), ("", nil),
            ("  // Refresh before the session ends", comment), ("  refreshAt(ttl - 60)", nil), ("  keepAlive(session)", nil), ("", nil),
            ("  return session", nil), ("}", nil), ("", nil),
            ("export function refreshAt(seconds) {", keyword), ("  const wait = seconds * 1000", nil), ("  return setTimeout(refresh, wait)", nil), ("}", nil), ("", nil),
            ("export async function refresh() {", keyword), ("  const next = await rotate()", nil), ("  await save(next)", nil), ("  return next", nil), ("}", nil),
        ]
        return ProjectFile(path: "src/auth/session.ts", text: source.map(\.0).joined(separator: "\n"), runs: source.map { [CodeRun($0.0, $0.1)] })
    }()

    static let readme = "# Storefront\n\nThe shop's web app.\n\n- `npm run dev` starts it\n- `npm test` runs the tests\n\n[github.com](https://elsewhere.example/docs)\n\n[Run the setup](shortcuts://run-shortcut?name=setup)"
}

extension SampleBackend: FilesBackend {
    public func projectFolder(_ ref: ProjectRef, path: String) async throws -> [ProjectEntry] {
        Samples.projectFolders[path] ?? []
    }

    public func projectSearch(_ ref: ProjectRef, query: String) async throws -> [FileMatch] {
        ["src/auth/login.tsx", "tests/login.spec.ts", "src/auth/styles/login-form.css"].filter { $0.localizedCaseInsensitiveContains(query) }.map(FileMatch.init)
    }

    public func projectFile(_ ref: ProjectRef, path: String) async throws -> ProjectFile {
        switch path {
        case "infra/data/orders-2023.csv": throw FileFailure.tooLarge(megabytes: 8)
        case "README.md": return ProjectFile(path: path, text: Samples.readme)
        case Samples.sessionFile.path: return Samples.sessionFile
        default: return ProjectFile(path: path, text: "export {}\n")
        }
    }

    public func projectMarks(_ ref: ProjectRef) async throws -> [String: String] {
        ["src/auth/session.ts": "M", "tests/login.spec.ts": "A"]
    }

    /// The states of 4.3.
    func showFiles(_ screen: String) -> Bool {
        let ref = Samples.storefront
        // The tree of the design marks two files.
        if screen == "s66" { sampleChanges = ProjectChanges(branch: ref.branch, files: Array(Samples.changes.files.prefix(2))) }
        func tree() {
            store.project.open(ref)
            store.project.expanded = ["src", "src/auth", "tests"]
            store.path = [.files(.project(ref, tab: .files))]
        }
        switch screen {
        case "s66": tree()
        case "s67": store.path = [.files(.file(ref, path: Samples.sessionFile.path))]
        case "s88": store.path = [.files(.file(ref, path: "infra/data/orders-2023.csv"))]
        case "s202":
            tree()
            store.project.query = "login"
            store.project.focusesSearch = true
        case "s203":
            store.showsStateGallery = true
            store.path = [.files(.file(ref, path: "README.md"))]
        default: return false
        }
        return true
    }
}
