import XCTest
@testable import ZptahSampleData
@testable import ZptahUI

/// The rules of the account and phone pages (part 4.8).
@MainActor
final class PreferencesTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_000_000)

    func testAnInviteIsOnlyOpenWhileUnusedAndInTime() {
        var invite = Invite(id: "a", createdAt: now, expiresAt: now.addingTimeInterval(60))
        XCTAssertEqual(invite.state(now: now), .unused)
        XCTAssertEqual(invite.state(now: now.addingTimeInterval(60)), .expired)
        invite.revokedAt = now
        XCTAssertEqual(invite.state(now: now), .revoked)
        invite.usedAt = now
        XCTAssertEqual(invite.state(now: now), .joined, "who joined is what happened, whatever came after")
    }

    func testTheInviteLinkKeepsTheCodeInTheFragment() {
        let invite = NewInvite(address: "zptah.example/register", code: "AB-1 2&x")
        XCTAssertEqual(invite.link, "https://zptah.example/register#invite=AB-1%202%26x")
    }

    func testADisplayNameIsTrimmedAndLimited() {
        XCTAssertEqual(AccountProfile.name("  Sam  "), "Sam")
        XCTAssertNil(AccountProfile.name("   "))
        XCTAssertNil(AccountProfile.name(String(repeating: "x", count: 65)))
    }

    func testTheSettingsSearchFindsWhatTheDesignShows() {
        XCTAssertEqual(SettingsEntry.matching("pass", computer: "Studio Mac").map(\.title), ["Passkeys", "Recovery codes", "Vault"])
        XCTAssertTrue(SettingsEntry.matching("  ", computer: "Studio Mac").isEmpty)
        XCTAssertTrue(SettingsEntry.matching("printer", computer: "Studio Mac").isEmpty)
    }

    func testAThemeBringsItsAccentUntilAnotherIsPicked() {
        let look = Look(defaults: nil)
        look.theme = .jade
        XCTAssertEqual(look.accentHex, AccentColor.green.hex)
        XCTAssertEqual(look.shownAccent, .green)
        look.accent = .red
        XCTAssertEqual(look.accentHex, AccentColor.red.hex)
        XCTAssertEqual(look.summary, "Jade, dark")
    }

    func testAPhotoThatIsNoPictureIsRefusedAndClearingForgetsAll() {
        let photos = ChatBackgrounds(folder: nil)
        XCTAssertFalse(photos.set(Data("not a picture".utf8), for: "storefront"))
        XCTAssertTrue(photos.set(Samples.dots, for: "storefront"))
        XCTAssertNotNil(photos.image("storefront"))
        photos.clear()
        XCTAssertNil(photos.image("storefront"))
    }

    func testAlertsAreOnlyAllowedWhenBothIOSAndTheUserSaySo() {
        var settings = AlertSettings(permission: .allowed, on: true, paused: false, groups: [])
        XCTAssertTrue(settings.allows)
        settings.permission = .denied
        XCTAssertFalse(settings.allows)
    }

    func testEveryStateOfThePartOpens() {
        let screens = ["s77", "s214", "s215", "s216", "s83", "s218", "s84", "s127", "s128", "s129", "s123", "s124", "s130", "s125", "s126", "s213"]
        for screen in screens {
            let backend = SampleBackend()
            XCTAssertTrue(backend.show(screen), screen)
        }
    }

    func testASecondTapWhileAnInviteIsMadeMakesNoSecondOne() async throws {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        store.accountCreateInvite()
        store.accountCreateInvite()
        for _ in 0..<20 where store.account.busy { try await Task.sleep(for: .milliseconds(20)) }
        let made = try await backend.invites().invites.filter { $0.id.hasPrefix("sample-new") }
        XCTAssertEqual(made.count, 1)
    }
}
