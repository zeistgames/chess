import Foundation

/// The daily puzzle's first day, as Zeist says it. GET /api/dailies (no sign-in, no cookie) answers
/// `{"from": "YYYY-MM-DD"}`, the day of daily No. 1 (day 0 here), or `{"from": null}` while the dailies are held.
/// The start is Zeist's switch, not this app's: the bundled daily.json's own start is not read.
///
/// The last answer is kept on this iPhone, so the daily works offline; a fetch that fails or does not read keeps
/// what was there and is never taken as a date. Before any answer there is no daily.
///
/// When the start heard changes (the first answer included), every daily record here goes: each owner's days,
/// misses and unsent day rows. Days are counted from the start, so a day kept under an old start would count toward
/// the wrong day, and Zeist holds no rows from before it either.
@MainActor
enum DailyFrom {
    static let key = "daily.from"

    /// The network: GET /api/dailies, answering the body and the status. Replaced in tests, which never reach Zeist.
    static var fetch: @MainActor () async throws -> (Data, Int) = {
        var req = URLRequest(url: Hosts.site.appending(path: "/api/dailies"), timeoutInterval: 10)
        req.httpShouldHandleCookies = false
        let (data, response) = try await URLSession(configuration: .ephemeral).data(for: req)
        return (data, (response as? HTTPURLResponse)?.statusCode ?? 0)
    }

    /// What was last heard: nil before any answer, "" for null (held), or the date.
    static func heard(_ defaults: UserDefaults = .standard) -> String? { defaults.string(forKey: key) }

    /// The start now: the last date heard, or nil (never heard, or held).
    static func current(_ defaults: UserDefaults = .standard) -> String? {
        guard let s = heard(defaults), DailyCalendar.parse(s) != nil else { return nil }
        return s
    }

    /// An answer's `from`: .some(nil) for null, .some(date) for a date, nil when the answer does not read.
    nonisolated static func read(_ data: Data) -> String?? {
        guard let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let v = root["from"] else { return nil }
        if v is NSNull { return .some(nil) }
        guard let s = v as? String, DailyCalendar.parse(s) != nil else { return nil }
        return .some(s)
    }

    /// Asks Zeist once. Answers whether the start changed (and the records were dropped).
    @discardableResult
    static func refresh(_ defaults: UserDefaults = .standard) async -> Bool {
        #if DEBUG
        // A debug build given its own start (-daily-start) never asks, so tests keep the days they set up.
        if Debug.value("-daily-start") != nil { return false }
        #endif
        guard let (data, status) = try? await fetch(), status == 200, let from = read(data) else { return false }
        let changed = apply(from, defaults)
        if changed { PuzzleSync.shared.reread() }
        return changed
    }

    /// Keeps a start heard from Zeist. A start that differs from the last one heard drops every daily record first.
    @discardableResult
    static func apply(_ from: String?, _ defaults: UserDefaults = .standard) -> Bool {
        let now = from ?? ""
        guard heard(defaults) != now else { return false }
        dropRecords(defaults)
        defaults.set(now, forKey: key)
        return true
    }

    /// Every owner's daily days, misses and unsent day rows, gone. The rest of puzzle progress is left as it is.
    static func dropRecords(_ defaults: UserDefaults = .standard) {
        let base = PuzzleProgress.key
        for k in defaults.dictionaryRepresentation().keys where k == base || k.hasPrefix(base + ".") {
            guard let data = defaults.data(forKey: k), var p = try? JSONDecoder().decode(PuzzleProgress.self, from: data) else { continue }
            p.daily = nil
            p.dailyMissed = nil
            p.out?.daily = [:]
            if let d = try? JSONEncoder().encode(p) { defaults.set(d, forKey: k) }
        }
    }
}
