import Foundation
import ZptahUI

/// The cloud of part 4.6. No instance exists and nothing bills; every name is made up.
extension SampleBackend: CloudBackend {
    public var offersCloud: Bool { true }
    public var canMoveSessions: Bool { true }
    public var canWithdrawMove: Bool { true }

    /// For the UI tests: nothing starts or stops, so the page reads once and then only when something asks it to.
    public func sampleCloudHoldsStill() { sampleCloud.instances.removeAll(where: \.moving) }

    public func cloudInstances() async throws -> CloudList {
        cloudReads += 1
        if sampleCloudTakes != .zero { try await Task.sleep(for: sampleCloudTakes) }
        if let sampleCloudFailure { throw BackendError(sampleCloudFailure) }
        if !sampleCloudAnswers.isEmpty { return sampleCloudAnswers.removeFirst() }
        var list = sampleCloud
        if let until = sampleCloudLoadingUntil, Date() < until { list.loading = true }
        if sampleCloudStoppedElsewhere {
            list.instances = list.instances.map { var instance = $0; instance.state = .stopped; return instance }
        }
        return list
    }

    public func stop(instance: CloudInstance) async throws -> String? {
        if let at = sampleCloud.instances.firstIndex(where: { $0.id == instance.id }) { sampleCloud.instances[at].stopReport = .stopping }
        return nil
    }

    public func stop(session: String) async throws -> String? { nil }

    public func resume(session: String) async throws {
        if let at = sampleCloud.instances.firstIndex(where: { $0.sessions.contains { $0.id == session } }) { sampleCloud.instances[at].state = .starting }
    }

    public func retryStart(session: String) async throws {}
    public func keepRunning(session: String) async throws {}
    public func moveToCloud(session: String, kind: String?) async throws {}
    public func cancelMove(session: String) async throws {}
    public func moveToLocal(session: String) async throws {}
    public func forgetMove(session: String) {}

    public func cloudSettings() async throws -> CloudSettingsInfo { sampleCloudSettings }

    public func change(_ change: CloudSettingsChange) async throws -> CloudSettingsInfo {
        switch change {
        case .copySetup(let on, _): sampleCloudSettings.copySetup = on
        case .copyInstructions(let on): sampleCloudSettings.copyInstructions = on
        case .project(let project, _):
            if let at = sampleCloudSettings.projects.firstIndex(where: { $0.id == project.id }) { sampleCloudSettings.projects[at] = project }
        }
        return sampleCloudSettings
    }

    static let samplePlan = RemovalPlan(id: "plan", accountId: "team", name: "demo-team", projects: ["storefront", "notes-app"], live: ["sandbox-notes"])

    public func removalPlan(account: CloudSettingsInfo.Account) async throws -> RemovalPlan {
        account.id == "team" ? Self.samplePlan : RemovalPlan(id: "old", accountId: account.id, name: account.name, projects: [])
    }

    public func remove(_ plan: RemovalPlan, deleteSandboxes: Bool) async throws -> RemovalPlan? {
        sampleCloudSettings.accounts.removeAll { $0.id == plan.accountId }
        return nil
    }

