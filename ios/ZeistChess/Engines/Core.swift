import Foundation
import UIKit
import WebKit

/// Serves the web view its files: zchess://app/core/... from the app, and zchess://app/engines/<id>/...: program files
/// (PackFiles) only ever from the app, data files from Application Support (downloaded) or the app. Nothing else.
final class SchemeHandler: NSObject, WKURLSchemeHandler {
    static let scheme = "zchess"
    /// Pages served at zchess://app/test/<name>, for tests that need a page other than core/index.html.
    private let pages: [String: Data]

    init(pages: [String: Data] = [:]) { self.pages = pages }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { task.didFailWithError(URLError(.fileDoesNotExist)); return }
        let page = url.host() == "app" && url.path().hasPrefix("/test/") ? pages[String(url.path().dropFirst(6))] : nil
        guard page != nil || Self.file(for: url) != nil else {
            task.didFailWithError(URLError(.fileDoesNotExist)); return
        }
        do {
            let file = Self.file(for: url) ?? url
            let data = try page ?? Data(contentsOf: file, options: .mappedIfSafe)
            let headers = ["Content-Type": Self.mime(file.pathExtension), "Content-Length": "\(data.count)", "Cache-Control": "no-store"]
            let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers)!
            task.didReceive(response)
            task.didReceive(data)
            task.didFinish()
        } catch {
            task.didFailWithError(error)
        }
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}

    static func file(for url: URL) -> URL? {
        guard url.scheme == scheme, url.host() == "app" else { return nil }
        let parts = url.path().split(separator: "/").map(String.init).compactMap { $0.removingPercentEncoding }
        guard !parts.contains(".."), let first = parts.first else { return nil }
        let rest = parts.dropFirst().joined(separator: "/")
        switch first {
        case "core":
            return existing(Places.core.appending(path: rest))
        case "engines":
            guard parts.count >= 3 else { return nil }
            let id = parts[1], inner = parts.dropFirst(2).joined(separator: "/")
            let bundled = existing(Places.bundledEngines.appending(path: "\(id)/\(inner)"))
            guard PackFiles.isData(inner) else { return bundled }
            return existing(Places.engines.appending(path: "\(id)/\(inner)")) ?? bundled
        default:
            return nil
        }
    }

    private static func existing(_ u: URL) -> URL? { FileManager.default.fileExists(atPath: u.path) ? u : nil }

    static func mime(_ ext: String) -> String {
        switch ext.lowercased() {
        case "html": "text/html; charset=utf-8"
        case "js", "mjs": "text/javascript; charset=utf-8"
        case "json": "application/json"
        case "wasm": "application/wasm"
        case "txt": "text/plain; charset=utf-8"
        default: "application/octet-stream"
        }
    }
}
enum CoreError: Error, Equatable {
    /// The web view went away (memory pressure) while this call was out. Ask again.
    case restarted
    /// A search that was ended or replaced.
    case stale
    /// A timed search reached the engine's flag with nothing to play.
    case outOfTime
    case failed(String)
    /// The page took the call and gave no answer within the call's deadline. The web view was started again.
    case timedOut
    /// The page could not be started, even after starting it once more. The next call starts it again from scratch.
    case unavailable
}

