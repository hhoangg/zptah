import XCTest
@testable import ZptahUI
@testable import ZptahWire

/// Part 3.7: what the computer says about the Chief and its commands, shaped like web/protocol/src/chief.ts.
final class ChiefTests: XCTestCase {
    private func object(_ text: String) throws -> Wire.Object { try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? Wire.Object) }

    func testCatalog() throws {
        let on = Wire.workspace(try object(##"{"chief":{"enabled":true,"name":"Chief","mascot":"rocket","color":"#ef8c39","status":"idle","openCount":2}}"##))
        XCTAssertEqual(on.chief?.line, "2 commands wait for you")
        XCTAssertEqual(on.chief?.activity, .needsYou)
        XCTAssertEqual(on.chief?.chat.isChief, true)
        XCTAssertNil(Wire.workspace(try object(#"{"chief":{"enabled":false,"openCount":0}}"#)).chief)
        XCTAssertNil(Wire.workspace(try object("{}")).chief)
    }

    func testProposals() throws {
        let commands = Wire.chiefCommands(try object("""
        {"enabled":true,"openCount":1,"proposals":[
          {"id":"a","route":{"type":"viaMono","monoId":"m","monoName":"Pixel"},"sessionNumber":12,"sessionTitle":"Release","project":"storefront",
           "instruction":"Go","notes":["cloudAsleep","somethingNew"],"state":"awaitingOwner","open":true,"kind":"command"},
          {"id":"b","route":{"type":"direct","desktopId":"other"},"sessionTitle":"","project":"infra","instruction":"Start","notes":[],"state":"refused","reason":"read only","kind":"start"},
          {"id":"no instruction","route":{"type":"direct"}}]}
        """))
        XCTAssertFalse(commands.allowsSend, "off unless the computer says so")
        XCTAssertEqual(commands.proposals.map(\.id), ["a", "b"])
        XCTAssertEqual(commands.proposals[0].route, "Pixel → #12 Release · storefront")
        XCTAssertEqual(commands.proposals[0].route(from: "Chief"), "Chief → Pixel · storefront")
        XCTAssertEqual(commands.proposals[0].note, "Waking the cloud sandbox costs money.")
        XCTAssertFalse(commands.proposals[0].remote)
        XCTAssertEqual(commands.proposals[1].route, "Directly → new session · infra")
        XCTAssertEqual(commands.proposals[1].note, "The computer refused it: read only")
        XCTAssertTrue(commands.proposals[1].remote)
    }

    func testMachinesNeverReadAsConnectedByGuess() throws {
        let machines = Wire.chiefMachines(try object("""
        {"enabled":true,"machines":[{"id":"a","name":"A","state":"something-new","canCommand":true,"monos":[],"rows":[]},
                                    {"id":"b","name":"B","state":"connected","canCommand":false,"monos":[],"rows":[]}]}
        """), now: Date(timeIntervalSince1970: 1_800_000_000))
        XCTAssertEqual(machines.map(\.state), ["Offline", "Read only"])
    }

    func testChangeNeverCarriesSending() throws {
        let changes: [ChiefChange] = [.name("C"), .look(MonoLook(.rocket, MonoLook.orange)), .model(nil), .tellsWhenDelivered(true)]
        let keys = Set(changes.flatMap { Wire.chiefParams($0).keys })
        XCTAssertEqual(keys, ["name", "mascot", "color", "emoji", "model", "notifyOnDelivery"])
    }
}
