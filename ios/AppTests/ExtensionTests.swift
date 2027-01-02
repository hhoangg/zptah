import XCTest
import ZptahShared
@testable import Zptah

/// A ticket store the test can read.
final class MemoryTickets: TicketStore, @unchecked Sendable {
    private let lock = NSLock()
    private var held: ShareTicket?
    var ticket: ShareTicket? { lock.withLock { held } }
    func read() throws -> ShareTicket? { ticket }
    func write(_ ticket: ShareTicket) throws { lock.withLock { held = ticket } }
    func remove() throws { lock.withLock { held = nil } }
}

@MainActor
final class ExtensionTests: XCTestCase {
    /// The real Keychain of the signed test host: the ticket comes back, is readable only while the phone is unlocked
    /// and never leaves it, and is gone after removing.
    func testTheTicketIsKeptInTheKeychainOfThisPhoneWhileUnlocked() throws {
        let store = KeychainTicketStore()
        try store.remove()
        let ticket = ShareTicket(server: "https://zptah.test", userId: "u", deviceId: "d", cookie: "fake-cookie", privateKey: Data(count: 32),
                                 computers: [.init(id: "A", name: "Mac A", publicKey: Data(count: 32))], lastDesktopId: "A")
        try store.write(ticket)
        XCTAssertEqual(try store.read(), ticket)
        var item: CFTypeRef?
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "app.zptah.ios.share", kSecReturnAttributes as String: true]
        XCTAssertEqual(SecItemCopyMatching(query as CFDictionary, &item), errSecSuccess)
        XCTAssertEqual((item as? [String: Any])?[kSecAttrAccessible as String] as? String, kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String)
        XCTAssertEqual((item as? [String: Any])?[kSecAttrAccessGroup as String] as? String, AppGroup.keychainGroup)
        try store.remove()
        XCTAssertNil(try store.read())
    }

    func testTheAppHasItsAppGroup() {
        XCTAssertNotNil(SharedFolder.app)
    }
}
