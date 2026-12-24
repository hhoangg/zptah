import Foundation
import ZptahUI

/// The computer settings of part 4.7. Every value here is made up.
extension SampleBackend: ComputerSettingsBackend {
    public var computerKey: String { "sample" }
    public var canUsePasskeyForDevices: Bool { true }

    public func computerSummary() async -> ComputerSummary {
        ComputerSummary(computerId: Samples.computers.first?.id, os: "macOS", fingerprint: "3f9a 07c2 e51b", healthNote: "Memory 94%", updateVersion: "0.58.0",
                        projectsShared: "2 of 3", devicesToConfirm: 1, allowedActions: 4, linkedComputers: 2)
    }

    public func devices() async throws -> DeviceList { sampleDevices }

    public func confirm(device: DeviceAccess) async throws {
        if let at = sampleDevices.devices.firstIndex(where: { $0.id == device.id }) { sampleDevices.devices[at].access = .read }
    }

    public func deny(device: DeviceAccess) async throws { sampleDevices.devices.removeAll { $0.id == device.id } }
    public func revoke(device: DeviceAccess) async throws { sampleDevices.devices.removeAll { $0.id == device.id } }

    public func lowerToReadOnly() async throws {
        if let at = sampleDevices.devices.firstIndex(where: \.current) { sampleDevices.devices[at].access = .read }
        store.computer.canControl = false
    }

    public func usageAccounts(refresh: Bool) async throws -> [UsageAccount] {
        let now = Samples.ago(minutes: 1)
        func meters(_ five: Int, _ fiveReset: String, _ week: Int, _ weekReset: String) -> [UsageAccount.Meter] {
            [.init(title: "5-hour limit", percent: five, reset: fiveReset), .init(title: "Weekly limit", percent: week, reset: weekReset)]
        }
        return [
            UsageAccount(id: "work", provider: "Claude", name: "Work", isDefault: true, inUse: true, updatedAt: now,
                         meters: meters(42, "resets 3:16 PM", 61, "resets Monday")),
            UsageAccount(id: "personal", provider: "Claude", name: "Personal", updatedAt: Samples.ago(minutes: 60), stale: true,
                         meters: meters(12, "resets 2:00 PM", 91, "resets tomorrow")),
            UsageAccount(id: "team", provider: "Codex", name: "Team", inUse: true, updatedAt: now,
                         meters: meters(28, "resets 4:40 PM", 83, "resets Sunday")),
        ]
    }

    static let sampleRunning = [
        RunningSession(id: "one", title: "Fix flaky login test", note: "storefront · fix/login-timeout", age: "2m"),
        RunningSession(id: "two", title: "Rework the empty cart", note: "storefront · feat/empty-cart", age: "9m"),
    ]

    public func updateStatus() async throws -> UpdateStatus {
        UpdateStatus(current: "0.57.1", latest: "0.58.0", available: true, running: Self.sampleRunning)
    }

    public func update(confirmed: Bool) async throws -> UpdateAnswer { .updating }
    public func reconnect() {}
    public func forgetComputer() async throws { store.toast = "Sample data has no computer to forget" }
    public func revokeComputer() async throws { store.toast = "Sample data has no account" }

    public func diagnostics() async -> BugReport.Diagnostics {
        .init(app: "zptah for phones 0.4.0", desktop: "0.57.1, macOS", link: "connected", errors: ["9:38 changes.list timed out", "9:39 changes.list ok"])
    }

    public func integrations() async throws -> Integrations? {
        Integrations(
            slack: [.init("Slack workspace", note: "Listening for replies", value: "Connected"),
                    .init("Dot", note: "Needs a permission in Slack", value: "Waiting", waiting: true)],
            threads: [.init("Review the checkout copy", note: "Pixel to Dot · last reply 9:20", value: "2 replies"),
                      .init("Release 2.4 is out", note: "Relay to #releases", value: "Sent")],
            sites: [.init("staging.example", note: "All Monos", value: "Trusted"), .init("docs.example", note: "Atlas only", value: "Trusted")]
        )
    }

    /// The states of part 4.7, by design screen.
    func showComputerSettings(_ screen: String) -> Bool {
        let state = store.computerSettings
        func page(_ routes: ComputerSettingsRoute...) {
            store.tab = .settings
            store.path = routes.map { .computerSettings($0) }
        }
        func model() {
            SessionDefault.write(SessionDefault(model: "sonnet", modelName: "Sonnet 5.6", harness: "claude", effort: "high"), for: computerKey)
        }
        func device(_ id: String) -> DeviceAccess? { sampleDevices.devices.first { $0.id == id } }
        func report() {
            state.bugText = "I opened Changes from a notification and the list stayed empty. I expected to see the 3 changed files."
            state.bugMono = Samples.pixel.id
        }
        store.computers = Samples.computers

        switch screen {
        case "s78": model(); page(.overview)
        case "s79": page(.devices)
        case "s82": page(.usage)
        case "s85": state.sheet = .update(Self.sampleRunning); page(.update)
        case "s86": report(); page(.bugReport)
        case "s87": page(.connections)
        case "s211":
            sampleSelection = PhoneSelection(
                projects: [.init(id: "a", name: "storefront", shared: true), .init(id: "b", name: "notes-app", shared: true), .init(id: "c", name: "infra", shared: false)],
                monos: [.init(id: "p", name: "Pixel", shared: true), .init(id: "r", name: "Relay", shared: true), .init(id: "t", name: "Atlas", shared: true)],
                grantedProjects: ["a", "b"], grantedMonos: nil)
            store.tab = .settings
            store.path = [.pairing(.selection)]
        case "s212": page(.selectionNotices)
        case "s217": model(); page(.defaultModel)
        case "s219":
            if let other = device("laptop") {
                sampleDevices.devices = [other]
                state.sheet = .revoke(other)
            }
            page(.devices)
        case "s220":
            if let waiting = device("tablet") {
                sampleDevices.devices = [waiting]
                state.sheet = .confirm(waiting)
            }
            page(.devices)
        case "s221": state.sheet = .forget; page(.overview)
        case "s222":
            report()
            state.bugMono = nil
            state.bugText = "The list of changes stayed empty."
            page(.bugPreview)
        default: return false
        }
        return true
    }
}
