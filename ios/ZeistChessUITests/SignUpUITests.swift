import XCTest

/// A new account chooses its username first, from every place sign-in can start, with no other tap: the username screen
/// waits until the sign-in sheet (and any sheet under it, or the introduction) has gone. Runs against the debug build's
/// stand-in for Zeist (-signup-stub), so nothing real is touched.
final class SignUpUITests: XCTestCase {
    private func launch(_ extra: [String]) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-reset", "-signup-stub"] + extra
        app.launch()
        return app
    }

    /// Signs in with the stand-in from the sheet on screen, then expects the username screen by itself.
    private func signInAndExpectUsername(_ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let google = app.buttons["sign-in-google"]
        XCTAssertTrue(google.waitForExistence(timeout: 10), "the sign-in sheet", file: file, line: line)
        google.tap()
        XCTAssertTrue(app.textFields["username-field"].waitForExistence(timeout: 10), "the username screen, untouched", file: file, line: line)
    }

    private func choose(_ app: XCUIApplication, _ name: String) {
        let field = app.textFields["username-field"]
        field.tap()
        field.typeText(name)
        XCTAssertTrue(app.staticTexts["\(name) is free."].waitForExistence(timeout: 10), "the name checks as free")
        app.buttons["username-continue"].tap()
        XCTAssertTrue(field.waitForNonExistence(timeout: 10), "the screen goes once the username is taken")
    }

    func testFromSettingsAndSignOutThenDeleteLast() throws {
        let app = launch(["-screen", "settings"])
        let signIn = app.buttons["sign-in"]
        XCTAssertTrue(signIn.waitForExistence(timeout: 15))
        signIn.tap()
        signInAndExpectUsername(app)
        // A taken name is refused with Zeist's reason.
        let field = app.textFields["username-field"]
        field.tap(); field.typeText("taken")
        XCTAssertTrue(app.staticTexts["That username is taken."].waitForExistence(timeout: 10))
        field.typeText(XCUIKeyboardKey.delete.rawValue + XCUIKeyboardKey.delete.rawValue + XCUIKeyboardKey.delete.rawValue
                       + XCUIKeyboardKey.delete.rawValue + XCUIKeyboardKey.delete.rawValue)
        choose(app, "tester1")
        XCTAssertTrue(app.staticTexts["@tester1"].waitForExistence(timeout: 10))
        // Sign out, then Delete your account, at the very end of Settings.
        let delete = app.buttons["delete-account"], signOut = app.buttons["sign-out"]
        for _ in 0..<8 where !delete.isHittable { app.swipeUp() }
        XCTAssertTrue(delete.isHittable && signOut.isHittable)
        XCTAssertLessThan(signOut.frame.minY, delete.frame.minY, "Sign out comes before Delete")
        XCTAssertGreaterThan(delete.frame.minY, app.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Version '")).firstMatch.frame.minY,
                             "Delete is below everything else")
    }

    func testFromTheGamesTab() throws {
        let app = launch([])
        app.tabBars.buttons["Games"].tap()
        let signIn = app.buttons["sign-in"]
        XCTAssertTrue(signIn.waitForExistence(timeout: 15))
        signIn.tap()
        signInAndExpectUsername(app)
    }

    func testFromRatedInTheOpponentSheet() throws {
        let app = launch(["-screen", "start"])
        let zeist = app.buttons["pick-zeist"]
        XCTAssertTrue(zeist.waitForExistence(timeout: 15))
        zeist.tap()
        let signIn = app.buttons["rated-sign-in"]
        for _ in 0..<4 where !signIn.isHittable { app.swipeUp() }
        signIn.tap()
        signInAndExpectUsername(app)
        XCTAssertFalse(app.buttons["pick-zeist"].exists, "the opponent sheet closed with the sign-in sheet")
    }

    func testFromTheIntroduction() throws {
        let app = launch(["-onboarding", "-onboarding-last"])
        let signIn = app.buttons["Sign in"]
        XCTAssertTrue(signIn.waitForExistence(timeout: 15))
        signIn.tap()
        signInAndExpectUsername(app)
    }

    func testSignOutFromTheUsernameScreen() throws {
        let app = launch(["-screen", "settings"])
        let signIn = app.buttons["sign-in"]
        XCTAssertTrue(signIn.waitForExistence(timeout: 15))
        signIn.tap()
        signInAndExpectUsername(app)
        app.buttons["username-sign-out"].tap()
        XCTAssertTrue(app.textFields["username-field"].waitForNonExistence(timeout: 10))
        XCTAssertTrue(app.buttons["sign-in"].waitForExistence(timeout: 10), "signed out again")
    }
}
