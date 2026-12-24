import Foundation
import ZptahUI

/// Invented changes of the same working copy.
extension Samples {
    static let loginSpec: [PatchLine] = [
        PatchLine(.context, "test('signs in', async () => {", old: 41, new: 41),
        PatchLine(.add, "  await signIn(user)", new: 42),
        PatchLine(.add, "  await wait(ttl - 30)", new: 43),
        PatchLine(.add, "  expect(active()).toBe(true)", new: 44),
        PatchLine(.context, "})", old: 42, new: 45),
    ]

    static let sessionDiff: [PatchLine] = {
        var lines: [PatchLine] = (1...19).map { number in
            PatchLine(.context, number == 18 ? "export async function start(user) {" : number == 19 ? "  const session = await open(user)" : "", old: number, new: number)
        }
        lines += [
            PatchLine(.del, "  const ttl = 3600", old: 20), PatchLine(.del, "  refreshAt(ttl)", old: 21),
            PatchLine(.add, "  const ttl = env.SESSION_TTL", new: 20), PatchLine(.add, "  // Refresh before it ends", new: 21),
            PatchLine(.add, "  refreshAt(ttl - 60)", new: 22), PatchLine(.add, "  keepAlive(session)", new: 23),
            PatchLine(.context, "  return session", old: 22, new: 24), PatchLine(.context, "}", old: 23, new: 25),
        ]
        lines += (26...59).map { PatchLine(.context, "", old: $0 - 2, new: $0) }
        lines += [
            PatchLine(.context, "export async function refresh() {", old: 58, new: 60),
            PatchLine(.del, "  await save(token)", old: 61),
            PatchLine(.add, "  const next = await rotate()", new: 61), PatchLine(.add, "  await save(next)", new: 62),
            PatchLine(.context, "}", old: 62, new: 63),
        ]
        lines += (64...76).map { PatchLine(.context, "", old: $0 - 1, new: $0) }
        return lines
    }()

    static let changes = ProjectChanges(branch: "fix/login-timeout", files: [
        ChangedFile(path: "src/auth/session.ts", additions: 12, deletions: 4, staged: true, unstaged: false, lines: sessionDiff),
        ChangedFile(path: "tests/login.spec.ts", status: "added", additions: 31, lines: loginSpec),
        ChangedFile(path: "package.json", additions: 1, deletions: 1),
    ])

    static let git = GitStatus(branch: "fix/login-timeout", changedFiles: 3, ahead: 2, aheadOfDefault: 2, pullRequest: GitStatus.PullRequest(number: 128, url: "https://git.example/storefront/pull/128"))
}

extension SampleBackend: ChangesBackend {
    public var canPush: Bool { true }

    public func projectChanges(_ ref: ProjectRef) async throws -> ProjectChanges { sampleChanges }
    public func projectGit(_ ref: ProjectRef) async throws -> GitStatus { sampleGit }

    public func gitAction(_ ref: ProjectRef, _ action: GitAction, expected: GitExpectation?) async throws -> GitReply {
        sampleExpected.append(expected)
        try await Task.sleep(for: delayForVault)
        func stage(_ paths: [String]?, _ on: Bool) {
            for index in sampleChanges.files.indices where paths?.contains(sampleChanges.files[index].path) != false {
                sampleChanges.files[index].staged = on
                sampleChanges.files[index].unstaged = !on
            }
        }
        switch action {
        case .stage(let paths): stage(paths, true)
        case .unstage(let paths): stage(paths, false)
        case .stageAll: stage(nil, true)
        case .unstageAll: stage(nil, false)
        case .generate: return GitReply(message: "Refresh the session earlier")
        case .commit: sampleChanges.files.removeAll(where: \.isStaged)
        case .sync: sampleGit.ahead = 0
        case .pullRequest: break
        }
        return GitReply()
    }

    /// The states of 4.4.
    func showChanges(_ screen: String) -> Bool {
        let project = store.project
        var ref = Samples.storefront
        sampleChanges = Samples.changes
        sampleGit = Samples.git
        func open(_ tab: ProjectTab) {
            project.open(ref)
            project.changes = .value(sampleChanges)
            project.git = .value(sampleGit)
            store.path = [.files(.project(ref, tab: tab))]
        }
        func onMain() {
            ref.branch = "main"
            sampleChanges = ProjectChanges(branch: "main", files: [])
            sampleGit = GitStatus(branch: "main", aheadOfDefault: 0)
        }
        switch screen {
        case "s68": open(.changes)
        case "s69":
            open(.changes)
            project.message = "Refresh the session earlier"
            project.sheet = .commit
        case "s70": open(.git)
        case "s90":
            onMain()
            open(.changes)
        case "s198":
            open(.git)
            project.sheet = .confirm(.sync)
        case "s199":
            onMain()
            sampleGit.ahead = 2
            open(.git)
            project.sheet = .confirm(.sync)
        case "s200":
            store.showsStateGallery = true
            open(.git)
        case "s201":
            project.open(ref)
            project.changes = .value(sampleChanges)
            store.path = [.changes(.diff(ref, path: "src/auth/session.ts"))]
        default: return false
        }
        return true
    }
}
