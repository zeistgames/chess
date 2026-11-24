import AuthenticationServices
import Foundation
import Observation
import Security
import UIKit

/// Signing in to Zeist. The sign-in runs on Zeist's site (Hosts.primary) in the system's secure sign-in window, which hands back a
/// one-time code through the zeist:// scheme; the code is swapped for a session token, kept in the Keychain.
/// Signed in, games in the log carry the account's owner tag, and puzzle progress and the daily puzzle are shared
/// with Zeist through the account (PuzzleSync).
@MainActor @Observable
final class Account: NSObject, ASWebAuthenticationPresentationContextProviding {
    static let shared = Account()
    static let base = Hosts.site

    struct Me: Codable, Equatable, Sendable {
        var handle: String?
        var display_name: String?
        var picture: String?
        var owner: String?
        var needs_handle: Bool?
        /// The account's choice on Zeist, "Help improve the chess computer". Nil when Zeist's answer didn't carry a
        /// plain yes or no: then the choice isn't known, and games wait (see EngineGames).
        var chess_archive: Bool?

        init(handle: String? = nil, display_name: String? = nil, picture: String? = nil, owner: String? = nil,
             needs_handle: Bool? = nil, chess_archive: Bool? = nil) {
            self.handle = handle; self.display_name = display_name; self.picture = picture; self.owner = owner
            self.needs_handle = needs_handle; self.chess_archive = chess_archive
        }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            handle = try c.decodeIfPresent(String.self, forKey: .handle)
            display_name = try c.decodeIfPresent(String.self, forKey: .display_name)
            picture = try c.decodeIfPresent(String.self, forKey: .picture)
            owner = try c.decodeIfPresent(String.self, forKey: .owner)
            needs_handle = try c.decodeIfPresent(Bool.self, forKey: .needs_handle)
            chess_archive = try? c.decode(Bool.self, forKey: .chess_archive)   // anything but true or false: not known
        }
    }

    private(set) var me: Me?
    /// The network, replaceable in tests.
    var fetch: @MainActor (URLRequest) async throws -> (Data, URLResponse) = { try await URLSession.shared.data(for: $0) }
    private(set) var busy = false
    var problem: String?

    var signedIn: Bool { me != nil }
    var handle: String? { me?.handle }
    var owner: String? { me?.owner }
    /// A session is held, whether or not Zeist has been heard from yet.
    var hasSession: Bool { Keychain.token != nil }
    /// A new account that has no username yet: it chooses one before anything else (UsernameScreen).
    var needsHandle: Bool { me != nil && (me?.needs_handle == true || me?.handle == nil) }
    /// How many sheets that sign-in can start from are on screen (SignInSheet, and any sheet it sits on). The username
    /// screen waits until they have all gone: UIKit refuses to present it over a sheet that is still closing, and it
    /// would then never come up for a new account.
    var signInSheets = 0
    /// Whether the username screen shows (Root): a new account with no username, and nothing in the way.
    var asksForHandle: Bool { needsHandle && signInSheets == 0 }

    private override init() {
        super.init()
        if Keychain.token != nil, let data = UserDefaults.standard.data(forKey: "account.me") {
            me = try? JSONDecoder().decode(Me.self, from: data)
        }
        // Puzzles played signed out (or by a build that kept one copy for the device) join the account's copy.
        if let owner = me?.owner { PuzzleProgress.join(owner: owner) }
    }

    /// Checks the token with Zeist. A token it no longer knows signs you out; offline keeps what was known.
    /// Returns whether what is known now is fresh: Zeist answered for the session held, or there is no session.
    @discardableResult
    func refresh() async -> Bool {
        guard let token = Keychain.token else { me = nil; return true }
        var req = URLRequest(url: Self.base.appending(path: "/api/me"), timeoutInterval: 15)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        guard let (data, response) = try? await fetch(req),
              let status = (response as? HTTPURLResponse)?.statusCode else { return false }
        // An answer counts only for the session it was asked for: a newer sign-in (or sign-out) since then wins.
        guard Keychain.token == token else { return false }
        if status == 401 {
            forget()
            return true
        }
        struct Answer: Decodable { var user: Me? }
        guard status == 200, let a = try? JSONDecoder().decode(Answer.self, from: data) else { return false }
        if let u = a.user { keep(u) } else { forget() }
        return true
    }

    /// Deletes the Zeist account itself (DELETE /api/me), everywhere, and signs this iPhone out. Games on this
    /// iPhone stay. Returns whether Zeist confirmed it; on anything else nothing here changes.
    func delete() async -> Bool {
        guard let token = Keychain.token else { return false }
        var req = URLRequest(url: Self.base.appending(path: "/api/me"), timeoutInterval: 20)
        req.httpMethod = "DELETE"
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        let was = owner
        struct Answer: Decodable { var ok: Bool? }
        var done = false
        if let (data, response) = try? await fetch(req), (response as? HTTPURLResponse)?.statusCode == 200 {
            done = (try? JSONDecoder().decode(Answer.self, from: data))?.ok == true
        }
        if !done {
            // The answer may have been lost on the way back: ask who this session is. If Zeist no longer knows it,
            // refresh has signed out and the account is gone.
            guard Keychain.token == token, await refresh(), Keychain.token == nil else { return false }
        }
        // Forget only the session whose account was deleted: a newer sign-in since then stays.
        if Keychain.token == token { forget() }
        if let was {
            GameLog.shared.release(owner: was)
            EngineGames.forget(owner: was)
        }
        return true
    }

    /// Why a username can't be had, or nil when it is free (GET /api/handles/<name>).
    func handleProblem(_ handle: String) async -> String? {
        var req = URLRequest(url: Self.base.appending(path: "/api/handles/\(handle)"), timeoutInterval: 15)
        if let token = Keychain.token { req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization") }
        struct R: Decodable { var ok: Bool; var message: String? }
        guard let (data, response) = try? await fetch(req), (response as? HTTPURLResponse)?.statusCode == 200,
              let r = try? JSONDecoder().decode(R.self, from: data) else { return "Can't check right now." }
        return r.ok ? nil : (r.message ?? "That username isn't available.")
    }

    /// Takes a username for the account signed in (PUT /api/me/handle). Returns why it didn't, or nil once it has.
    func claim(_ handle: String) async -> String? {
        guard let token = Keychain.token else { return "That didn't save. Try again." }
        var req = URLRequest(url: Self.base.appending(path: "/api/me/handle"), timeoutInterval: 20)
        req.httpMethod = "PUT"
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["handle": handle])
        struct Problem: Decodable { var message: String? }
        guard let (data, response) = try? await fetch(req), let status = (response as? HTTPURLResponse)?.statusCode else {
            ReviewRequest.shared.record(.trouble)
            return "That didn't save. Try again."
        }
        guard (200..<300).contains(status) else {
            return (try? JSONDecoder().decode(Problem.self, from: data))?.message ?? "That didn't save. Try again."
        }
        await refresh()
        Feel.shared.select()
        return nil
    }

    private func keep(_ u: Me) {
        me = u
        UserDefaults.standard.set(try? JSONEncoder().encode(u), forKey: "account.me")
        if let owner = u.owner {
            GameLog.shared.stamp(owner: owner, handle: u.handle)
            // Whoever signs in takes over the guest's puzzle progress on this device; then the account's is fetched.
            PuzzleProgress.join(owner: owner)
            GameCenter.shared.recount()
            Task { await PuzzleSync.shared.sync() }
            Task { await RatedFinishes.flush() }
        }
    }

    private func forget() {
        Keychain.token = nil
        me = nil
        UserDefaults.standard.removeObject(forKey: "account.me")
    }

    private let signInFailed = "That sign-in didn't go through. Try again."

    private func restrictionMessage() async -> String {
        struct Notice: Decodable { var message: String }
        let req = URLRequest(url: Self.base.appending(path: "/auth/restriction"), timeoutInterval: 10)
        guard let (data, response) = try? await fetch(req),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let notice = try? JSONDecoder().decode(Notice.self, from: data) else { return signInFailed }
        return notice.message
    }

    /// provider: "apple" or "google".
    func signIn(_ provider: String) async {
        problem = nil
        busy = true
        defer { busy = false }
        #if DEBUG
        if let stub = SignUpStub.signIn { await stub(); return }
        #endif
        var c = URLComponents(url: Self.base.appending(path: "/auth/\(provider)"), resolvingAgainstBaseURL: false)!
        c.queryItems = [URLQueryItem(name: "return", value: "/app")]
        do {
            let back = try await webSignIn(c.url!)
            let items = URLComponents(url: back, resolvingAgainstBaseURL: false)?.queryItems ?? []
            if let refusal = items.first(where: { $0.name == "error" }) {
                guard refusal.value == "account_restricted" else { throw PackError("refused") }
                problem = await restrictionMessage()
                return
            }
            guard let code = items.first(where: { $0.name == "code" })?.value else { throw PackError("no code") }
            var req = URLRequest(url: Self.base.appending(path: "/auth/app/exchange"), timeoutInterval: 20)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try JSONSerialization.data(withJSONObject: ["code": code])
            let (data, _) = try await fetch(req)
            struct Exchange: Decodable { var ok: Bool; var token: String?; var error: String?; var message: String? }
            let exchange = try JSONDecoder().decode(Exchange.self, from: data)
            if exchange.error == "account_restricted" {
                problem = exchange.message ?? signInFailed
                return
            }
            guard exchange.ok, let token = exchange.token else { throw PackError("exchange") }
            Keychain.token = token
            await refresh()
            if me == nil { throw PackError("me") }
            Feel.shared.select()
        } catch let e as ASWebAuthenticationSessionError where e.code == .canceledLogin {
            return
        } catch {
            problem = signInFailed
            ReviewRequest.shared.record(.trouble)
        }
    }

    func signOut() async {
        if let token = Keychain.token {
            var req = URLRequest(url: Self.base.appending(path: "/auth/signout"), timeoutInterval: 10)
            req.httpMethod = "POST"
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            _ = try? await fetch(req)
            // Forget only the session that asked to sign out: a newer sign-in since then stays.
            guard Keychain.token == token else { return }
        }
        forget()
    }

    private func webSignIn(_ url: URL) async throws -> URL {
        try await withCheckedThrowingContinuation { c in
            let s = ASWebAuthenticationSession(url: url, callback: .customScheme("zeist")) { back, error in
                if let back { c.resume(returning: back) } else { c.resume(throwing: error ?? PackError("none")) }
            }
            s.presentationContextProvider = self
            s.prefersEphemeralWebBrowserSession = true
            s.start()
        }
    }

    nonisolated func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        MainActor.assumeIsolated {
            UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first ?? ASPresentationAnchor()
        }
    }
}

/// The session token, in the Keychain, on this device only.
enum Keychain {
    private static let service = "st.zei.Chess.session"

    static var token: String? {
        get {
            let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                    kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne]
            var out: AnyObject?
            guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
            return String(data: d, encoding: .utf8)
        }
        set {
            let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service]
            SecItemDelete(q as CFDictionary)
            guard let newValue else { return }
            var add = q
            add[kSecValueData as String] = Data(newValue.utf8)
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            SecItemAdd(add as CFDictionary, nil)
        }
    }
}
