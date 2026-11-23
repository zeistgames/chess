import XCTest

final class ConsentUITests: XCTestCase {
    /// Where permission must be asked first, the line appears once on the first screen and an answer puts it away.
    func testTheConsentLineAsksOnceAndGoesWithAnAnswer() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-reset", "-consent-ask"]
        app.launch()
        let no = app.buttons["consent-no"]
        XCTAssertTrue(no.waitForExistence(timeout: 15))
        let question = app.staticTexts["Can we see which games you come back for?"]
        XCTAssertTrue(question.exists)
        XCTAssertTrue(app.buttons["Privacy"].isHittable)
        let yes = app.buttons["consent-yes"]
        let play = app.buttons["play"]
        XCTAssertTrue(yes.isHittable)
        XCTAssertTrue(play.isHittable)
        XCTAssertGreaterThanOrEqual(no.frame.height, 44)
        XCTAssertEqual(no.frame.width, yes.frame.width, accuracy: 0.5)
        XCTAssertLessThan(no.frame.minX, yes.frame.minX)
        XCTAssertFalse(play.frame.intersects(no.frame.union(yes.frame)))
        XCTAssertFalse(app.buttons["The board, set up"].frame.intersects(no.frame.union(yes.frame)))
        XCTAssertLessThan(yes.frame.maxY, app.tabBars.firstMatch.frame.minY)
        XCTAssertLessThan(app.tabBars.firstMatch.frame.minY - yes.frame.maxY, 26)
        if app.frame.width >= 430 {
            XCTAssertEqual(question.frame.midY, yes.frame.midY, accuracy: 4, "the bar fits on one line")
        }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "chess-play-consent"
        shot.lifetime = .keepAlways
        add(shot)
        if let path = ProcessInfo.processInfo.environment["CONSENT_SHOT"] {
            try XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: path))
        }
        no.tap()
        XCTAssertTrue(no.waitForNonExistence(timeout: 5))
        app.terminate()
        app.launchArguments = ["-consent-ask"]
        app.launch()
        sleep(5)
        XCTAssertFalse(app.buttons["consent-no"].exists, "answered once, never asked again")
    }
}