/// The hidden web view that runs core/: the rules and the engines. Calls are async and carry the whole game,
/// so if iOS ends the web view's process the next call simply starts it again.
///
/// Every wait ends. The page has `Limits.ready` to say it is ready and each call has a deadline. Past either, the web
/// view is made again, once. If that fails too, every waiting call ends with `CoreError.unavailable` and the next
/// call starts afresh. Each continuation is resumed exactly once: whoever removes it from its table resumes it.
@MainActor
final class Core: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    static let shared = Core()

    /// How long the page may take, in seconds counted only while the app is not in the background. A search goes on
    /// while the app is away, so time away is not held against it. Each limit sits above what core/host.js allows an
    /// engine for the same step, so a deadline only ends a page that has stopped answering. It never ends a search
    /// that is still within its limits.
    struct Limits: Sendable {
        /// From loading the page to its first message. The page reads only files from the app.
        var ready = 10.0
        /// Rules, positions, settings, stop and modules: answered at once.
        var quick = 30.0
        /// warm and newGame. The host allows 30 s each for uci and isready while an engine starts (a large network
        /// is read then), and 30 s more for isready: 90 s.
        var engine = 120.0
        /// think without a clock. The host allows 60 s to start, 30 s for isready after the options and 60 s for the
        /// search: 150 s. With a clock it allows the engine its whole remaining time plus 1 s, which is added.
        var think = 180.0
        /// How often the deadlines are checked.
        var tick = 0.25
    }

    /// The page to load: core/index.html, or a test page.
    var page: URL
    var limits: Limits
    private let pages: [String: Data]

    init(page: URL = URL(string: "zchess://app/core/index.html")!, limits: Limits = Limits(), pages: [String: Data] = [:]) {
        self.page = page
        self.limits = limits
        self.pages = pages
        super.init()
    }

    private struct Call {
        let continuation: CheckedContinuation<Data, Error>
        /// The web view the call went to, by generation.
        let boot: Int
        let timer: Task<Void, Never>
    }

    private var web: WKWebView?
    private var ready = false
    private var waitingForReady: [Int: CheckedContinuation<Void, Error>] = [:]
    private var pending: [Int: Call] = [:]
    private var nextID = 1
    private var nextWaiter = 1
    private var readyTimer: Task<Void, Never>?
    /// Times the web view was made again since the page last answered a call. One is allowed.
    private var recoveries = 0
    /// How many times the web view has been made (more than one means it recovered at least once).
    private(set) var generation = 0
    /// Told when the web view had to be remade, so a game can ask for its move again.
    var onRestart: (() -> Void)?

    func boot() { if web == nil { make() } }

    private func make() {
        generation += 1
        let boot = generation
        let cfg = WKWebViewConfiguration()
        cfg.setURLSchemeHandler(SchemeHandler(pages: pages), forURLScheme: SchemeHandler.scheme)
        cfg.websiteDataStore = .nonPersistent()
        cfg.userContentController.add(WeakHandler(self), name: "zeist")
        cfg.suppressesIncrementalRendering = true
        let w = WKWebView(frame: CGRect(x: 0, y: 0, width: 2, height: 2), configuration: cfg)
        w.navigationDelegate = self
        w.isUserInteractionEnabled = false
        w.alpha = 0.01
        #if DEBUG
        if #available(iOS 16.4, *) { w.isInspectable = true }
        #endif
        web = w
        ready = false
        attach(w)
        // No network from the page: engines and rules only ever load from the app.
        WKContentRuleListStore.default().compileContentRuleList(forIdentifier: "zchess-offline", encodedContentRuleList: Self.offline) { list, _ in
            Task { @MainActor [weak self] in
                guard let self, self.web === w else { return }
                if let list { w.configuration.userContentController.add(list) }
                w.load(URLRequest(url: self.page))
            }
        }
        readyTimer?.cancel()
        readyTimer = Task { @MainActor [weak self] in
            guard let self, await self.wait(self.limits.ready) else { return }
            guard self.generation == boot, !self.ready, let w = self.web else { return }
            self.fail(w)
        }
    }

    /// Blocks every web address. WebKit's url-filter has no alternation ("a|b" fails to compile, and then nothing is
    /// blocked), so one rule each.
    static let offline = #"[{"trigger":{"url-filter":"^https?://"},"action":{"type":"block"}},{"trigger":{"url-filter":"^wss?://"},"action":{"type":"block"}}]"#

    /// The web view sits in the window, almost invisible, so iOS keeps its timers running. The app has one scene. If
    /// iPad multiple windows are ever turned on, this picks the first key window, and `wait` reads the app's state as a
    /// whole: the web view should then follow a scene that is in front.
    private func attach(_ w: WKWebView) {
        if let window = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first {
            window.insertSubview(w, at: 0)
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self, weak w] in
                guard let self, let w, w.superview == nil, self.web === w else { return }
                self.attach(w)
            }
        }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { fail(webView) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { fail(webView) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { fail(webView) }

    /// The web view died, failed to load or stopped answering. The first time since the page last answered a call it
    /// is made again and the calls that were out are asked again (`CoreError.restarted`). A second time, every waiting
    /// call ends with `CoreError.unavailable` and nothing is made: the next call starts afresh.
    private func fail(_ webView: WKWebView) {
        guard webView === web else { return }
        webView.navigationDelegate = nil
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "zeist")
        webView.stopLoading()
        webView.removeFromSuperview()
        web = nil
        ready = false
        readyTimer?.cancel()
        readyTimer = nil
        if recoveries < 1 {
            recoveries += 1
            endCalls(CoreError.restarted)
            make()
            onRestart?()
        } else {
            recoveries = 0
            endCalls(CoreError.unavailable)
            let waiters = waitingForReady
            waitingForReady = [:]
            for (_, c) in waiters { c.resume(throwing: CoreError.unavailable) }
        }
    }

    private func endCalls(_ error: CoreError) {
        let calls = pending
        pending = [:]
        for (_, call) in calls {
            call.timer.cancel()
            call.continuation.resume(throwing: error)
        }
    }

    /// A call's deadline passed with no answer.
    private func expire(_ id: Int) {
        guard let call = pending.removeValue(forKey: id) else { return }
        call.continuation.resume(throwing: CoreError.timedOut)
        if call.boot == generation, let w = web { fail(w) }
    }

    /// Waits `seconds`, counting only time the app is not in the background. A jump in time (the app was
    /// suspended) counts as at most two ticks. False when cancelled.
    private func wait(_ seconds: Double) async -> Bool {
        var spent = 0.0
        var last = ContinuousClock.now
        while spent < seconds {
            do { try await Task.sleep(for: .seconds(min(limits.tick, seconds - spent))) } catch { return false }
            let now = ContinuousClock.now
            let d = (now - last).components
            last = now
            let step = Double(d.seconds) + Double(d.attoseconds) / 1e18
            if UIApplication.shared.applicationState != .background { spent += min(step, limits.tick * 2) }
        }
        return true
    }

    /// The deadline for one call, in seconds: above what core/host.js allows the engine for the same call.
    func deadline(_ method: String, _ args: [String: Any]) -> Double {
        switch method {
        case "think":
            guard let clock = args["clock"] as? [String: Any] else { return limits.think }
            let ms = ["wtime", "btime"].compactMap { (clock[$0] as? NSNumber)?.doubleValue }.max() ?? 0
            return limits.think + max(0, ms) / 1000
        case "warm", "newGame":
            return limits.engine
        default:
            return limits.quick
        }
    }

    #if DEBUG
    /// For tests: behave as if iOS ended the web view's process.
    func simulateCrash() { if let w = web { fail(w) } }
    var isReady: Bool { ready }
    var webView: WKWebView? { web }
    /// Ends the web view and every waiting call (tests make their own Core).
    func close() {
        recoveries = 1
        if let w = web { fail(w) }
    }
    #endif

    func userContentController(_ ucc: WKUserContentController, didReceive message: WKScriptMessage) {
        receive(message.body, from: message.webView)
    }

    /// A message from the page. Only the current web view is heard: an older one may still post after it was replaced.
    func receive(_ body: Any, from webView: WKWebView?) {
        guard let webView, webView === web, let m = body as? [String: Any], let id = m["id"] as? Int else { return }
        if id == 0 {
            guard !ready else { return }
            ready = true
            recoveries = 0
            readyTimer?.cancel()
            readyTimer = nil
            let waiters = waitingForReady
            waitingForReady = [:]
            for (_, c) in waiters { c.resume() }
            return
        }
        guard let call = pending.removeValue(forKey: id) else { return }
        call.timer.cancel()
        recoveries = 0
        let c = call.continuation
        if m["ok"] as? Bool == true {
            let data = (try? JSONSerialization.data(withJSONObject: m["value"] ?? NSNull(), options: [.fragmentsAllowed])) ?? Data("null".utf8)
            c.resume(returning: data)
        }
        else if m["stale"] as? Bool == true { c.resume(throwing: CoreError.stale) }
        else if m["outOfTime"] as? Bool == true { c.resume(throwing: CoreError.outOfTime) }
        else { c.resume(throwing: CoreError.failed(m["error"] as? String ?? "unknown")) }
    }

    private func whenReady() async throws {
        if web == nil { make() }
        if ready { return }
        let token = nextWaiter
        nextWaiter += 1
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
                if Task.isCancelled { c.resume(throwing: CancellationError()) } else { waitingForReady[token] = c }
            }
        } onCancel: {
            Task { @MainActor [weak self] in self?.waitingForReady.removeValue(forKey: token)?.resume(throwing: CancellationError()) }
        }
    }

    /// Calls a method in core/bridge.js. Retries once if the web view restarts during the call.
    func call(_ method: String, _ args: [String: Any] = [:]) async throws -> Any {
        let data = try await raw(method, args)
        return try JSONSerialization.jsonObject(with: data, options: [.fragmentsAllowed])
    }

    func raw(_ method: String, _ args: [String: Any] = [:]) async throws -> Data {
        do { return try await once(method, args) } catch CoreError.restarted {
            return try await once(method, args)
        }
    }

    private func once(_ method: String, _ args: [String: Any]) async throws -> Data {
        // The web view may have been made again between its ready message and this task running: wait for that one.
        repeat { try await whenReady() } while !ready || web == nil
        guard let web else { throw CoreError.restarted }
        let id = nextID
        nextID += 1
        let boot = generation
        let limit = deadline(method, args)
        let json = String(data: try JSONSerialization.data(withJSONObject: args), encoding: .utf8)!
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Data, Error>) in
                if Task.isCancelled { c.resume(throwing: CancellationError()); return }
                let timer = Task { @MainActor [weak self] in
                    guard let self, await self.wait(limit) else { return }
                    self.expire(id)
                }
                pending[id] = Call(continuation: c, boot: boot, timer: timer)
                web.evaluateJavaScript("window.zeist.call(\(id), \(Self.quote(method)), \(json)); 0") { [weak self] _, error in
                    guard let error, let self, let call = self.pending.removeValue(forKey: id) else { return }
                    call.timer.cancel()
                    call.continuation.resume(throwing: CoreError.failed(error.localizedDescription))
                }
            }
        } onCancel: {
            Task { @MainActor [weak self] in
                guard let call = self?.pending.removeValue(forKey: id) else { return }
                call.timer.cancel()
                call.continuation.resume(throwing: CancellationError())
            }
        }
    }

    /// Calls a function exported by a module in core/ (path relative to core/, as "./learn/cards.js"), with one
    /// argument object, and returns its result as JSON. Lets shared logic beside the bridge, such as Learn as you
    /// play's cards, run exactly as the web runs it. Goes through bridge.js like any call, with the same deadline.
    func module(_ path: String, _ function: String, _ args: [String: Any]) async throws -> Data {
        guard let s = try await call("module", ["path": path, "fn": function, "args": args]) as? String else {
            throw CoreError.failed("no answer from \(path)")
        }
        return Data(s.utf8)
    }

    func decode<T: Decodable>(_ type: T.Type, _ method: String, _ args: [String: Any] = [:]) async throws -> T {
        try JSONDecoder().decode(T.self, from: try await raw(method, args))
    }

    private static func quote(_ s: String) -> String {
        String(data: try! JSONSerialization.data(withJSONObject: s, options: .fragmentsAllowed), encoding: .utf8)!
    }
}

/// Keeps the content controller from holding Core strongly.
@MainActor
private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: (any WKScriptMessageHandler)?
    init(_ t: any WKScriptMessageHandler) { target = t }
    func userContentController(_ ucc: WKUserContentController, didReceive message: WKScriptMessage) {
        target?.userContentController(ucc, didReceive: message)
    }
}

extension Engine {
    /// What core/bridge.js needs to run this engine.
    var coreArgs: [String: Any] {
        let data = (try? JSONEncoder().encode(manifest)) ?? Data()
        let m = (try? JSONSerialization.jsonObject(with: data)) ?? [:]
        return ["base": base, "manifest": m]
    }
}
