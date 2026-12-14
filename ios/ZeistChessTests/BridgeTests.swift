import XCTest
import WebKit
@testable import ZeistChess

/// The hidden web view that runs core/: every call ends, whatever the page does.
@MainActor
final class BridgeTests: XCTestCase {
    /// A page that loads but never says it is ready.
    static let empty = Data("<!doctype html><title>empty</title>".utf8)
    /// A page that says it is ready, takes every call and never answers one.
    static let silent = Data("""
    <!doctype html><title>silent</title><script>
    window.zeist = { call() {} };
    webkit.messageHandlers.zeist.postMessage({ id: 0, ok: true, value: 'ready' });
    </script>
    """.utf8)
    /// Short call deadlines. The page's own load gets longer: a busy test machine can take a second to load it.
    static let fast = Core.Limits(ready: 5, quick: 0.5, engine: 0.5, think: 0.5, tick: 0.05)
    static let real = URL(string: "zchess://app/core/index.html")!

    private func core(_ name: String) -> Core {
        let c = Core(page: URL(string: "zchess://app/test/\(name).html")!, limits: Self.fast,
                     pages: ["empty.html": Self.empty, "silent.html": Self.silent])
        addTeardownBlock { @MainActor in c.close() }
        return c
    }

    @MainActor final class Box { var result: Result<Any, Error>? }

    /// Makes a call and waits for it at most `seconds`; nil when it was still waiting.
    private func outcome(_ c: Core, _ method: String, _ args: [String: Any] = [:], within seconds: Double = 8) async -> Result<Any, Error>? {
        let box = Box()
        let done = expectation(description: method)
        let json = try! JSONSerialization.data(withJSONObject: args)
        Task { @MainActor in
            let a = (try? JSONSerialization.jsonObject(with: json)) as? [String: Any] ?? [:]
            do { box.result = .success(try await c.call(method, a)) } catch { box.result = .failure(error) }
            done.fulfill()
        }
        await fulfillment(of: [done], timeout: seconds)
        return box.result
    }

    private func error(_ r: Result<Any, Error>?) -> Error? {
        if case .failure(let e)? = r { return e }
        return nil
    }

    func testAPageThatNeverGetsReadyFailsTheCall() async throws {
        let c = core("empty")
        c.limits.ready = 1
        let began = Date()
        let r = await outcome(c, "ping")
        XCTAssertNotNil(r, "the call must end")
        XCTAssertEqual(error(r) as? CoreError, .unavailable)
        XCTAssertLessThan(Date().timeIntervalSince(began), 4, "two boots at most")
        c.limits.ready = 5
        // Another game can start afterwards, once the page works.
        c.page = Self.real
        let again = await outcome(c, "state", ["moves": ["e2e4"]], within: 15)
        XCTAssertNotNil((try? again?.get()) as? [String: Any])
    }

    func testACallThatIsNeverAnsweredEndsAndTheNextGameStarts() async throws {
        let c = core("silent")
        let r = await outcome(c, "think", ["moves": ["e2e4"]], within: 15)
        XCTAssertNotNil(r, "the call must end")
        XCTAssertEqual(error(r) as? CoreError, .timedOut)
        let second = await outcome(c, "newGame", within: 15)
        XCTAssertNotNil(second, "the call must end")
        XCTAssertNotNil(error(second))
        c.page = Self.real
        let ping = await outcome(c, "ping", within: 15)
        XCTAssertEqual((try? ping?.get()) as? String, "pong")
    }

    /// A page that gets ready and then hangs is made again each time: its ready message counts as the page working.
    func testAPageThatGetsReadyAgainIsRecoveredAgain() async throws {
        let c = core("silent")
        let first = await outcome(c, "ping", within: 15)
        XCTAssertEqual(error(first) as? CoreError, .timedOut)
        for _ in 0..<200 where !c.isReady { try await Task.sleep(for: .milliseconds(20)) }
        let generation = c.generation
        let second = await outcome(c, "ping", within: 15)
        XCTAssertEqual(error(second) as? CoreError, .timedOut)
        XCTAssertNotNil(c.webView, "made again, not given up on")
        XCTAssertEqual(c.generation, generation + 1)
    }

