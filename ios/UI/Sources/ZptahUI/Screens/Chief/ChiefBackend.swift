/// What the screens of part 3.7 ask of the computer.
@MainActor public protocol ChiefBackend: Backend {
    /// `nil` when the Chief is off, or this phone sees only some of the projects.
    func chiefProfile() async throws -> ChiefProfile?
    func chiefCommands() async throws -> ChiefCommands
    func chief(_ action: ChiefCommandAction, on proposal: ChiefProposal) async throws -> ChiefProposal
    func updateChief(_ change: ChiefChange) async throws -> ChiefProfile
    /// Empty when the computer lists no other machines.
    func chiefMachineList() async throws -> [ChiefMachine]
    /// Whether this app can change what the phone sees of the computer.
    var offersPhoneSelection: Bool { get }
}

extension AppStore {
    public var chiefBackend: (any ChiefBackend)? { backend as? any ChiefBackend }

    /// Reads the Chief's commands again; a failed read keeps what was shown.
    func refreshChiefCommands() async {
        guard let backend = chiefBackend, let commands = try? await backend.chiefCommands() else { return }
        if chiefCommands != commands { chiefCommands = commands }
    }

    /// Asks again every few seconds while the page that calls it is on screen.
    func watchChiefCommands() async {
        while !Task.isCancelled {
            await refreshChiefCommands()
            try? await Task.sleep(for: .seconds(3))
        }
    }
}
