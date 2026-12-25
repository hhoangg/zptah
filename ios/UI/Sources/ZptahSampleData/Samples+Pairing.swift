import ZptahUI

/// Part 3.2's states of Home (S136 to S138), and what this phone sees.
extension SampleBackend: SelectionBackend {
    public var canWiden: Bool { true }
    public var listsInSettings: Bool { false }
    public func selection() async throws -> PhoneSelection { sampleSelection }
    public func save(_ selection: PhoneSelection) async throws { store.toast = "Sample data has no computer to tell" }

    func showPairing(_ screen: String) -> Bool {
        switch screen {
        case "s136", "s137":
            store.computer.canControl = false
            store.monos = [
                MonoSummary(id: Samples.pixel.id, name: "Pixel", look: Samples.ghost, line: "The notes are ready", activity: .idle, at: Samples.ago(minutes: 18)),
                MonoSummary(id: "sample-relay", name: "Relay", look: MonoLook(.robot, MonoLook.blue), line: "The build is green on main", activity: .idle, at: Samples.ago(minutes: 60)),
            ]
            store.sessions = Array(Samples.homeSessions.prefix(2))
            store.inbox = []
            store.nextSteps = [.notifications, .selection]
            store.turnOnNotifications = { [weak store] in store?.toast = "Sample: ask to notify" }
            store.controlRequest = .init(fingerprint: "9c41e07d52ba")
            store.showsControlRequest = screen == "s137"
        case "s138":
            store.monos = []
            store.sessions = []
            store.inbox = []
        default:
            return false
        }
        return true
    }
}