    func testOnlyTheCurrentWebViewIsHeard() async throws {
        let c = core("empty")
        c.boot()
        let current = try XCTUnwrap(c.webView)
        c.receive(["id": 0, "ok": true, "value": "ready"], from: WKWebView())
        XCTAssertFalse(c.isReady, "a message from another web view")
        c.receive(["id": 0, "ok": true, "value": "ready"], from: current)
        XCTAssertTrue(c.isReady)
    }

    func testACancelledCallEndsOnce() async throws {
        let c = core("silent")
        let box = Box()
        let done = expectation(description: "cancelled")
        let task = Task { @MainActor in
            do { box.result = .success(try await c.call("ping")) } catch { box.result = .failure(error) }
            done.fulfill()
        }
        try await Task.sleep(for: .milliseconds(150))
        task.cancel()
        await fulfillment(of: [done], timeout: 8)
        XCTAssertTrue(error(box.result) is CancellationError)
        // The call's deadline passes after it was cancelled: nothing is resumed twice (that would trap).
        try await Task.sleep(for: .seconds(1.2))
    }

    /// The app's own deadlines sit above every limit core/host.js puts on an engine (30 s for each start step, 60 s
    /// for a search without a clock, the engine's whole clock with one), so they never end a real search.
    func testDeadlinesLeaveRoomForEveryRealSearch() {
        let c = Core()
        XCTAssertGreaterThanOrEqual(c.deadline("think", ["moves": []]), 150 + 20)
        XCTAssertLessThanOrEqual(c.deadline("think", ["moves": []]), 300)
        let clock: [String: Any] = ["wtime": 900_000, "btime": 600_000, "winc": 10_000, "binc": 10_000]
        XCTAssertGreaterThanOrEqual(c.deadline("think", ["clock": clock]), 900 + 90 + 20)
        XCTAssertGreaterThanOrEqual(c.deadline("newGame", [:]), 90 + 20)
        XCTAssertGreaterThanOrEqual(c.deadline("warm", [:]), 60 + 20)
        XCTAssertLessThanOrEqual(c.deadline("state", [:]), 60)
    }
}

/// Engine data downloads: cancelled or cut off at any step, the shelf never shows a pack that isn't whole.
final class PackInstallTests: XCTestCase {
    private func fixture() throws -> (Manifest, Data, URL, URL) {
        let tmp = FileManager.default.temporaryDirectory.appending(path: "packs-\(UUID().uuidString)", directoryHint: .isDirectory)
        let served = tmp.appending(path: "served/test-pack", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: served, withIntermediateDirectories: true)
        let net = Data((0..<5000).map { UInt8($0 % 251) })
        try net.write(to: served.appending(path: "net.nnue"))
        let m = Manifest(id: "test-pack", name: "Test", version: "1",
                         files: [.init(path: "engine.js", bytes: 3, sha256: "00"), .init(path: "net.nnue", bytes: net.count, sha256: Shelf.sha(net))],
                         entry: "engine.js")
        addTeardownBlock { try? FileManager.default.removeItem(at: tmp) }
        return (m, try JSONEncoder().encode(m), served, tmp.appending(path: "engines", directoryHint: .isDirectory))
    }

