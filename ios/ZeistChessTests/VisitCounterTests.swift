import CryptoKit
import XCTest
@testable import ZeistChess

@MainActor
final class VisitCounterTests: XCTestCase {
    func testGuestCanAnswerOnceAndTheAccountBatchCarriesNoCode() async throws {
        let suite = "visits.test." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        var guest = true
        var sent: [Measure.Submission] = []
        let measure = Measure(defaults: defaults, version: "2.0", country: { "IN" }, isGuest: { guest }) { body in
            sent.append(body)
            return .init(delivered: true, keepDays: 30)
        }

        measure.refresh()
        XCTAssertNil(defaults.string(forKey: "visits.code"))
        XCTAssertTrue(measure.canShowQuestion)
        measure.showQuestion()
        measure.showQuestion()
        XCTAssertTrue(measure.questionVisible)
        measure.answer(true)
        XCTAssertFalse(measure.questionVisible)
        XCTAssertFalse(measure.canShowQuestion)
        let code = try XCTUnwrap(defaults.string(forKey: "visits.code"))
        XCTAssertEqual(code.range(of: "^[A-Za-z0-9_-]{21}[AQgw]$", options: .regularExpression).map { String(code[$0]) }, code)

        measure.record(.view)
        measure.flush()
        for _ in 0..<100 {
            if sent.count == 2 { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        guest = false
        measure.refresh()
        measure.record(.view)
        measure.flush()
        for _ in 0..<100 {
            if sent.count == 3 { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertEqual(sent.first { $0.choice != nil }?.choice, "yes")
        let view = try XCTUnwrap(sent.first { $0.guest == true })
        XCTAssertEqual(view.vid, code)
        XCTAssertEqual(view.app, "chess")
        XCTAssertEqual(view.version, "2.0")
        XCTAssertEqual(view.events?.first?.game, "chess")
        XCTAssertNil(sent.first { $0.guest == false }?.vid)
        XCTAssertFalse(measure.canShowQuestion)
    }

    func testWithdrawalKeepsOnlyAHashUntilTheServerAcknowledgesIt() async throws {
        let suite = "visits.test." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        var sent: [Measure.Submission] = []
        func counter() -> Measure {
            Measure(defaults: defaults, version: "2.0", country: { "US" }, isGuest: { true }) { body in
                sent.append(body)
                return .init(delivered: sent.count > 1)
            }
        }
        let offline = counter()
        offline.reachabilityChanged(false)
        offline.refresh()
        let code = try XCTUnwrap(defaults.string(forKey: "visits.code"))
        let hash = SHA256.hash(data: Data(code.utf8)).map { String(format: "%02x", $0) }.joined()
        offline.record(.view)
        offline.set(false)
        XCTAssertNil(defaults.string(forKey: "visits.code"))
        XCTAssertEqual(defaults.stringArray(forKey: "visits.withdrawals"), [hash])
        XCTAssertTrue(sent.isEmpty)

        let reopened = counter()
        reopened.refresh()
        for _ in 0..<100 {
            if !sent.isEmpty { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertEqual(defaults.stringArray(forKey: "visits.withdrawals"), [hash])
        reopened.reachabilityChanged(false)
        reopened.reachabilityChanged(true)
        for _ in 0..<100 {
            if defaults.object(forKey: "visits.withdrawals") == nil { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertNil(defaults.object(forKey: "visits.withdrawals"))
        XCTAssertEqual(sent.compactMap(\.forget), [hash, hash])
        XCTAssertTrue(sent.allSatisfy { $0.vid == nil && $0.events == nil })
    }

    func testPrivacyReturnsToAnUnansweredQuestion() async throws {
        let suite = "visits.test." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        var answers: [String] = []
        let counter = Measure(defaults: defaults, version: "1.0", country: { "IN" }, isGuest: { true }) { body in
            if let choice = body.choice { answers.append(choice) }
            return .init(delivered: true)
        }
        counter.showQuestion()
        counter.closeQuestionForPrivacy()
        counter.dismissQuestion()
        XCTAssertFalse(counter.questionVisible)
        XCTAssertTrue(counter.canShowQuestion)
        XCTAssertNil(defaults.object(forKey: "visits.consent"))
        counter.showQuestion()
        XCTAssertTrue(counter.questionVisible)
        counter.answer(false)
        for _ in 0..<100 {
            if !answers.isEmpty { break }
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertEqual(answers, ["no"])
    }

    func testTheAnalyticsRequestIdentifiesTheDeviceAndEncodesTheGameBatch() async throws {
        let events: [Measure.PlayEvent] = [
            .init(event: .view, mode: nil, outcome: nil),
            .init(event: .start, mode: .computer, outcome: nil),
            .init(event: .finish, mode: .computer, outcome: "win"),
            .init(event: .solve, mode: .dailyPuzzle, outcome: nil),
        ]
        let batch = Measure.Submission(version: "1.0", region: "IN", events: events, guest: true,
                                       vid: String(repeating: "A", count: 22), consent: "yes", sentAt: 1)
        let phoneRequest = await Measure.request(for: batch, idiom: .phone)
        let padRequest = await Measure.request(for: batch, idiom: .pad)
        let phone = try XCTUnwrap(phoneRequest)
        XCTAssertEqual(phone.value(forHTTPHeaderField: "User-Agent"), "ZeistChess/1.0 (iPhone)")
        XCTAssertEqual(padRequest?.value(forHTTPHeaderField: "User-Agent"), "ZeistChess/1.0 (iPad)")
        XCTAssertEqual(phone.value(forHTTPHeaderField: "X-Zeist-Analytics"), "1")
        XCTAssertFalse(phone.httpShouldHandleCookies)
        XCTAssertNil(phone.value(forHTTPHeaderField: "Authorization"))

        let body = try XCTUnwrap(phone.httpBody)
        let attachment = XCTAttachment(data: body, uniformTypeIdentifier: "public.json")
        attachment.name = "chess-analytics-batch"
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    func testLegacyChoiceStillControlsTheNewCode() throws {
        let suite = "visits.test." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(false, forKey: "measure.on")
        let measure = Measure(defaults: defaults, version: "2.0", country: { "US" }, isGuest: { true }) { _ in
            .init(delivered: false)
        }
        measure.refresh()
        XCTAssertFalse(measure.on)
        XCTAssertFalse(measure.canShowQuestion)
        XCTAssertNil(defaults.string(forKey: "visits.code"))
    }
}
