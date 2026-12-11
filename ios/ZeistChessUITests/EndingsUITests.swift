import XCTest

/// Draw offers, the engine resigning, hints, a game from a position: through the real screens, against Stockfish Lite.
final class EndingsUITests: XCTestCase {
    /// `side` is fixed through the launch arguments, which outrank anything the app writes: nil leaves it to the app.
    private func launch(_ args: [String], side: String? = "white") -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = args + ["-play.pace", "NO"] + (side.map { ["-pick.side", $0] } ?? [])
        app.launch()
        return app
    }

    /// Makes the first legal move found for the player's pieces.
    private func move(_ app: XCUIApplication, white: Bool = true) -> Bool {
        let mine = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'sq-' AND label CONTAINS %@", white ? "white" : "black"))
        for i in 0..<mine.count {
            let sq = mine.element(boundBy: i)
            sq.tap()
            let target = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'sq-' AND label CONTAINS 'legal move'")).firstMatch
            if target.waitForExistence(timeout: 1) { target.tap(); return true }
            sq.tap()
        }
        return false
    }

    private func wait(_ status: XCUIElement, _ text: String, _ timeout: Double = 30) -> Bool {
        let p = NSPredicate(format: "label CONTAINS %@", text)
        return XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: p, object: status)], timeout: timeout) == .completed
    }

    /// An engine never resigns: a hopeless game is played to checkmate.
    func testTheEngineNeverResigns() {
        let app = launch(["-reset", "-screen", "game", "-fen", "4k3/8/8/8/8/8/8/QR2K3 w - - 0 1"])
        let status = app.staticTexts["status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        for _ in 0..<6 {
            guard wait(status, "Your move", 20) else { break }
            XCTAssertTrue(move(app))
            sleep(1)
            XCTAssertFalse(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'resigned'")).firstMatch.exists)
            if app.buttons["play-again"].exists { break }
        }
    }

    /// With human mode on, an engine that is badly beaten resigns.
    func testInHumanModeTheEngineResignsAHopelessGame() {
        // No white pawns, so no move of the test's stops at the choice of a piece. Two black pawns, so the engine
        // always has a choice of moves and searches each one (a king with one legal move is moved with no search,
        // and nothing then counts toward resigning), and it can never be stalemated.
        let app = launch(["-reset", "-human", "-screen", "game", "-fen", "4k3/pp6/8/8/8/8/8/RNBQKBNR w - - 0 1"])
        let status = app.staticTexts["status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        // Quiet moves, all different, so no position repeats and the game cannot be drawn that way. (A planned move
        // that is not legal by then is simply not made.)
        let moves = ["g1f3", "f1d3", "c1f4", "d1d2", "h1g1", "e1e2", "b1c3", "a1d1", "g1h1", "f3g5", "d1e1", "h1f1", "c3b1", "e1a1"]
        var declined = false
        var last = ""
        for m in moves {
            if app.buttons["play-again"].exists { break }
            // Well behind, it first asks for a draw. Declined, it plays on and then resigns.
            if !wait(status, "Your move", 20) {
                let decline = app.buttons["draw-decline"]
                guard decline.waitForExistence(timeout: 5) else { break }
                decline.tap()
                declined = true
                guard wait(status, "Your move", 10) else { break }
            }
            last = status.label
            PuzzleSolver.play(app, m)
            sleep(1)
        }
        XCTAssertTrue(declined, "the draw was asked for first")
        XCTAssertTrue(app.buttons["play-again"].waitForExistence(timeout: 30), "the status last read: \(last)")
        let won = app.staticTexts["You won."]
        let said = { app.staticTexts.allElementsBoundByIndex.prefix(12).map { $0.label }.joined(separator: " | ") }
        XCTAssertTrue(won.waitForExistence(timeout: 5), said())
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Stockfish Lite resigned.'")).firstMatch.exists, said())
    }

    /// With human mode on, an engine well behind asks for a draw, and taking it ends the game drawn.
    func testInHumanModeABeatenEngineAsksForADraw() {
        let app = launch(["-reset", "-human", "-screen", "game", "-fen", "4k3/pp6/8/8/8/8/8/RNBQKBNR w - - 0 1"])
        let status = app.staticTexts["status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        let accept = app.buttons["draw-accept"]
        // The same position and planned moves as the test above, for the same reasons.
        for m in ["g1f3", "f1d3", "c1f4", "d1d2", "h1g1", "e1e2", "b1c3", "a1d1", "g1h1", "f3g5"] {
            if accept.exists { break }
            guard wait(status, "Your move", 20) || accept.exists else { break }
            if accept.exists { break }
            PuzzleSolver.play(app, m)
            sleep(2)
        }
        XCTAssertTrue(accept.waitForExistence(timeout: 10))
        XCTAssertTrue(wait(status, "offers a draw", 5))
        accept.tap()
        XCTAssertTrue(app.buttons["play-again"].waitForExistence(timeout: 20))
        XCTAssertTrue(app.staticTexts["A draw."].exists)
    }

    func testADrawOfferedEarlyIsDeclinedAndALevelOneIsAccepted() {
        var app = launch(["-reset", "-screen", "game"])
        var status = app.staticTexts["status"]
        XCTAssertTrue(wait(status, "Your move"))
        XCTAssertTrue(move(app))
        XCTAssertTrue(wait(status, "Your move"))
        app.buttons["game-menu"].tap()
        app.buttons["Offer a draw"].tap()
        XCTAssertTrue(wait(status, "declines the draw", 3))
        XCTAssertFalse(app.buttons["play-again"].exists)

        // A level ending, well past the opening.
        app = launch(["-reset", "-screen", "game", "-fen", "8/5pk1/6p1/8/8/6P1/5PK1/8 w - - 0 40"])
        status = app.staticTexts["status"]
        XCTAssertTrue(wait(status, "Your move"))
        XCTAssertTrue(move(app))
        XCTAssertTrue(wait(status, "Your move"))
        app.buttons["game-menu"].tap()
        app.buttons["Offer a draw"].tap()
        XCTAssertTrue(app.buttons["play-again"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["A draw."].exists)
        XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Draw agreed.'")).firstMatch.exists)
        // Rematch with colors swapped.
        app.buttons["rematch"].tap()
        sleep(3)
        XCTAssertTrue(app.descendants(matching: .any)["sq-a1"].label.contains("a1"))
        XCTAssertFalse(app.buttons["play-again"].exists)
    }

    func testAHintIsShownAndCounted() {
        let app = launch(["-reset", "-screen", "game"])
        let status = app.staticTexts["status"]
        XCTAssertTrue(wait(status, "Your move"))
        app.buttons["hint"].tap()
        let hinted = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'sq-' AND label CONTAINS 'hint: move this piece'")).firstMatch
        XCTAssertTrue(hinted.waitForExistence(timeout: 20))
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'hint: to here'")).firstMatch.exists)
    }

    func testAGameFromAPastedPGN() {
        // The side is left to the app: Start from here sets it to the side to move.
        let app = launch(["-reset"], side: nil)
        XCTAssertTrue(app.buttons["picker"].waitForExistence(timeout: 10))
        app.buttons["picker"].tap()
        app.swipeUp(); app.swipeUp()
        XCTAssertTrue(app.buttons["from-position"].waitForExistence(timeout: 3))
        app.buttons["from-position"].tap()
        let field = app.textViews["position-text"]
        XCTAssertTrue(field.waitForExistence(timeout: 3))
        field.tap()
        field.typeText("nonsense")
        app.buttons["read"].tap()
        XCTAssertTrue(app.staticTexts["position-problem"].waitForExistence(timeout: 3))
        field.tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 8) + "1. e4 c5 2. Nf3 d6 3. d4 cxd4")
        app.buttons["read"].tap()
        XCTAssertTrue(app.staticTexts["position-ply"].waitForExistence(timeout: 3))
        XCTAssertTrue(app.staticTexts["position-ply"].label.contains("cxd4"))
        app.buttons["Back a move"].firstMatch.tap()
        let back = app.staticTexts.matching(NSPredicate(format: "identifier == 'position-ply' AND label CONTAINS '3. d4'")).firstMatch
        XCTAssertTrue(back.waitForExistence(timeout: 3), "one move back is the position after 3. d4")
        app.buttons["use-position"].tap()
        sleep(1)
        XCTAssertTrue(app.buttons["from-position"].label.contains("Your position") || app.staticTexts["Your position"].exists)
        app.buttons["Done"].tap()
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Black.'")).firstMatch.waitForExistence(timeout: 3),
                      "Start from here makes the player the side to move")
        app.buttons["play"].tap()
        let status = app.staticTexts["status"]
        XCTAssertTrue(status.waitForExistence(timeout: 10))
        // Black to move after 3. d4: the player is Black and moves first; the engine (White) waits.
        XCTAssertTrue(wait(status, "Your move"))
        let d4 = app.descendants(matching: .any)["sq-d4"]
        XCTAssertTrue(d4.label.contains("white pawn"), "d4 reads \(d4.label); status \(status.label)")
    }
}
