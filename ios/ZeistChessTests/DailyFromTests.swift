import XCTest
@testable import ZeistChess

/// The daily's start comes from Zeist (GET /api/dailies): kept for offline, never taken from a failed answer. Every
/// daily record on the device (each owner's days, misses and unsent rows) goes once on the first answer ever, and
/// after that only when a later start arrives: a hold, or a hold followed by the same date, keeps them.
@MainActor
final class DailyFromTests: XCTestCase {
    private var saved: (@MainActor () async throws -> (Data, Int))!
    override func setUp() async throws { saved = DailyFrom.fetch }
    override func tearDown() async throws { DailyFrom.fetch = saved }

    private func fresh() -> UserDefaults { UserDefaults(suiteName: "daily-from-\(UUID())")! }

    private func answer(_ body: String, _ status: Int = 200) {
        DailyFrom.fetch = { (Data(body.utf8), status) }
    }

    /// A progress with a day solved and sent, a day queued, a miss, and an ordinary solve.
    private func progress() -> PuzzleProgress {
        var p = PuzzleProgress()
        p.solveDaily(day: 0, id: "a", missed: false, on: 0)
        p.solveDaily(day: 1, id: "b", missed: true, on: 1)
        p.out?.daily["0"] = nil   // day 0 already taken by the account
        p.dailyMissed = ["2": 1]
        p.finish("c", .solved, moves: "e2e4")
        return p
    }

