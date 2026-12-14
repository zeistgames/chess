import Foundation

/// The daily puzzle's first day, as Zeist says it. GET /api/dailies (no sign-in, no cookie) answers
/// `{"from": "YYYY-MM-DD"}`, the day of daily No. 1 (day 0 here), or `{"from": null}` while the dailies are held.
/// The start is Zeist's switch, not this app's: the bundled daily.json's own start is not read.
///
/// The last answer is kept on this iPhone, so the daily works offline; a fetch that fails or does not read keeps
/// what was there and is never taken as a date. Before any answer there is no daily.
///
/// Every daily record here (each owner's days, misses and unsent day rows) goes on the rule the Zeist app and site
/// follow: only when a start later than the last date heard arrives, and once on the very first
/// answer this device hears, which covers records from a build before the start came from Zeist. A hold (null)
/// clears nothing, and neither does a hold followed by the same date again: days are counted from the start, so the
/// same start keeps every day meaning the same puzzle. A start earlier than the last date heard is taken as the start
/// but clears nothing (starts only move forward on Zeist; an earlier one is an old copy).
@MainActor
enum DailyFrom {
    static let key = "daily.from"
    /// The last date heard, kept through holds, so a hold followed by the same date clears nothing.
    static let lastKey = "daily.lastFrom"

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
        // Only YYYY-MM-DD, zero-padded, so dates compare in order as text (apply); DailyCalendar.parse alone would
        // take "2026-2-1", which sorts after "2026-10-01".
        guard let s = v as? String, s.wholeMatch(of: #/\d{4}-\d{2}-\d{2}/#) != nil, DailyCalendar.parse(s) != nil else { return nil }
        return .some(s)
    }

    /// The last date heard, through any hold since. Before this key existed the last answer was the only record.
    static func lastDate(_ defaults: UserDefaults = .standard) -> String? {
        if let s = defaults.string(forKey: lastKey), s.wholeMatch(of: #/\d{4}-\d{2}-\d{2}/#) != nil, DailyCalendar.parse(s) != nil { return s }
        return current(defaults)
    }

    /// Asks Zeist once. Answers whether the daily records were dropped.
    @discardableResult
    static func refresh(_ defaults: UserDefaults = .standard) async -> Bool {
        #if DEBUG
        // A debug build given its own start (-daily-start) never asks, so tests keep the days they set up.
        if Debug.value("-daily-start") != nil { return false }
        #endif
        guard let (data, status) = try? await fetch(), status == 200, let from = read(data) else { return false }
        let before = heard(defaults)
        let dropped = apply(from, defaults)
        // Screens read again on a new start or dropped records, so the daily entry comes and goes with the answer.
        if dropped || heard(defaults) != before { PuzzleSync.shared.reread() }
        return dropped
    }

    /// Keeps a start heard from Zeist. Drops every daily record first on the first answer ever heard here, or when the
    /// start is a date later than the last date heard. Answers whether the records were dropped.
    @discardableResult
    static func apply(_ from: String?, _ defaults: UserDefaults = .standard) -> Bool {
        let first = heard(defaults) == nil
        let last = lastDate(defaults)
        // YYYY-MM-DD compares in date order as text.
        let later = from.map { f in last.map { f > $0 } ?? true } ?? false
        let drop = first || later
        if drop { dropRecords(defaults) }
        defaults.set(from ?? "", forKey: key)
        if let from, later || last == nil { defaults.set(from, forKey: lastKey) }
        return drop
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