    /// The states of part 4.6, by design screen.
    func showCloud(_ screen: String) -> Bool {
        let state = store.cloud
        func page(_ routes: CloudRoute...) {
            store.tab = .settings
            store.path = routes.map { .cloud($0) }
        }
        /// A chat on a cloud instance, as the design draws it.
        func chat(_ title: String, _ place: String, _ message: String, answer: Bool = true, setup: @escaping (ChatStore) -> Void = { _ in }) {
            let ref = ChatRef(.session, id: "cloud-\(screen)", title: title)
            setups[ref] = { chat in
                var items = [ChatItem(id: "u", .user(message))]
                if answer { items.append(ChatItem(id: "a", .text("The notes are ready. I grouped them into fixes and changes."))) }
                chat.items = items
                chat.subtitle = place
                chat.cloudInstance = place.hasSuffix("codespace") ? "GitHub Codespace" : "Docker sandbox"
                setup(chat)
            }
            // The header's menu belongs to a session the computer listed.
            store.sessions.append(SessionSummary(id: ref.id, title: title, project: String(place.prefix { $0 != " " }), place: "cloud", status: .idle, at: Date()))
            store.path = [.chat(ref)]
        }
        func notes(place: String = "notes-app · Docker sandbox", answer: Bool = true, setup: @escaping (ChatStore) -> Void = { _ in }) {
            chat("Write release notes", place, "Write the notes for 2.4", answer: answer, setup: setup)
        }
        func move(_ current: Int, failed: Bool = false) -> SessionCloud {
            var steps = SessionCloud.moveSteps.enumerated().map { index, step in
                CloudStep(step.0, step.1, index < current ? .done : index == current ? (failed ? .failed : .running) : .waiting,
                          note: failed && index == current ? "The reason is on \(store.computer.name)" : nil,
                          time: index < current ? ["4s", "9s", "41s"][min(index, 2)] : nil)
            }
            if failed { for at in steps.indices where at > current { steps[at].status = .waiting } }
            return SessionCloud(kind: "sandbox", state: .starting, move: steps)
        }
        func back(_ phase: MoveBack.Phase, _ steps: [CloudStep]) -> MoveBack { MoveBack(phase: phase, steps: steps) }
        let confirmed = CloudStep("confirm", "Confirmed on Studio Mac", .done, time: "9:42")
        let wake = CloudStep("wake", "Wake the instance", .done, time: "24s")

        switch screen {
        case "s73": page(.instances)
        case "s74":
            let steps = SessionCloud.startupSteps.enumerated().map { index, step in
                CloudStep(step.0, step.1, index < 3 ? .done : index == 3 ? .running : .waiting, time: index < 4 ? ["8s", "21s", "1m 05s", "14s"][index] : nil)
            }
            chat("Import old orders", "infra · GitHub codespace", "Import the 2023 orders into the new table", answer: false) {
                $0.cloud = SessionCloud(kind: "codespace", state: .starting, startup: steps, eta: "About 2 min left")
            }
        case "s189":
            let steps = [CloudStep("create", "Create the instance", .done, time: "8s"), CloudStep("buildContainer", "Build the container", .done, time: "1m 05s"),
                         CloudStep("blockingCommands", "Run setup commands", .failed, note: "npm install: no space left", time: "2m 10s"),
                         CloudStep("openProject", "Open the project", .waiting)]
            chat("Import old orders", "infra · GitHub codespace", "Import the 2023 orders", answer: false) {
                $0.cloud = SessionCloud(kind: "codespace", state: .unavailable, startup: steps, startupError: "A setup command ended with an error.", kept: true)
            }
        case "s91":
            state.sheet = .move(session: "cloud-s91", project: Samples.projects.first?.id ?? "", title: "Fix flaky login test")
            chat("Fix flaky login test", "storefront · fix/login-timeout", "The login test fails about one run in five.", answer: false)
        case "s177": notes(); state.sheet = .moveBack(session: "cloud-s177")
        case "s178":
            let waiting = back(.waiting, [
                CloudStep("asked", "Asked from this phone", .done, time: "9:41"), CloudStep("confirm", "Confirm on Studio Mac", .attention, note: "Nothing is copied before that"),
                CloudStep("bring", "Bring the work back", .waiting), CloudStep("continue", "Continue on Studio Mac", .waiting),
            ])
            notes { $0.moveBack = waiting }
        case "s179":
            let moving = back(.moving, [
                confirmed, wake, CloudStep("copy", "Copy the conversation", .running, note: "212 of 340 messages", time: "11s"),
                CloudStep("restore", "Restore the code", .waiting), CloudStep("continue", "Continue on Studio Mac", .waiting),
            ])
            notes { $0.moveBack = moving }
        case "s180":
            store.showsStateGallery = true
            notes(place: "notes-app · Studio Mac") { $0.moveBack = MoveBack(phase: .done, branch: "notes/release-2.4", changes: "+38 −2", instanceDeleted: true) }
        case "s181":
            let failed = back(.failed, [
                confirmed, wake, CloudStep("copy", "Copy the conversation", .failed, note: "The connection was lost", time: "1m 02s"),
                CloudStep("restore", "Restore the code", .waiting),
            ])
            notes { $0.moveBack = failed }
        case "s182": store.showsStateGallery = true; notes { $0.cloudGallery = .refusals }
        case "s183": let cloud = move(3); notes(place: "notes-app · Studio Mac", answer: false) { $0.cloud = cloud }
        case "s184": let cloud = move(2, failed: true); notes(place: "notes-app · Studio Mac", answer: false) { $0.cloud = cloud }
        case "s185":
            let cloud = move(3)
            notes(place: "notes-app · Studio Mac", answer: false) { $0.cloud = cloud }
            state.sheet = .cancelMove(session: "cloud-s185")
        case "s186": store.showsStateGallery = true; notes { $0.cloudGallery = .bars; $0.cloud = SessionCloud(kind: "sandbox", state: .available) }
        case "s188":
            store.showsStateGallery = true
            let stops = Calendar.current.date(bySettingHour: 10, minute: 15, second: 0, of: Date())
            notes { $0.cloud = SessionCloud(kind: "sandbox", state: .available, stopsAt: stops); $0.cloudGallery = .stopRequested }
        case "s207":
            sampleCloud.instances = [sampleCloud.instances[0]]
            state.sheet = .stop(sampleCloud.instances[0])
            page(.instances)
        case "s208":
            sampleCloud.instances = [sampleCloud.instances[2]]
            state.sheet = .resume(sampleCloud.instances[0])
            page(.instances)
        case "s209":
            sampleCloud = CloudList(instances: [])
            store.showsStateGallery = true
            page(.instances)
        case "s229": store.showsStateGallery = true; page(.settings)
        case "s230": store.showsStateGallery = true; page(.projectDefaults(projectId: "infra"))
        case "s231":
            sampleCloudSettings.accounts = [sampleCloudSettings.accounts[0]]
            sampleCloudSettings.projects = []
            state.sheet = .remove(Self.samplePlan)
            page(.settings)
        default: return false
        }
        return true
    }
}
