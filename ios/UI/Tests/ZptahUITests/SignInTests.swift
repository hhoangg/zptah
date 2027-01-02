import XCTest
@testable import ZptahUI

/// Part 3.1: what a failed sign-in says.
final class SignInTests: XCTestCase {
    func testProblemWords() {
        XCTAssertEqual(SignInProblem.tooMany(minutes: 1).banner.subtitle, "Try again in 1 minute.")
        XCTAssertEqual(SignInProblem.tooMany(minutes: nil).banner.subtitle, "Try again in a few minutes.")
        XCTAssertTrue(SignInProblem.cancelled.banner.warns)
        XCTAssertFalse(SignInProblem.blocked.banner.warns)
    }
}