    private func names(_ root: URL) -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? []).sorted()
    }

    func testCancellingWhileTheLastFileIsCheckedInstallsNothing() async throws {
        let (m, raw, served, root) = try fixture()
        let task = Task {
            try await Shelf.fetch(m, raw: raw, into: root, from: served, step: { s in
                if case .checked = s { withUnsafeCurrentTask { $0?.cancel() } }
            }) { _ in }
        }
        do { try await task.value; XCTFail("a cancelled download must not finish") } catch {
            XCTAssertTrue(error is CancellationError, "\(error)")
        }
        XCTAssertFalse(Shelf.hasData(m, raw: raw, in: root.appending(path: m.id)))
        XCTAssertEqual(names(root), [], "nothing left behind")
    }

    func testAnInterruptedSwapKeepsThePackThatWasThere() async throws {
        let (m, raw, served, root) = try fixture()
        try await Shelf.fetch(m, raw: raw, into: root, from: served) { _ in }
        struct Cut: Error {}
        do {
            try await Shelf.fetch(m, raw: raw, into: root, from: served, step: { s in if case .swapping = s { throw Cut() } }) { _ in }
            XCTFail("the swap was cut")
        } catch {}
        XCTAssertTrue(Shelf.hasData(m, raw: raw, in: root.appending(path: m.id)), "the old pack is still whole")
        XCTAssertEqual(names(root), [m.id])
    }

    /// The app ends between moving the old pack aside and moving the new one in. The next launch puts the old one back.
    func testARelaunchAfterACutSwapRestoresThePack() async throws {
        let (m, raw, served, root) = try fixture()
        try await Shelf.fetch(m, raw: raw, into: root, from: served) { _ in }
        let fm = FileManager.default
        try fm.moveItem(at: root.appending(path: m.id), to: root.appending(path: Shelf.asideName(m.id)))
        try fm.createDirectory(at: root.appending(path: ".staging-\(m.id)-\(UUID().uuidString)"), withIntermediateDirectories: true)
        Shelf.migrate([(m, raw)], in: root)
        XCTAssertTrue(Shelf.hasData(m, raw: raw, in: root.appending(path: m.id)))
        XCTAssertEqual(names(root), [m.id])
    }
}

/// How long the slowest real work takes in the web view: an engine's first start (its network read) and a search
/// at the strongest level. Measures only; run with TEST_RUNNER_ZC_MEASURE=1 and the local pack server
/// (ios/scripts/packs-server.py on 127.0.0.1:8799) so the downloaded engines can be fetched.
@MainActor
final class BridgeTimingTests: XCTestCase {
    func testTheLongestStartsAndSearches() async throws {
        guard ProcessInfo.processInfo.environment["ZC_MEASURE"] != nil else { throw XCTSkip("measurement only") }
        let server = URL(string: "http://127.0.0.1:8799/")!
        for (m, raw) in Shelf.shared.catalog where m.needsDownload && !(Shelf.shared.engine(m.id)?.installed ?? false) {
            try? await Shelf.fetch(m, raw: raw, from: server.appending(path: m.id, directoryHint: .isDirectory)) { _ in }
        }
        Shelf.shared.refresh()
        // A busy middlegame (the Ruy Lopez, closed), where searches run longest.
        let moves = ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6", "e1g1", "f8e7", "f1e1", "b7b5", "a4b3", "d7d6", "c2c3", "e8g8"]
        for e in Shelf.shared.engines where e.installed {
            let core = Core()
            defer { core.close() }
            var began = Date()
            _ = try await core.call("newGame", ["engine": e.coreArgs])
            let start = Date().timeIntervalSince(began)
            let settings = try await core.call("settings", ["manifest": e.coreArgs["manifest"]!, "level": 10, "seed": 1])
            began = Date()
            let v = try await core.call("think", ["engine": e.coreArgs, "moves": moves, "settings": settings]) as? [String: Any]
            let search = Date().timeIntervalSince(began)
            print(String(format: "TIMING %@ start %.2fs level10 search %.2fs move %@", e.id, start, search, (v?["move"] as? String) ?? "-"))
        }
    }
}

