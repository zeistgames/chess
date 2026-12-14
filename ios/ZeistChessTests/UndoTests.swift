import XCTest
@testable import ZeistChess

/// Undo takes back the player's last move and the engine's answer, if it came, whichever side the start position has
/// to move and whichever side the player has. Then it is the player's move and the engine does not answer again.
@MainActor
final class UndoTests: XCTestCase {
    static let standard = GameModel.standardStart
    /// After 1. e4: Black to move, as a pasted game stepped back to a Black move, or -fen.
    static let blackToMove = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"

    override func setUp() async throws { Core.shared.boot() }

    func testTheMovesLeftForEveryStart() {
        let m = { (n: Int) in (0..<n).map { "m\($0)" } }
        // (start, player, moves before, moves after)
        let cases: [(String, String, Int, Int)] = [
            (Self.standard, "w", 1, 0), (Self.standard, "w", 2, 0), (Self.standard, "w", 3, 2), (Self.standard, "w", 4, 2),
            (Self.standard, "b", 2, 1), (Self.standard, "b", 3, 1), (Self.standard, "b", 4, 3),
            (Self.blackToMove, "b", 1, 0), (Self.blackToMove, "b", 2, 0), (Self.blackToMove, "b", 3, 2), (Self.blackToMove, "b", 4, 2),
            (Self.blackToMove, "w", 2, 1), (Self.blackToMove, "w", 3, 1), (Self.blackToMove, "w", 4, 3),
        ]
        for (start, player, before, after) in cases {
            XCTAssertEqual(GameModel.undone(m(before), start: start, player: player), m(after),
                           "\(start.split(separator: " ")[1]) to move, player \(player), \(before) moves")
        }
        // Nothing of the player's to take back: unchanged.
        XCTAssertEqual(GameModel.undone([], start: Self.standard, player: "w"), [])
        XCTAssertEqual(GameModel.undone(m(1), start: Self.standard, player: "b"), m(1))
        XCTAssertEqual(GameModel.undone(m(1), start: Self.blackToMove, player: "w"), m(1))
        XCTAssertEqual(GameModel.firstPlayerPly(start: Self.blackToMove, player: "b"), 0)
        XCTAssertEqual(GameModel.firstPlayerPly(start: Self.blackToMove, player: "w"), 1)
        XCTAssertEqual(GameModel.firstPlayerPly(start: Self.standard, player: "b"), 1)
    }

    // MARK: A live game

    /// A game whose engine answers with `replies` in order, or holds while `hold` is set (still thinking).
    @MainActor final class Script {
        var replies: [String]
        var hold = false
        var calls = 0
        /// The engine's score for each answer, in centipawns from its side; nil sends none.
        var cp: Int?
        init(_ replies: [String]) { self.replies = replies }
    }

    private func game(player: String, start: String, _ script: Script) async throws -> GameModel {
        UserDefaults.standard.set(false, forKey: GameModel.paceKey)
        let e = try XCTUnwrap(Shelf.shared.engine(Shelf.bundledID))
        let m = try await GameModel.begin(engine: e, player: player, level: 1, adaptive: false, start: start)
        m.think = { _ in
            script.calls += 1
            while script.hold { try await Task.sleep(for: .milliseconds(10)) }
            guard !script.replies.isEmpty else { throw CoreError.stale }
            let move = script.replies.removeFirst()
            if let cp = script.cp { return ["move": move, "lines": [["cp": cp]]] as [String: Any] }
            return ["move": move]
        }
        await m.resume()
        return m
    }

    private func done(_ m: GameModel, _ script: Script) {
        script.hold = false
        m.leave()
        GameLog.shared.abandon(m.record.id)
        UserDefaults.standard.removeObject(forKey: GameModel.paceKey)
    }

