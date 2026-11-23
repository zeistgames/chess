import CryptoKit
import Foundation
import Network
import Observation
import UIKit

@MainActor @Observable
final class Measure {
    enum Mode: String, Encodable, Sendable {
        case computer, rated, puzzle
        case dailyPuzzle = "daily_puzzle"
    }

    enum Event: String, Encodable, Sendable {
        case view = "page_view"
        case start = "game_start"
        case finish = "game_finish"
        case solve = "puzzle_solve"

        var limit: Int { self == .view ? 1 : 4 }
    }

    struct PlayEvent: Encodable, Sendable {
        let event: Event
        let game = "chess"
        let mode: Mode?
        let outcome: String?
    }

    struct Submission: Encodable, Sendable {
        let platform = "app"
        let app = "chess"
        let version: String
        let region: String?
        var events: [PlayEvent]? = nil
        var guest: Bool? = nil
        var vid: String? = nil
        var consent: String? = nil
        var sentAt: Int64? = nil
        var choice: String? = nil
        var forget: String? = nil
    }

    struct Receipt: Sendable {
        var delivered: Bool
        var keepDays: Int? = nil
    }

    private enum Consent: String {
        case yes, no, seen
    }

    private enum Setting {
        static let earlier = "measure.on"
        static let consent = "visits.consent"
        static let code = "visits.code"
        static let used = "visits.used"
        static let keepDays = "visits.keepDays"
        static let withdrawals = "visits.withdrawals"
    }

    private static let preview: Bool = {
        #if DEBUG
        ProcessInfo.processInfo.arguments.contains("-consent-ask")
        #else
        false
        #endif
    }()

    private static let isTest: Bool = {
        #if DEBUG
        let process = ProcessInfo.processInfo
        return preview || process.arguments.contains("-reset") || process.arguments.contains("-zeist-site")
            || NSClassFromString("XCTestCase") != nil || process.environment["XCTestSessionIdentifier"] != nil
            || process.environment["XCTestConfigurationFilePath"] != nil
        #else
        return false
        #endif
    }()

    static let shared = Measure(
        version: Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0",
        country: { preview ? "NL" : Locale.current.region?.identifier },
        isGuest: { !Account.shared.hasSession && !Account.shared.signedIn },
        enabled: !isTest, previewQuestion: preview
    ) { body in
        guard let request = await request(for: body, idiom: UIDevice.current.userInterfaceIdiom),
              let (_, response) = try? await Account.shared.fetch(request),
              let http = response as? HTTPURLResponse, http.statusCode == 204 else {
            return Receipt(delivered: false)
        }
        let days = http.value(forHTTPHeaderField: "X-Zeist-Visitor-Idle-Days").flatMap(Int.init)
        let recorded = http.value(forHTTPHeaderField: "X-Zeist-Visitor-Recorded") == "1"
        return Receipt(delivered: true, keepDays: recorded && (days == 30 || days == 365) ? days : nil)
    }

    private let defaults: UserDefaults
    private let version: String
    private let country: () -> String?
    private let isGuest: () -> Bool
    private let enabled: Bool
    private let previewQuestion: Bool
    private let now: () -> Date
    private let deliver: (Submission) async -> Receipt
    private var consent: Consent?
    private var available = true
    private var monitor: NWPathMonitor?
    private var batched: [PlayEvent] = []
    private var batchWasGuest: Bool?
    private var timer: Task<Void, Never>?
    private var sendingWithdrawal = false
    private(set) var questionVisible = false

    init(defaults: UserDefaults = .standard, version: String, country: @escaping () -> String?,
         isGuest: @escaping () -> Bool, enabled: Bool = true, previewQuestion: Bool = false,
         now: @escaping () -> Date = Date.init, deliver: @escaping (Submission) async -> Receipt) {
        self.defaults = defaults
        self.version = version
        self.country = country
        self.isGuest = isGuest
        self.enabled = enabled
        self.previewQuestion = previewQuestion
        self.now = now
        self.deliver = deliver
        consent = defaults.string(forKey: Setting.consent).flatMap(Consent.init(rawValue:))
        if consent == nil, let old = defaults.object(forKey: Setting.earlier) as? Bool {
            consent = old ? .yes : .no
        }
    }

    private var region: String? { country()?.uppercased() }

    static func mustAsk(region: String?) -> Bool {
        guard let region = region?.uppercased() else { return true }
        return !AnalyticsRegions.known.contains(region) || AnalyticsRegions.ask.contains(region)
    }

    static func allowed(saved: Bool?, mustAsk: Bool) -> Bool { saved ?? !mustAsk }

    var on: Bool { Self.allowed(saved: consent.map { $0 == .yes }, mustAsk: Self.mustAsk(region: region)) }
    var canShowQuestion: Bool {
        (enabled || previewQuestion) && consent == nil && isGuest() && Self.mustAsk(region: region)
    }

    func startMonitoring() {
        guard enabled, monitor == nil else { return }
        refresh()
        let network = NWPathMonitor()
        monitor = network
        network.pathUpdateHandler = { [weak self] path in
            let reachable = path.status == .satisfied
            Task { @MainActor in self?.reachabilityChanged(reachable) }
        }
        network.start(queue: DispatchQueue(label: "Visits network"))
    }

    func reachabilityChanged(_ reachable: Bool) {
        available = reachable
        if reachable { retryWithdrawals() } else { discard() }
    }

    func refresh() {
        if let batchWasGuest, batchWasGuest != isGuest() { discard() }
        if !isGuest() { dismissQuestion() }
        if consent == .no, enabled { removeCode() }
        _ = code()
        retryWithdrawals()
    }

