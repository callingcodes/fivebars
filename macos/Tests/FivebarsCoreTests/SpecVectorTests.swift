import Foundation
import Testing
@testable import FivebarsCore

@Suite struct SpecVectorTests {
    @Test func everySectionHasVectors() throws {
        let spec = try SpecVectors.load()
        let counts: [Int] = [
            spec.qualityScorer.evaluate.count, spec.qualityScorer.bars.count,
            spec.pingInterval.averagingWindow.count, spec.pingInterval.clamped.count,
            spec.pingInterval.parse.count, spec.pingInterval.watchdogConfig.count,
            spec.menuBarTitle.formatPing.count, spec.menuBarTitle.formatTitle.count,
            spec.menuBarTitle.displayedLoss.count, spec.menuBarTitle.widestCandidates.count,
            spec.menuBarTitle.showsLoss.count, spec.menuBarTitle.holdGate.count,
            spec.addressSelector.count, spec.pingLedger.count, spec.downReason.count, spec.watchdog.count,
        ]
        #expect(!counts.contains(0))
    }

    @Test(arguments: try SpecVectors.load().qualityScorer.evaluate)
    func qualityScorerEvaluate(vector: SpecVectors.EvaluateCase) {
        let config = ScoringConfig.original(
            slowPingThresholdMs: vector.slowPingThresholdMs,
            timeout: vector.timeoutSecs,
            pingInterval: vector.pingIntervalSecs
        )
        var pending = vector.pings.map { PendingPing(id: $0.id, sent: $0.sent, reply: $0.reply) }
        for expected in vector.evaluations {
            let result = QualityScorer.evaluate(&pending, now: expected.now, config: config)
            #expect(isClose(result.score, expected.score))
            #expect(isClose(result.lossPercent, expected.lossPercent))
            #expect(result.newlyLost.map(\.id) == expected.newlyLost)
            #expect(pending.map { .init(id: $0.id, lost: $0.lost) } == expected.pending)
        }
    }