    func testReadingTheAnswer() {
        XCTAssertEqual(DailyFrom.read(Data(#"{"from":"2026-12-24"}"#.utf8)), .some("2026-12-24"))
        XCTAssertEqual(DailyFrom.read(Data(#"{"from":null}"#.utf8)), .some(nil), "held")
        XCTAssertNil(DailyFrom.read(Data(#"{}"#.utf8)), "no from: not an answer")
        XCTAssertNil(DailyFrom.read(Data(#"{"from":"soon"}"#.utf8)), "not a date: not an answer")
        XCTAssertNil(DailyFrom.read(Data(#"{"ok":false,"error":"signin"}"#.utf8)))
        XCTAssertNil(DailyFrom.read(Data("not json".utf8)))
    }

    func testOnlyAPaddedDateReads() async throws {
        XCTAssertNil(DailyFrom.read(Data(#"{"from":"2026-2-1"}"#.utf8)), "not zero-padded: would sort after 2026-10-01")
        XCTAssertNil(DailyFrom.read(Data(#"{"from":"2026-02-01T00:00"}"#.utf8)))
        XCTAssertNil(DailyFrom.read(Data(#"{"from":" 2026-02-01"}"#.utf8)))
        let d = fresh()
        DailyFrom.apply("2026-10-01", d)
        progress().save(d, owner: nil)
        answer(#"{"from":"2026-2-1"}"#)
        let changed = await DailyFrom.refresh(d)
        XCTAssertFalse(changed)
        XCTAssertEqual(DailyFrom.current(d), "2026-10-01")
        XCTAssertNotNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
    }

    func testNoDailyBeforeAnyAnswerOrWhileHeld() {
        let d = fresh()
        let list = PuzzleDailyList(start: "2026-11-30", puzzles: [Puzzle(id: "a", fen: "8/8/8/8/8/8/8/K6k w - - 0 1", moves: ["a1a2", "h1h2"], mate: 0, band: 2)])
        XCTAssertNil(DailyCalendar.start(of: list, d), "the file's own start is not used")
        DailyFrom.apply(nil, d)
        XCTAssertNil(DailyCalendar.start(of: list, d), "held")
        DailyFrom.apply("2026-12-24", d)
        XCTAssertEqual(DailyCalendar.start(of: list, d), "2026-12-24")
        XCTAssertNil(DailyCalendar.start(of: nil, d), "no list, no daily")
    }

    func testAChangeDropsEveryOwnersDailyRecordsAndNothingElse() throws {
        let d = fresh()
        progress().save(d, owner: nil)
        progress().save(d, owner: "acct1")
        d.set("other", forKey: "something.else")
        XCTAssertTrue(DailyFrom.apply(nil, d), "the first answer is a change: records from an old start go")
        for owner in [nil, "acct1"] as [String?] {
            let p = try XCTUnwrap(PuzzleProgress.stored(d, owner: owner))
            XCTAssertNil(p.daily, "\(owner ?? "guest")")
            XCTAssertNil(p.dailyMissed)
            XCTAssertEqual(p.out?.daily, [:], "unsent day rows go too")
            XCTAssertEqual(p.done["c"], 1, "the rest of puzzle progress stays")
            XCTAssertEqual(p.out?.solved?["c"], "e2e4", "an unsent solve still goes to the account")
        }
        XCTAssertEqual(d.string(forKey: "something.else"), "other")
    }

    func testTheSameStartKeepsRecords() throws {
        let d = fresh()
        DailyFrom.apply("2026-12-24", d)
        progress().save(d, owner: nil)
        XCTAssertFalse(DailyFrom.apply("2026-12-24", d))
        XCTAssertNotNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
        XCTAssertTrue(DailyFrom.apply("2026-12-25", d), "a new start")
        XCTAssertNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
    }

    func testTheFirstAnswerEverClearsOnce() throws {
        let d = fresh()
        progress().save(d, owner: nil)
        XCTAssertTrue(DailyFrom.apply("2026-12-24", d), "the first answer clears records from a build before it")
        XCTAssertNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
        progress().save(d, owner: nil)
        XCTAssertFalse(DailyFrom.apply("2026-12-24", d), "only once")
        XCTAssertNotNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
    }

    func testAHoldThenTheSameDateClearsNothing() throws {
        let d = fresh()
        DailyFrom.apply("2026-12-24", d)
        progress().save(d, owner: nil)
        XCTAssertFalse(DailyFrom.apply(nil, d), "a hold clears nothing")
        XCTAssertNil(DailyFrom.current(d), "held: no daily")
        XCTAssertEqual(DailyFrom.lastDate(d), "2026-12-24", "the last date is kept through the hold")
        XCTAssertNotNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
        XCTAssertFalse(DailyFrom.apply("2026-12-24", d), "the same date again clears nothing")
        XCTAssertEqual(DailyFrom.current(d), "2026-12-24")
        let p = try XCTUnwrap(PuzzleProgress.stored(d, owner: nil))
        XCTAssertNotNil(p.daily)
        XCTAssertNotNil(p.dailyMissed)
    }

    func testALaterDateClears() throws {
        let d = fresh()
        DailyFrom.apply("2026-12-24", d)
        progress().save(d, owner: "acct1")
        XCTAssertFalse(DailyFrom.apply(nil, d))
        XCTAssertTrue(DailyFrom.apply("2027-01-05", d), "a later start, after a hold")
        let p = try XCTUnwrap(PuzzleProgress.stored(d, owner: "acct1"))
        XCTAssertNil(p.daily)
        XCTAssertNil(p.dailyMissed)
        XCTAssertEqual(p.out?.daily, [:])
        XCTAssertEqual(DailyFrom.current(d), "2027-01-05")
    }

    func testAnEarlierDateIsTakenButClearsNothing() throws {
        let d = fresh()
        DailyFrom.apply("2026-12-24", d)
        progress().save(d, owner: nil)
        XCTAssertFalse(DailyFrom.apply("2026-12-20", d))
        XCTAssertEqual(DailyFrom.current(d), "2026-12-20")
        XCTAssertNotNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
        XCTAssertFalse(DailyFrom.apply("2026-12-24", d), "back to the last date: not later than it")
    }

    func testAFailedFetchKeepsWhatWasThere() async throws {
        let d = fresh()
        DailyFrom.apply("2026-12-24", d)
        progress().save(d, owner: nil)
        for (body, status) in [(#"{"ok":false,"error":"signin"}"#, 401), ("", 500), (#"{"from":"x"}"#, 200), (#"{}"#, 200)] {
            answer(body, status)
            let changed = await DailyFrom.refresh(d)
            XCTAssertFalse(changed, "\(status) \(body)")
            XCTAssertEqual(DailyFrom.current(d), "2026-12-24")
        }
        DailyFrom.fetch = { throw URLError(.notConnectedToInternet) }
        let offline = await DailyFrom.refresh(d)
        XCTAssertFalse(offline)
        XCTAssertEqual(DailyFrom.current(d), "2026-12-24", "offline keeps the last answer")
        XCTAssertNotNil(try XCTUnwrap(PuzzleProgress.stored(d, owner: nil)).daily)
    }

    func testRefreshTakesZeistsAnswer() async throws {
        let d = fresh()
        answer(#"{"from":null}"#)
        let first = await DailyFrom.refresh(d)
        XCTAssertTrue(first, "the first answer clears once")
        XCTAssertNil(DailyFrom.current(d))
        XCTAssertEqual(DailyFrom.heard(d), "", "held is remembered as heard")
        answer(#"{"from":"2026-12-24"}"#)
        let flipped = await DailyFrom.refresh(d)
        XCTAssertTrue(flipped, "no date heard before: the date is later")
        XCTAssertEqual(DailyFrom.current(d), "2026-12-24")
        let again = await DailyFrom.refresh(d)
        XCTAssertFalse(again)
    }
}