    func showQuestion() {
        guard canShowQuestion else { return }
        save(.seen)
        questionVisible = true
    }

    func answer(_ yes: Bool) {
        guard questionVisible, isGuest() else { dismissQuestion(); return }
        questionVisible = false
        set(yes)
        reportAnswer(yes ? "yes" : "no")
    }

    func closeQuestionForPrivacy() {
        guard questionVisible else { return }
        questionVisible = false
        save(nil)
    }

    func dismissQuestion() {
        guard questionVisible else { return }
        questionVisible = false
        reportAnswer("ignored")
    }

    func set(_ yes: Bool) {
        save(yes ? .yes : .no)
        if yes {
            _ = code()
        } else if enabled {
            removeCode()
            discard()
            retryWithdrawals()
        }
    }

    private func save(_ answer: Consent?) {
        consent = answer
        if enabled || previewQuestion { defaults.set(answer?.rawValue, forKey: Setting.consent) }
    }

    private func code() -> String? {
        guard enabled, isGuest(), on else { return nil }
        let now = now().timeIntervalSince1970
        let days = defaults.integer(forKey: Setting.keepDays) == 365 ? 365.0 : 30.0
        let last = defaults.double(forKey: Setting.used)
        if let code = defaults.string(forKey: Setting.code), last > now - days * 86_400 { return code }
        let bytes = (0..<16).map { _ in UInt8.random(in: .min ... .max) }
        let value = Data(bytes).base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        defaults.set(30, forKey: Setting.keepDays)
        defaults.set(now, forKey: Setting.used)
        defaults.set(value, forKey: Setting.code)
        return value
    }

    private func removeCode() {
        guard let value = defaults.string(forKey: Setting.code) else { return }
        let digest = SHA256.hash(data: Data(value.utf8)).map { String(format: "%02x", $0) }.joined()
        if !withdrawals.contains(digest) { withdrawals.append(digest) }
        defaults.removeObject(forKey: Setting.code)
        defaults.removeObject(forKey: Setting.used)
        defaults.removeObject(forKey: Setting.keepDays)
    }

    private var withdrawals: [String] {
        get { defaults.stringArray(forKey: Setting.withdrawals) ?? [] }
        set {
            if newValue.isEmpty { defaults.removeObject(forKey: Setting.withdrawals) }
            else { defaults.set(newValue, forKey: Setting.withdrawals) }
        }
    }

    private func retryWithdrawals() {
        guard enabled, available, !sendingWithdrawal, !withdrawals.isEmpty else { return }
        sendingWithdrawal = true
        Task { [weak self] in
            guard let self else { return }
            defer { sendingWithdrawal = false }
            while available, let next = withdrawals.first {
                var body = submission()
                body.forget = next
                let receipt = await deliver(body)
                guard receipt.delivered else { return }
                withdrawals.removeAll { $0 == next }
            }
        }
    }

    func record(_ event: Event, mode: Mode? = nil, outcome: String? = nil) {
        guard enabled, available else { return }
        let guest = isGuest()
        if let batchWasGuest, batchWasGuest != guest { discard() }
        if batched.filter({ $0.event == event }).count == event.limit { flush() }
        batched.append(PlayEvent(event: event, mode: mode, outcome: outcome))
        batchWasGuest = guest
        if batched.count == 16 { flush(); return }
        guard timer == nil else { return }
        timer = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(1)) } catch { return }
            self?.flush()
        }
    }

    func flush() {
        defer { discard() }
        guard available, let guest = batchWasGuest, guest == isGuest(), !batched.isEmpty else { return }
        var body = submission()
        body.events = batched
        body.guest = guest
        if let value = code() {
            body.vid = value
            body.consent = consent == .yes ? "yes" : "default"
            body.sentAt = Int64(now().timeIntervalSince1970 * 1_000)
        }
        Task { [weak self] in
            guard let self, available else { return }
            if let value = body.vid, !canSend(value) { return }
            let receipt = await deliver(body)
            guard let days = receipt.keepDays, let value = body.vid, canSend(value) else { return }
            defaults.set(now().timeIntervalSince1970, forKey: Setting.used)
            if days == 365 || defaults.integer(forKey: Setting.keepDays) != 365 {
                defaults.set(days, forKey: Setting.keepDays)
            }
        }
    }

    private func canSend(_ value: String) -> Bool {
        isGuest() && on && defaults.string(forKey: Setting.code) == value
    }

    private func discard() {
        batched.removeAll(keepingCapacity: true)
        batchWasGuest = nil
        timer?.cancel()
        timer = nil
    }

    private func reportAnswer(_ answer: String) {
        guard enabled, available else { return }
        var body = submission()
        body.choice = answer
        Task { [deliver] in _ = await deliver(body) }
    }

    private func submission() -> Submission {
        let code = region.flatMap { $0.utf8.count == 2 && $0.utf8.allSatisfy { (65...90).contains($0) } ? $0 : nil }
        return Submission(version: version, region: code)
    }

    nonisolated static func request(for body: Submission, idiom: UIUserInterfaceIdiom) async -> URLRequest? {
        var request = URLRequest(url: Hosts.page("api/analytics"), timeoutInterval: 10)
        request.httpMethod = "POST"
        request.httpShouldHandleCookies = false
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("1", forHTTPHeaderField: "X-Zeist-Analytics")
        request.setValue("ZeistChess/\(body.version) (\(idiom == .pad ? "iPad" : "iPhone"))", forHTTPHeaderField: "User-Agent")
        guard let data = try? JSONEncoder().encode(body), data.count <= 8192 else { return nil }
        request.httpBody = data
        return request
    }
}
