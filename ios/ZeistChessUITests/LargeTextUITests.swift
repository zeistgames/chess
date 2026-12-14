import XCTest

/// The clock choices at the largest accessibility text size: every choice reflows to a size that fits the screen
/// and can be tapped, with its words in full.
final class LargeTextUITests: XCTestCase {
    func testTheClockChoicesReflowAtTheLargestTextSize() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-reset", "-pick.side", "white", "-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryAccessibilityXXXL"]
        app.launch()
        XCTAssertTrue(app.buttons["picker"].waitForExistence(timeout: 10))
        app.buttons["picker"].tap()
        let custom = app.buttons["time-custom"]
        for _ in 0..<8 where !(custom.exists && custom.isHittable) { app.swipeUp() }
        XCTAssertTrue(custom.isHittable)
        custom.tap()
        XCTAssertTrue(custom.isSelected)
        let width = app.windows.firstMatch.frame.width
        let choices = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'time-'")).allElementsBoundByIndex
        XCTAssertGreaterThanOrEqual(choices.count, 11, "no clock, nine standard controls and custom")
        for c in choices {
            XCTAssertGreaterThanOrEqual(c.frame.minX, 0, c.identifier)
            XCTAssertLessThanOrEqual(c.frame.maxX, width, c.identifier)
            XCTAssertGreaterThan(c.frame.width, width / 3, "\(c.identifier): two to a row, not four")
        }
        app.swipeDown(velocity: .slow)
        let blitz = app.buttons["time-180+2"]
        for _ in 0..<4 where !blitz.isHittable { app.swipeDown(velocity: .slow) }
        let shot = XCUIScreen.main.screenshot()
        let a = XCTAttachment(screenshot: shot)
        a.name = "clock choices, AX5"
        a.lifetime = .keepAlways
        add(a)
        if let dir = ProcessInfo.processInfo.environment["SCREENSHOT_DIR"] {
            try? shot.pngRepresentation.write(to: URL(fileURLWithPath: dir).appending(path: "clock-ax5.png"))
        }
        for _ in 0..<8 where !(custom.exists && custom.isHittable) { app.swipeUp() }
        let shot2 = XCUIScreen.main.screenshot()
        if let dir = ProcessInfo.processInfo.environment["SCREENSHOT_DIR"] {
            try? shot2.pngRepresentation.write(to: URL(fileURLWithPath: dir).appending(path: "clock-ax5-custom.png"))
        }
    }
}
