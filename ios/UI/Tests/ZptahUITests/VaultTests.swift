import UIKit
import XCTest
@testable import ZptahSampleData
@testable import ZptahUI
@testable import ZptahWire

/// Parts 4.1 and 4.2: what is sent and read, and above all when a value is gone.
@MainActor
final class VaultTests: XCTestCase {
    private func object(_ text: String) throws -> Wire.Object { try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? Wire.Object) }
    private let staging = Samples.vault[0]

    private func sample() -> SampleBackend {
        let backend = SampleBackend(delay: .zero)
        backend.store.vault.list = .loaded(Samples.vault)
        return backend
    }

    // MARK: The computer's JSON

    func testAListCarriesNoValue() throws {
        let entries = Wire.vaultEntries(try object("""
        {"entries":[{"id":"vault-1","name":"Staging admin","origin":"https://staging.example","username":"admin","updatedAt":1,"value":"must-not-be-read"},
                    {"id":"vault-2","name":"Code","updatedAt":1},{"name":"no id"}]}
        """))
        XCTAssertEqual(entries.map(\.name), ["Staging admin", "Code"])
        XCTAssertFalse(String(reflecting: entries).contains("must-not-be-read"))
        XCTAssertEqual(entries[0].subtitle, "admin · staging.example")
        XCTAssertEqual(entries[1].subtitle, "No site, Monos cannot type it")
    }

    func testSearchLooksAtNameSiteAndUsername() {
        XCTAssertEqual(Samples.vault.filter { $0.matches("sta") }.map(\.name), ["Staging admin", "Analytics"])
        XCTAssertTrue(staging.matches("ADMIN"))
        XCTAssertFalse(staging.matches("restarts"), "the note is not searched")
    }

    func testAddLeavesOutWhatIsEmpty() {
        let params = Wire.vaultAddParams(VaultDraft(name: " New ", value: " fake ", origin: "  ", username: "u"))
        XCTAssertEqual(params.keys.sorted(), ["name", "username", "value"])
        XCTAssertEqual(params["name"] as? String, "New")
        XCTAssertEqual(params["value"] as? String, " fake ", "a value is sent as typed")
    }

    func testAnUpdateWithoutAPasskeyNeverCarriesAValueSiteOrTicket() throws {
        var draft = VaultDraft(staging)
        draft.name = "Staging"
        draft.note = ""
        let params = try XCTUnwrap(Wire.vaultUpdateParams(staging, draft))
        XCTAssertEqual(params.keys.sorted(), ["name", "newName", "note"])
        XCTAssertEqual(params["name"] as? String, staging.id)
        draft.value = VaultSecret("fake")
        XCTAssertNil(Wire.vaultUpdateParams(staging, draft))
        draft.value = VaultSecret("")
        draft.origin = "https://other.example"
        XCTAssertNil(Wire.vaultUpdateParams(staging, draft))
    }

    func testRefusalsBecomeTheAppsOwnWords() {
        XCTAssertEqual(VaultFailure.from(code: "rate_limited", message: "", fallback: .notSaved), .rateLimited)
        XCTAssertEqual(VaultFailure.from(code: "read_only", message: "", fallback: .notSaved), .lostControl)
        XCTAssertEqual(VaultFailure.from(code: "not_found", message: "", fallback: .notSaved), .gone)
        XCTAssertEqual(VaultFailure.from(code: "unsupported", message: "", fallback: .notSaved), .updateNeeded)
        XCTAssertEqual(VaultFailure.from(code: "", message: "The vault holds at most 500 entries.", fallback: .notSaved), .full)
        XCTAssertEqual(
            VaultFailure.from(code: "", message: "The site github.io is a public suffix shared by many sites. Use the site itself, like shop.github.io.", fallback: .notSaved),
            .field(VaultFieldErrors(origin: VaultFieldErrors.sharedSite))
        )
        XCTAssertEqual(VaultFailure.from(code: "", message: "something with fake-secret in it", fallback: .notSaved), .notSaved)
    }

    func testTheFormChecksTheComputersLimits() {
        let long = String(repeating: "a", count: 2001)
        var draft = VaultDraft(name: " ", value: "", origin: "staging example/login", username: String(repeating: "u", count: 513), note: long)
        var errors = VaultFieldErrors.check(draft, adding: true)
        XCTAssertEqual(errors.name, "A vault entry needs a name.")
        XCTAssertEqual(errors.value, "A vault entry needs a value.")
        XCTAssertEqual(errors.origin, VaultFieldErrors.siteForm)
        XCTAssertEqual(errors.username, "At most 512 characters.")
        XCTAssertEqual(errors.note, "At most 2000 characters. This has 2001.")
        XCTAssertNil(VaultFieldErrors.check(draft, adding: false).value, "an empty value keeps the current one")
        draft = VaultDraft(name: "n", value: String(repeating: "é", count: 4097))
        errors = VaultFieldErrors.check(draft, adding: true)
        XCTAssertEqual(errors.value, "At most 8192 bytes.")
        for site in ["shop.example", "https://shop.example", "http://shop.example:8080/", ""] {
            XCTAssertNil(VaultFieldErrors.check(VaultDraft(name: "n", value: "v", origin: site), adding: true).origin, site)
        }
        for site in ["ftp://shop.example", "https://user@shop.example", "shop.example?q=1", "https://shop.example/path"] {
            XCTAssertNotNil(VaultFieldErrors.check(VaultDraft(name: "n", value: "v", origin: site), adding: true).origin, site)
        }
    }

    // MARK: Where a value can be, and when it is gone

    func testAValueNeverPrints() {
        let draft = VaultDraft(name: "n", value: "fake-secret-value")
        let state = VaultState()
        state.draft = draft
        state.show(draft.value, of: "vault-1")
        for text in ["\(draft.value)", String(reflecting: draft), String(describing: state.draft), String(reflecting: state.revealed as Any)] {
            XCTAssertFalse(text.contains("fake-secret"), text)
        }
        var dumped = ""
        dump(draft, to: &dumped)
        XCTAssertFalse(dumped.contains("fake-secret"))
    }

    func testBackgroundClearsWhatWasShownAndTyped() {
        let state = VaultState()
        state.draft = VaultDraft(name: "n", value: "fake")
        state.show(VaultSecret("fake"), of: "vault-1")
        state.resignedActive()
        XCTAssertNil(state.revealed)
        XCTAssertFalse(state.draft.value.isEmpty, "the app switcher alone keeps what was typed, under a cover")
        state.enteredBackground()
        XCTAssertTrue(state.draft.value.isEmpty)
        XCTAssertEqual(state.draft.name, "n")
    }

    func testSwitchingComputerOrSigningOutClearsEverything() {
        let state = VaultState()
        state.list = .loaded(Samples.vault)
        state.query = "sta"
        state.draft = VaultDraft(name: "n", value: "fake")
        state.show(VaultSecret("fake"), of: "vault-1")
        state.sheet = .leave
        state.wipe()
        XCTAssertNil(state.revealed)
        XCTAssertNil(state.sheet)
        XCTAssertTrue(state.draft.value.isEmpty)
        XCTAssertEqual(state.draft.name, "")
        XCTAssertEqual(state.list, .loading)
        XCTAssertEqual(state.query, "")
    }

    func testSavingClearsTheFormAndAFailureKeepsIt() async {
        let backend = sample()
        let store = backend.store
        store.path = [.vault(.list)]
        store.openVaultForm(nil)
        store.vault.draft = VaultDraft(name: staging.name, value: "fake")
        await store.saveVaultForm(editing: nil)
        XCTAssertEqual(store.vault.errors.name, "A vault entry named Staging admin already exists.")
        XCTAssertFalse(store.vault.draft.value.isEmpty, "nothing has to be typed again")
        store.vault.draft.name = "Another"
        await store.saveVaultForm(editing: nil)
        XCTAssertTrue(store.vault.draft.value.isEmpty)
        XCTAssertEqual(store.path, [.vault(.list)])
        XCTAssertEqual(store.toast, "Another added")
    }

    func testLeavingTheFormClearsIt() {
        let store = sample().store
        store.path = [.vault(.list)]
        store.openVaultForm(staging)
        store.vault.draft.value = VaultSecret("fake")
        store.vault.sheet = .leave
        store.closeVaultForm()
        XCTAssertTrue(store.vault.draft.value.isEmpty)
        XCTAssertNil(store.vault.sheet)
        XCTAssertEqual(store.path, [.vault(.list)])
    }

    func testAValueThatArrivesAfterLeavingIsDropped() async {
        let backend = SampleBackend(delay: .milliseconds(50))
        let store = backend.store
        store.vault.list = .loaded(Samples.vault)
        for leave in [{ store.vault.leftEntry() }, { store.vault.enteredBackground() }, { store.vault.wipe(); store.vault.list = .loaded(Samples.vault) }] {
            store.path = [.vault(.list), .vault(.entry(id: staging.id))]
            let asked = Task { await store.takeVaultValue(staging, use: .show) }
            try? await Task.sleep(for: .milliseconds(10))
            leave()
            await asked.value
            XCTAssertNil(store.vault.revealed)
        }
        await store.takeVaultValue(staging, use: .show)
        XCTAssertEqual(store.vault.revealed?.id, staging.id)
    }

    func testWithoutAPasskeyNothingIsRevealedOrDeleted() async {
        let backend = sample()
        backend.vaultHasPasskey = false
        let store = backend.store
        store.path = [.vault(.list), .vault(.entry(id: staging.id))]
        await store.takeVaultValue(staging, use: .show)
        XCTAssertNil(store.vault.revealed)
        await store.deleteVaultEntry(staging)
        XCTAssertEqual(store.path.count, 2)
        store.openVaultForm(staging)
        store.vault.draft.value = VaultSecret("fake")
        store.submitVaultForm(editing: staging)
        XCTAssertNil(store.vault.sheet, "no passkey is asked for, and none is faked")
    }

    func testAReadOnlyDeviceAsksForNothing() async {
        let backend = SampleBackend(.readOnly, delay: .zero)
        await backend.store.loadVault()
        XCTAssertEqual(backend.store.vault.list, .loading)
        XCTAssertFalse(backend.store.canWriteVault)
    }

    func testTheClipboardStaysOnThisPhoneForThirtySeconds() {
        let now = Date(timeIntervalSince1970: 1_000)
        let options = VaultClipboard.options(now: now)
        XCTAssertEqual(options[.localOnly] as? Bool, true)
        XCTAssertEqual(options[.expirationDate] as? Date, now.addingTimeInterval(30))
    }

    func testTheValueBoxKeepsTheKeyboardFromLearning() {
        let field = UITextField()
        SecretTextField.harden(field)
        XCTAssertTrue(field.isSecureTextEntry)
        XCTAssertEqual(field.autocorrectionType, .no)
        XCTAssertEqual(field.spellCheckingType, .no)
        XCTAssertEqual(field.inlinePredictionType, .no)
        XCTAssertEqual(field.textContentType, .oneTimeCode, "iOS offers to save nothing")
    }

    func testEveryWindowIsCoveredWhileInactive() {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        PrivacyCover.show(in: [window])
        PrivacyCover.show(in: [window])
        XCTAssertEqual(window.subviews.filter { $0.tag == PrivacyCover.tag }.count, 1)
        XCTAssertEqual(window.viewWithTag(PrivacyCover.tag)?.frame, window.bounds)
        PrivacyCover.hide(in: [window])
        XCTAssertNil(window.viewWithTag(PrivacyCover.tag))
    }
}