/// A search the bridge gave up on (`CoreError.timedOut`) already waited out its whole deadline: the game says so at
/// once instead of waiting it out again. Other failures still get one more try.
@MainActor
final class EngineTimeoutTests: XCTestCase {
    private func game(_ think: @escaping @MainActor ([String: Any]) async throws -> Any) async throws -> GameModel {
        Core.shared.boot()
        let e = try XCTUnwrap(Shelf.shared.engine(Shelf.bundledID))
        let m = try await GameModel.begin(engine: e, player: "b", level: 1, adaptive: false)
        addTeardownBlock { @MainActor in GameLog.shared.abandon(m.record.id) }
        m.think = think
        return m
    }

    func testATimedOutSearchIsNotAskedAgain() async throws {
        var calls = 0
        let m = try await game { _ in calls += 1; throw CoreError.timedOut }
        await m.resume()
        for _ in 0..<100 where m.thinking { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(calls, 1)
        XCTAssertEqual(m.trouble, "\(m.engine.name) didn't answer. Try again.")
        XCTAssertFalse(m.thinking)
        XCTAssertTrue(m.record.moves.isEmpty)
    }

    func testAnUnavailableBridgeIsAskedOnceMore() async throws {
        var calls = 0
        let m = try await game { _ in calls += 1; throw CoreError.unavailable }
        await m.resume()
        for _ in 0..<100 where m.thinking { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(calls, 2)
        XCTAssertNotNil(m.trouble)
        XCTAssertFalse(m.thinking)
    }
}

/// A screen that goes away while its board is set up (its .task is cancelled) shows no error, and sets the board up
/// again when it comes back.
@MainActor
final class CancelledSetUpTests: XCTestCase {
    func testAPuzzleCutOffBySetUpStartsAgain() async throws {
        Core.shared.boot()
        let d = UserDefaults(suiteName: "cut-puzzle-\(UUID())")!
        let p = try XCTUnwrap(PuzzleSet.shared.daily?.puzzle(2))
        var cut = true
        let m = PuzzleModel(source: .daily(day: 2, puzzle: p, start: "2026-11-16"), defaults: d, rules: { fen, moves in
            if cut { cut = false; throw CancellationError() }
            return try await PuzzleModel.coreRules(fen, moves)
        }, pace: 0)
        await m.start()
        XCTAssertEqual(m.line, "", "no error for a screen that went away")
        XCTAssertNotEqual(m.phase, .empty)
        await m.start()
        XCTAssertEqual(m.phase, .solve, "set up again on the next appearance")
    }

    func testALessonCutOffBySetUpStartsAgain() async throws {
        Core.shared.boot()
        let lib = LessonLibrary(folder: LessonFixtures.folder)
        let lesson = try XCTUnwrap(lib.lesson("checkmates-scholars-mate"))
        var cut = true
        let m = LessonModel(lesson: lesson, store: LearnStore(defaults: UserDefaults(suiteName: "cut-lesson-\(UUID())")!), rules: { fen, moves in
            if cut { cut = false; throw CancellationError() }
            return try await PuzzleModel.coreRules(fen, moves)
        }, pace: 0)
        await m.start()
        XCTAssertNotEqual(m.phase, .broken, "no error for a screen that went away")
        await m.start()
        XCTAssertNotEqual(m.phase, .broken)
        XCTAssertNotEqual(m.phase, .loading, "set up again on the next appearance")
    }

    func testAGameScreenCutOffWhileReadingShowsNoTrouble() async throws {
        Core.shared.boot()
        _ = try await Core.shared.call("ping")
        let e = try XCTUnwrap(Shelf.shared.engine(Shelf.bundledID))
        let m = try await GameModel.begin(engine: e, player: "w", level: 1, adaptive: false)
        addTeardownBlock { @MainActor in GameLog.shared.abandon(m.record.id) }
        let t = Task { await m.resume() }
        t.cancel()
        await t.value
        XCTAssertNil(m.trouble)
        await m.resume()
        XCTAssertNil(m.trouble)
        XCTAssertFalse(m.snap.legal.isEmpty, "read again on the next appearance")
    }
}