    @Test(arguments: try SpecVectors.load().qualityScorer.bars)
    func qualityScorerBars(vector: SpecVectors.BarsCase) {
        #expect(QualityScorer.bars(for: vector.score) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().pingInterval.averagingWindow)
    func averagingWindow(vector: SpecVectors.WindowCase) {
        #expect(ScoringConfig.averagingWindow(pingInterval: vector.pingIntervalSecs) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().pingInterval.clamped)
    func pingIntervalClamped(vector: SpecVectors.ClampCase) {
        #expect(PingIntervalSetting.clamped(vector.input) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().pingInterval.parse)
    func pingIntervalParse(vector: SpecVectors.ParseCase) {
        #expect(PingIntervalSetting.parse(vector.input) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().pingInterval.watchdogConfig)
    func watchdogConfig(vector: SpecVectors.WatchdogConfigCase) {
        let config = ConnectionWatchdog.Config.original(
            timeout: vector.timeoutSecs, pingInterval: vector.pingIntervalSecs
        )
        #expect(config == vector.expected.config)
    }

    @Test(arguments: try SpecVectors.load().menuBarTitle.formatPing)
    func formatPing(vector: SpecVectors.FormatPingCase) {
        #expect(MenuBarTitle.ping(vector.pingMs) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().menuBarTitle.formatTitle)
    func formatTitle(vector: SpecVectors.FormatTitleCase) {
        #expect(MenuBarTitle.title(pingMs: vector.pingMs, lossPercent: vector.lossPercent) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().menuBarTitle.displayedLoss)
    func displayedLoss(vector: SpecVectors.DisplayedLossCase) {
        #expect(MenuBarTitle.displayedLoss(vector.lossPercent) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().menuBarTitle.widestCandidates)
    func widestCandidates(vector: SpecVectors.WidestCandidatesCase) {
        #expect(MenuBarTitle.widestCandidates(lossDigits: vector.lossDigits) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().menuBarTitle.showsLoss)
    func showsLoss(vector: SpecVectors.ShowsLossCase) throws {
        let mode = try #require(MenuBarTitle.LossMode(rawValue: vector.lossMode))
        #expect(MenuBarTitle.showsLoss(mode: mode, gateOpen: vector.gateOpen) == vector.expected)
    }

    @Test(arguments: try SpecVectors.load().menuBarTitle.holdGate)
    func holdGate(vector: SpecVectors.HoldGateCase) {
        var gate = switch vector.gate {
        case .lossSuffix: MenuBarTitle.HoldGate.lossSuffix()
        case .twoDigitLoss: MenuBarTitle.HoldGate.twoDigitLoss()
        }
        #expect(gate.holdSeconds == vector.holdSecs)
        for step in vector.steps {
            let open = gate.update(active: step.active, now: step.now)
            #expect(open == step.open, "at \(step.now)")
        }
    }

    @Test(arguments: try SpecVectors.load().addressSelector)
    func addressSelector(vector: SpecVectors.SelectorCase) {
        var selector = AddressSelector(count: vector.count, deadline: vector.deadlineSecs)
        for (position, step) in vector.steps.enumerated() {
            let switched = switch step.op {
            case .sent(let at): selector.sent(at: at)
            case .sendFailed: selector.sendFailed()
            case .replied(let from): selector.replied(from: from)
            }
            #expect(switched == step.switched, "step \(position)")
            #expect(selector.index == step.index, "step \(position)")
        }
    }

    @Test(arguments: try SpecVectors.load().pingLedger)
    func pingLedger(vector: SpecVectors.LedgerCase) {
        var ledger = PingLedger()
        for step in vector.steps {
            switch step {
            case .sent(let id, let counted): ledger.sent(id, counted: counted)
            case .replied(let id, let ms, let withinTimeout): ledger.replied(id, ms: ms, withinTimeout: withinTimeout)
            case .lost(let id): ledger.lost(id)
            case .retain(let ids): ledger.retain(ids)
            case .resetSession: ledger.resetSession()
            case .resetAllTime(let saved): ledger.resetSite(to: saved ?? StatCounter())
            }
        }
        expect(ledger.session, matches: vector.session)
        expect(ledger.site, matches: vector.allTime)
    }

    @Test(arguments: try SpecVectors.load().downReason)
    func downReason(vector: SpecVectors.DownReasonCase) {
        let error = vector.startError?.pingError
        let reason = DownReason(startError: error, pathSatisfied: vector.pathSatisfied)
        let (name, detail): (String, String?) = switch reason {
        case .hostNotFound: ("host_not_found", nil)
        case .noNetwork: ("no_network", nil)
        case .noReplies: ("no_replies", nil)
        case .socketError(let detail): ("socket_error", detail)
        }
        #expect(name == vector.reason)
        #expect(detail == vector.detail)
        #expect(error?.message == vector.lastError)
    }

    @Test(arguments: try SpecVectors.load().watchdog)
    func watchdog(vector: SpecVectors.WatchdogCase) {
        var player = WatchdogPlayer(vector)
        for (position, step) in vector.steps.enumerated() {
            switch step {
            case .event(let event):
                player.apply(event)
            case .reset(let restartAfter, let newHost):
                player.record(player.dog.reset(at: player.now, restartAfter: restartAfter, newHost: newHost))
            case .setAlerts(let enabled):
                player.dog.alertsEnabled = enabled
            case .run(let end, let rules):
                player.run(until: end, rules: rules)
            case .expect(let status, let isResolving, let events):
                #expect(player.dog.status == status.watchdogStatus, "step \(position)")
                #expect(player.dog.isResolving == isResolving, "step \(position)")
                #expect(player.drainLog() == events, "step \(position)")
            }
        }
        #expect(player.drainLog().isEmpty, "The scenario must end with an expect step")
    }

    private func expect(
        _ counter: StatCounter, matches expected: SpecVectors.Counter, sourceLocation: SourceLocation = #_sourceLocation
    ) {
        #expect(counter.sent == expected.sent, sourceLocation: sourceLocation)
        #expect(counter.replied == expected.replied, sourceLocation: sourceLocation)
        #expect(counter.lost == expected.lost, sourceLocation: sourceLocation)
        #expect(isClose(counter.lossPercent, expected.lossPercent), sourceLocation: sourceLocation)
        #expect(isClose(counter.averageMs, expected.averageMs), sourceLocation: sourceLocation)
        #expect(counter.fastestMs == expected.fastestMs, sourceLocation: sourceLocation)
        #expect(counter.slowestMs == expected.slowestMs, sourceLocation: sourceLocation)
    }

    private func isClose(_ actual: Double?, _ expected: Double?) -> Bool {
        guard let actual, let expected else { return actual == nil && expected == nil }
        return abs(actual - expected) <= 1e-9
    }
}

private struct WatchdogPlayer {
    var dog: ConnectionWatchdog
    var now = 0.0
    private var log: [SpecVectors.WatchdogLogEntry] = []

    init(_ vector: SpecVectors.WatchdogCase) {
        let config = ConnectionWatchdog.Config.original(
            timeout: vector.pingTimeoutSecs, pingInterval: vector.pingIntervalSecs
        )
        dog = ConnectionWatchdog(config: config, now: 0)
        dog.alertsEnabled = vector.alertsEnabled
    }

    mutating func record(_ actions: [ConnectionWatchdog.Action]) {
        log += actions.map { .init(at: now, action: .init($0)) }
    }

    mutating func drainLog() -> [SpecVectors.WatchdogLogEntry] {
        defer { log = [] }
        return log
    }

    mutating func apply(_ event: SpecVectors.WatchdogEvent) {
        switch event {
        case .started: dog.pingingStarted(at: now)
        case .startFailed: record(dog.startFailed(at: now))
        case .reply: record(dog.replyReceived(at: now))
        case .networkChanged: record(dog.networkChanged(at: now))
        }
    }

    mutating func run(until end: Double, rules: [SpecVectors.WatchdogRule]) {
        while now < end {
            now += 1
            for rule in rules {
                let applies = switch rule.when {
                case .always: true
                case .resolving: dog.isResolving
                case .multipleOf(let secs): now.truncatingRemainder(dividingBy: secs) == 0
                }
                if applies { apply(rule.event) }
            }
            record(dog.tick(at: now))
        }
    }
}

struct SpecVectors: Decodable {
    let qualityScorer: QualityScorerSection
    let pingInterval: PingIntervalSection
    let menuBarTitle: MenuBarTitleSection
    let addressSelector: [SelectorCase]
    let pingLedger: [LedgerCase]
    let downReason: [DownReasonCase]
    let watchdog: [WatchdogCase]

    static func load() throws -> SpecVectors {
        var folder = URL(filePath: #filePath).deletingLastPathComponent()
        while folder.path != "/" {
            let file = folder.appending(path: "spec/vectors.json")
            if FileManager.default.fileExists(atPath: file.path) {
                let decoder = JSONDecoder()
                decoder.keyDecodingStrategy = .convertFromSnakeCase
                return try decoder.decode(SpecVectors.self, from: Data(contentsOf: file))
            }
            folder.deleteLastPathComponent()
        }
        throw CocoaError(.fileNoSuchFile, userInfo: [NSFilePathErrorKey: "spec/vectors.json"])
    }

    struct QualityScorerSection: Decodable {
        let evaluate: [EvaluateCase]
        let bars: [BarsCase]
    }

    struct EvaluateCase: Decodable {
        struct Ping: Decodable {
            let id: UInt64
            let sent: Double
            let reply: Double?
        }

        struct Remaining: Decodable, Equatable {
            let id: UInt64
            let lost: Bool
        }

        struct Expected: Decodable {
            let now: Double
            let score: Double?
            let lossPercent: Double
            let newlyLost: [UInt64]
            let pending: [Remaining]
        }

        let name: String
        let slowPingThresholdMs: Double
        let timeoutSecs: Double
        let pingIntervalSecs: Double
        let pings: [Ping]
        let evaluations: [Expected]
    }

    struct BarsCase: Decodable {
        let score: Double
        let expected: Int
    }

    struct PingIntervalSection: Decodable {
        let averagingWindow: [WindowCase]
        let clamped: [ClampCase]
        let parse: [ParseCase]
        let watchdogConfig: [WatchdogConfigCase]
    }

    struct WindowCase: Decodable {
        let pingIntervalSecs: Double
        let expected: Double
    }

    struct ClampCase: Decodable {
        let input: Double
        let expected: Int
    }

    struct ParseCase: Decodable {
        let input: String
        let expected: Int?
    }

    struct WatchdogConfigCase: Decodable {
        struct Expected: Decodable {
            let replyTimeout: Double
            let maxSilence: Double
            let grace: Double
            let retryDelay: Double
            let minRestartInterval: Double
            let maxRestartInterval: Double
            let resolutionTimeout: Double

            var config: ConnectionWatchdog.Config {
                .init(
                    replyTimeout: replyTimeout,
                    maxSilence: maxSilence,
                    grace: grace,
                    retryDelay: retryDelay,
                    minRestartInterval: minRestartInterval,
                    maxRestartInterval: maxRestartInterval,
                    resolutionTimeout: resolutionTimeout
                )
            }
        }

        let timeoutSecs: Double
        let pingIntervalSecs: Double
        let expected: Expected
    }

    struct MenuBarTitleSection: Decodable {
        let formatPing: [FormatPingCase]
        let formatTitle: [FormatTitleCase]
        let displayedLoss: [DisplayedLossCase]
        let widestCandidates: [WidestCandidatesCase]
        let showsLoss: [ShowsLossCase]
        let holdGate: [HoldGateCase]
    }

    struct FormatPingCase: Decodable {
        let pingMs: Double
        let expected: String
    }

    struct FormatTitleCase: Decodable {
        let pingMs: Double
        let lossPercent: Double?
        let expected: String
    }

    struct DisplayedLossCase: Decodable {
        let lossPercent: Double
        let expected: Int
    }

    struct WidestCandidatesCase: Decodable {
        let lossDigits: Int?
        let expected: [String]
    }

    struct ShowsLossCase: Decodable {
        let lossMode: String
        let gateOpen: Bool
        let expected: Bool
    }

    struct HoldGateCase: Decodable {
        enum Gate: String, Decodable {
            case lossSuffix = "loss_suffix"
            case twoDigitLoss = "two_digit_loss"
        }

        struct Step: Decodable {
            let now: Double
            let active: Bool
            let open: Bool
        }

        let name: String
        let gate: Gate
        let holdSecs: Double
        let steps: [Step]
    }

    struct SelectorCase: Decodable {
        enum Op {
            case sent(at: Double)
            case sendFailed
            case replied(from: Int)
        }

        struct Step: Decodable {
            let op: Op
            let switched: Bool
            let index: Int

            private enum Kind: String, Decodable {
                case sent
                case sendFailed = "send_failed"
                case replied
            }

            private enum Key: CodingKey {
                case op, at, from, switched, index
            }

            init(from decoder: any Decoder) throws {
                let values = try decoder.container(keyedBy: Key.self)
                op = switch try values.decode(Kind.self, forKey: .op) {
                case .sent: .sent(at: try values.decode(Double.self, forKey: .at))
                case .sendFailed: .sendFailed
                case .replied: .replied(from: try values.decode(Int.self, forKey: .from))
                }
                switched = try values.decode(Bool.self, forKey: .switched)
                index = try values.decode(Int.self, forKey: .index)
            }
        }

        let name: String
        let count: Int
        let deadlineSecs: Double
        let steps: [Step]
    }

    struct Counter: Decodable {
        let sent: Int
        let replied: Int
        let lost: Int
        let lossPercent: Double
        let averageMs: Double
        let fastestMs: Double
        let slowestMs: Double
    }

    struct LedgerCase: Decodable {
        enum Step: Decodable {
            case sent(id: UInt64, counted: Bool)
            case replied(id: UInt64, ms: Double, withinTimeout: Bool)
            case lost(id: UInt64)
            case retain(ids: Set<UInt64>)
            case resetSession
            case resetAllTime(to: StatCounter?)

            private enum Kind: String, Decodable {
                case sent, replied, lost, retain
                case resetSession = "reset_session"
                case resetAllTime = "reset_all_time"
            }

            private enum Key: CodingKey {
                case op, id, ids, counted, ms, withinTimeout, to
            }

            init(from decoder: any Decoder) throws {
                let values = try decoder.container(keyedBy: Key.self)
                func id() throws -> UInt64 { try values.decode(UInt64.self, forKey: .id) }
                self = switch try values.decode(Kind.self, forKey: .op) {
                case .sent: .sent(id: try id(), counted: try values.decode(Bool.self, forKey: .counted))
                case .replied: .replied(
                    id: try id(),
                    ms: try values.decode(Double.self, forKey: .ms),
                    withinTimeout: try values.decode(Bool.self, forKey: .withinTimeout)
                )
                case .lost: .lost(id: try id())
                case .retain: .retain(ids: try values.decode(Set<UInt64>.self, forKey: .ids))
                case .resetSession: .resetSession
                case .resetAllTime: .resetAllTime(to: try values.decode(StatCounter?.self, forKey: .to))
                }
            }
        }

        let name: String
        let steps: [Step]
        let session: Counter
        let allTime: Counter
    }

    struct DownReasonCase: Decodable {
        struct StartError: Decodable {
            enum Kind: String, Decodable {
                case resolution, socket
            }

            let kind: Kind
            let detail: String

            var pingError: PingError {
                switch kind {
                case .resolution: .resolution(detail)
                case .socket: .socket(detail)
                }
            }
        }

        let pathSatisfied: Bool
        let startError: StartError?
        let reason: String
        let detail: String?
        let lastError: String?
    }

    enum WatchdogEvent: String, Decodable {
        case started, reply
        case startFailed = "start_failed"
        case networkChanged = "network_changed"
    }

    struct WatchdogRule: Decodable {
        enum When {
            case always
            case resolving
            case multipleOf(secs: Double)
        }

        let when: When
        let event: WatchdogEvent

        private enum Kind: String, Decodable {
            case always, resolving
            case multipleOf = "multiple_of"
        }

        private enum Key: String, CodingKey {
            case when, secs
            case event = "do"
        }

        init(from decoder: any Decoder) throws {
            let values = try decoder.container(keyedBy: Key.self)
            when = switch try values.decode(Kind.self, forKey: .when) {
            case .always: .always
            case .resolving: .resolving
            case .multipleOf: .multipleOf(secs: try values.decode(Double.self, forKey: .secs))
            }
            event = try values.decode(WatchdogEvent.self, forKey: .event)
        }
    }

    struct WatchdogLogEntry: Decodable, Equatable {
        enum Action: String, Decodable {
            case restartPinger = "restart_pinger"
            case startTimedOut = "start_timed_out"
            case announceDown = "announce_down"
            case announceUp = "announce_up"

            init(_ action: ConnectionWatchdog.Action) {
                self = switch action {
                case .restartPinger: .restartPinger
                case .startTimedOut: .startTimedOut
                case .announceDown: .announceDown
                case .announceUp: .announceUp
                }
            }
        }

        let at: Double
        let action: Action
    }

    struct WatchdogCase: Decodable {
        enum Status: String, Decodable {
            case starting, up, down

            var watchdogStatus: ConnectionWatchdog.Status {
                switch self {
                case .starting: .starting
                case .up: .up
                case .down: .down
                }
            }
        }

        enum Step: Decodable {
            case event(WatchdogEvent)
            case reset(restartAfter: Double, newHost: Bool)
            case setAlerts(Bool)
            case run(until: Double, each: [WatchdogRule])
            case expect(status: Status, isResolving: Bool, events: [WatchdogLogEntry])

            private enum Kind: String, Decodable {
                case reset, run, expect
                case setAlerts = "set_alerts"
            }

            private enum Key: CodingKey {
                case op, restartAfter, newHost, enabled, until, each, status, isResolving, events
            }

            init(from decoder: any Decoder) throws {
                let values = try decoder.container(keyedBy: Key.self)
                if let event = WatchdogEvent(rawValue: try values.decode(String.self, forKey: .op)) {
                    self = .event(event)
                    return
                }
                self = switch try values.decode(Kind.self, forKey: .op) {
                case .reset: .reset(
                    restartAfter: try values.decode(Double.self, forKey: .restartAfter),
                    newHost: try values.decode(Bool.self, forKey: .newHost)
                )
                case .setAlerts: .setAlerts(try values.decode(Bool.self, forKey: .enabled))
                case .run: .run(
                    until: try values.decode(Double.self, forKey: .until),
                    each: try values.decode([WatchdogRule].self, forKey: .each)
                )
                case .expect: .expect(
                    status: try values.decode(Status.self, forKey: .status),
                    isResolving: try values.decode(Bool.self, forKey: .isResolving),
                    events: try values.decode([WatchdogLogEntry].self, forKey: .events)
                )
                }
            }
        }

        let name: String
        let pingTimeoutSecs: Double
        let pingIntervalSecs: Double
        let alertsEnabled: Bool
        let steps: [Step]
    }
}