    private func until(_ what: @autoclosure () -> Bool, _ message: String = "") async throws {
        for _ in 0..<300 where !what() { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(what(), message)
    }

    private func move(_ m: GameModel, _ uci: String) {
        m.drop(from: Square.index(String(uci.prefix(2)))!, to: Square.index(String(uci.dropFirst(2).prefix(2)))!)
    }

    /// After Undo: these moves, the player to move, and the engine quiet (it does not answer again).
    private func expectBack(_ m: GameModel, _ script: Script, to moves: [String], file: StaticString = #filePath, line: UInt = #line) async throws {
        try await until(m.record.moves == moves && !m.thinking, "back to \(moves), got \(m.record.moves)")
        let calls = script.calls
        try await Task.sleep(for: .milliseconds(800))
        XCTAssertEqual(m.record.moves, moves, "the engine did not answer again", file: file, line: line)
        XCTAssertEqual(script.calls, calls, "nor start thinking", file: file, line: line)
        XCTAssertEqual(m.snap.turn, m.player, "the player's move", file: file, line: line)
        XCTAssertTrue(m.myTurn, file: file, line: line)
    }

    func testWhiteFromTheUsualStart() async throws {
        let s = Script(["e7e5"])
        let m = try await game(player: "w", start: Self.standard, s)
        defer { done(m, s) }
        XCTAssertFalse(m.canUndo)
        move(m, "e2e4")
        try await until(m.record.moves == ["e2e4", "e7e5"])
        XCTAssertTrue(m.canUndo)
        m.undo()
        try await expectBack(m, s, to: [])
    }

    func testBlackFromTheUsualStart() async throws {
        let s = Script(["e2e4", "g1f3"])
        let m = try await game(player: "b", start: Self.standard, s)
        defer { done(m, s) }
        try await until(m.record.moves == ["e2e4"])
        XCTAssertFalse(m.canUndo, "only the engine has moved")
        move(m, "e7e5")
        try await until(m.record.moves == ["e2e4", "e7e5", "g1f3"])
        m.undo()
        try await expectBack(m, s, to: ["e2e4"])
    }

    /// The reported case: -player b -fen (Black to move), e5, the engine's d4, Undo.
    func testBlackFromAStartWithBlackToMove() async throws {
        let s = Script(["d2d4", "g1f3"])
        let m = try await game(player: "b", start: Self.blackToMove, s)
        defer { done(m, s) }
        XCTAssertFalse(m.canUndo)
        move(m, "e7e5")
        try await until(m.record.moves == ["e7e5", "d2d4"])
        XCTAssertTrue(m.canUndo)
        m.undo()
        try await expectBack(m, s, to: [])
        // And again, two moves in.
        move(m, "e7e5")
        try await until(m.record.moves == ["e7e5", "g1f3"])
        s.replies = ["d2d4"]
        move(m, "b8c6")
        try await until(m.record.moves == ["e7e5", "g1f3", "b8c6", "d2d4"])
        m.undo()
        try await expectBack(m, s, to: ["e7e5", "g1f3"])
    }

    func testWhiteFromAStartWithBlackToMove() async throws {
        let s = Script(["e7e5", "b8c6"])
        let m = try await game(player: "w", start: Self.blackToMove, s)
        defer { done(m, s) }
        try await until(m.record.moves == ["e7e5"])
        XCTAssertFalse(m.canUndo, "only the engine has moved")
        move(m, "g1f3")
        try await until(m.record.moves == ["e7e5", "g1f3", "b8c6"])
        m.undo()
        try await expectBack(m, s, to: ["e7e5"])
    }

    /// Undo while the engine is still thinking about its answer to the player's first move: that move goes, and the
    /// answer never comes. For each start and side where the player moves first.
    func testUndoWhileTheEngineThinksAfterTheFirstMove() async throws {
        for (start, player, first) in [(Self.standard, "w", "e2e4"), (Self.blackToMove, "b", "e7e5")] {
            let s = Script(["a7a6", "a2a3"])
            s.hold = true
            let m = try await game(player: player, start: start, s)
            move(m, first)
            try await until(m.thinking && m.record.moves == [first], "\(player): thinking after \(first)")
            XCTAssertTrue(m.canUndo, "\(player): the player's first move can be taken back")
            m.undo()
            s.hold = false
            try await expectBack(m, s, to: [])
            done(m, s)
        }
    }

    /// The same, a few moves in, with the engine to move first.
    func testUndoWhileTheEngineThinksLater() async throws {
        for (start, player, first, mine, held) in [(Self.standard, "b", "e2e4", "e7e5", "g1f3"), (Self.blackToMove, "w", "e7e5", "g1f3", "b8c6")] {
            let s = Script([first])
            let m = try await game(player: player, start: start, s)
            try await until(m.record.moves == [first])
            s.hold = true
            s.replies = [held]
            move(m, mine)
            try await until(m.thinking && m.record.moves == [first, mine], "\(player): thinking after \(mine)")
            m.undo()
            s.hold = false
            try await expectBack(m, s, to: [first])
            done(m, s)
        }
    }

    // MARK: What Undo takes back with the moves

    /// The hint arrow, the engine's scores for the moves taken back, and a declined draw that never happened in the
    /// game as it now stands all go with the moves. Stale scores could make the engine offer a draw or resign.
    func testUndoTakesBackHintScoresAndADeclinedDraw() async throws {
        let s = Script(["e7e5", "b8c6"])
        s.cp = -100
        let m = try await game(player: "w", start: Self.standard, s)
        defer { done(m, s) }
        move(m, "e2e4")
        try await until(m.record.moves == ["e2e4", "e7e5"] && !m.thinking)
        move(m, "g1f3")
        try await until(m.record.moves == ["e2e4", "e7e5", "g1f3", "b8c6"] && !m.thinking)
        XCTAssertEqual(m.evals, [-100, -100])
        m.offerDraw()
        XCTAssertFalse(m.canOfferDraw, "declined this early, so the next offer waits")
        m.setHint("f1c4")
        XCTAssertNotNil(m.hint)
        m.undo()
        try await expectBack(m, s, to: ["e2e4", "e7e5"])
        XCTAssertNil(m.hint, "the arrow went with the move it was for")
        XCTAssertEqual(m.evals, [-100], "only the score for the answer still on the board")
        XCTAssertTrue(m.canOfferDraw, "the decline was after the position Undo went back to")
    }

    /// Undo tapped twice before the first has landed takes back one move and counts one undo.
    func testADoubleTappedUndoCountsOnce() async throws {
        let s = Script(["e7e5", "b8c6"])
        let m = try await game(player: "w", start: Self.standard, s)
        defer { done(m, s) }
        move(m, "e2e4")
        try await until(m.record.moves == ["e2e4", "e7e5"] && !m.thinking)
        move(m, "g1f3")
        try await until(m.record.moves == ["e2e4", "e7e5", "g1f3", "b8c6"] && !m.thinking)
        XCTAssertEqual(m.record.undos, 0)
        m.undo()
        m.undo()
        try await expectBack(m, s, to: ["e2e4", "e7e5"])
        XCTAssertEqual(m.record.undos, 1)
        m.undo()
        try await expectBack(m, s, to: [])
        XCTAssertEqual(m.record.undos, 2)
    }

    /// Undo while the game is being read again on coming back to the app (resume), in either order: the engine
    /// never answers for the old position, and never plays the player's move. The engine's replies are one move
    /// legal only before Undo (Black's) and one legal only after it (White's), so either mistake would show.
    func testUndoRacingAResume() async throws {
        for undoFirst in [false, true] {
            let s = Script(["a7a6", "d2d4", "h2h3"])
            s.hold = true
            let m = try await game(player: "w", start: Self.standard, s)
            move(m, "e2e4")
            try await until(m.thinking && m.record.moves == ["e2e4"], "thinking after e4")
            // Leaving the app stops the search; coming back reads the game again.
            m.leave()
            if undoFirst {
                m.undo()
                Task { await m.resume() }
            } else {
                Task { await m.resume() }
                m.undo()
            }
            s.hold = false
            try await until(m.record.moves.isEmpty && !m.thinking, "undo first: \(undoFirst)")
            try await Task.sleep(for: .milliseconds(1200))
            XCTAssertEqual(m.record.moves, [], "undo first: \(undoFirst): no move was played for either side")
            XCTAssertEqual(m.snap.turn, "w", "undo first: \(undoFirst)")
            XCTAssertEqual(m.snap.moves, [], "undo first: \(undoFirst): the board is the one after Undo")
            XCTAssertTrue(m.myTurn, "undo first: \(undoFirst)")
            done(m, s)
        }
    }

    /// A saved game read again on resume. The rules accept each move in one spelling only: a game saved with castling
    /// spelled king-takes-rook (e1h1) or an uppercase promotion says it can't be set up, and never sits silent with
    /// the engine waiting. The spelling the rules give back is the one kept, so the engine's check that its answer is
    /// for the board holds.
    func testASavedGameResumesInTheRulesSpelling() async throws {
        let e = try XCTUnwrap(Shelf.shared.engine(Shelf.bundledID))
        UserDefaults.standard.set(false, forKey: GameModel.paceKey)
        defer { UserDefaults.standard.removeObject(forKey: GameModel.paceKey) }
        let first = try await GameModel.begin(engine: e, player: "w", level: 1, adaptive: false)
        var rec = first.record
        first.leave()
        GameLog.shared.abandon(rec.id)

        rec.moves = ["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5", "e1h1"]
        let odd = GameModel(record: rec, engine: e)
        let s = Script(["g8f6"])
        odd.think = { _ in s.calls += 1; return ["move": s.replies.removeFirst()] }
        await odd.resume()
        XCTAssertNotNil(odd.trouble, "e1h1: the board says it can't be set up")
        XCTAssertEqual(s.calls, 0)
        XCTAssertFalse(odd.thinking)

        rec.moves = ["e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "f8c5", "e1g1"]
        let usual = GameModel(record: rec, engine: e)
        usual.think = { _ in s.calls += 1; return ["move": s.replies.removeFirst()] }
        await usual.resume()
        try await until(usual.record.moves.count == 8 && !usual.thinking, "the engine answers on resume")
        XCTAssertEqual(usual.record.moves.last, "g8f6")
        XCTAssertNil(usual.trouble)
        usual.leave()
        GameLog.shared.abandon(rec.id)
    }
}
