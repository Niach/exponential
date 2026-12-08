import Foundation
import XCTest
@testable import ExpCore

// EXP-484: the agent auth-status / usage presentation rules, locked against
// the SAME fixture the web, Android and desktop mirrors use (same test names).
// Everything here is pure: parsing the device-reported jsonb, grouping the
// reported windows into cards (EXP-688), the severity thresholds, the
// freshness gate, and the countdown/caption strings — all four clients must
// print them byte-for-byte.
final class AgentUsagePresentationTests: XCTestCase {
    private let now = WireTimestamps.parse("2026-08-28T10:00:00Z")!

    private let usageJson = """
        {"fetchedAt":"2026-08-28T09:58:00Z","stale":false,"windows":[
        {"key":"session","label":"5h","percent":42,"resetsAt":"2026-08-28T12:10:30Z"},
        {"key":"weekly","label":"Week","percent":78,"resetsAt":"2026-09-01T00:00:00Z"},
        {"key":"model:fable","label":"Fable","percent":96,"resetsAt":null}]}
        """

    private let accountsJson = """
        {"claude":{"signedIn":true,"email":"danny@yourev.at","plan":"max",
        "checkedAt":"2026-08-28T09:58:00Z"},
        "codex":{"signedIn":false,"checkedAt":"2026-08-28T09:58:00Z"},
        "zed":{"signedIn":true,"plan":"anthropic (oauth)",
        "checkedAt":"2026-08-28T09:58:00Z"}}
        """

    // A device that over-reports must not paint outside the bar; a negative
    // percentage floors at zero rather than inverting it.
    func testParseClampsPercent() throws {
        let usage = try XCTUnwrap(AgentUsagePresentation.parse("""
            {"fetchedAt":"2026-08-28T09:58:00Z","windows":[
            {"key":"session","label":"5h","percent":150},
            {"key":"weekly","label":"Week","percent":-20},
            {"key":"credits","label":"Credits","percent":null}]}
            """))
        let windows = try XCTUnwrap(usage.windows)
        XCTAssertEqual(windows[0].percent, 100)
        XCTAssertEqual(windows[1].percent, 0)
        XCTAssertNil(windows[2].percent)
        XCTAssertEqual(windows[0].id, "session")
    }

    // Absent or undecodable JSON yields NO usage — never a half-read report.
    // An object with no windows is legal (the device reported nothing yet).
    func testParseRejectsMalformed() {
        XCTAssertNil(AgentUsagePresentation.parse(nil))
        XCTAssertNil(AgentUsagePresentation.parse(""))
        XCTAssertNil(AgentUsagePresentation.parse("not json"))
        XCTAssertNil(AgentUsagePresentation.parse("[1,2]"))
        // A window missing its identity is not a window — it drops, and the
        // rest of the report survives (matching the web/Android parsers: one
        // bad entry must never blank a machine's whole usage).
        let mixed = AgentUsagePresentation.parse(
            #"{"windows":[{"label":"5h"},{"key":"weekly","label":"Week","percent":78}]}"#
        )
        XCTAssertEqual(mixed?.windows?.map(\.key), ["weekly"])
        // A window with no label still selects and remembers — only `key` is
        // load-bearing.
        XCTAssertEqual(
            AgentUsagePresentation.parse(#"{"windows":[{"key":"weekly"}]}"#)?.windows?.first?.label,
            ""
        )
        XCTAssertNotNil(AgentUsagePresentation.parse("{}"))
        XCTAssertNil(AgentUsagePresentation.parseMap("not json"))
        XCTAssertNil(AgentUsagePresentation.parseAccounts("not json"))
        XCTAssertNil(AgentUsagePresentation.parseMap(nil))
        XCTAssertNil(AgentUsagePresentation.parseAccounts(nil))
    }

    // EXP-688: every reported window is drawn, grouped Current session /
    // (untitled weekly) / Other. There is no pinned window any more — the
    // cards and their titles are the whole contract, locked ×4. EXP-694
    // emptied the weekly group's title: its card titles already say "All
    // models" / "<Label> only", so every renderer skips the header.
    func testUsageGroupsSplitCurrentWeeklyAndOther() throws {
        let usage = try XCTUnwrap(AgentUsagePresentation.parse("""
            {"fetchedAt":"2026-08-28T09:58:00Z","stale":false,"windows":[
            {"key":"session","label":"5h","percent":42,"resetsAt":"2026-08-28T12:10:30Z"},
            {"key":"weekly","label":"Week","percent":78,"resetsAt":"2026-09-01T00:00:00Z"},
            {"key":"model:fable","label":"Fable","percent":96,"resetsAt":null},
            {"key":"credits","label":"Credits","percent":16,"resetsAt":null}]}
            """))
        let groups = AgentUsagePresentation.usageGroups(usage, now: now)
        XCTAssertEqual(groups.map(\.key), ["session", "weekly", "other"])
        XCTAssertEqual(groups.map(\.title), ["Current session", "", "Other"])
        XCTAssertEqual(groups[0].cards.map(\.title), ["Current session"])
        // The all-models window leads its group; the per-model ones follow in
        // report order.
        XCTAssertEqual(groups[1].cards.map(\.title), ["All models", "Fable only"])
        XCTAssertEqual(groups[2].cards.map(\.title), ["Credits"])
        XCTAssertEqual(groups[0].cards[0].percent, 42)
        XCTAssertEqual(groups[0].cards[0].caption, "resets in 2h 10m")
        XCTAssertEqual(groups[1].cards[0].severity, .warning)
        XCTAssertEqual(groups[1].cards[1].severity, .danger)
        // A window that never resets has nothing to say under its bar.
        XCTAssertEqual(groups[1].cards[1].caption, "")
        XCTAssertEqual(groups[2].cards[0].key, "credits")

        // An idle session window reads as not-started rather than "0%" alone,
        // and an empty group is dropped entirely.
        let idle = try XCTUnwrap(AgentUsagePresentation.parse("""
            {"fetchedAt":"2026-08-28T09:58:00Z","windows":[
            {"key":"session","label":"5h","percent":0,"resetsAt":null}]}
            """))
        let idleGroups = AgentUsagePresentation.usageGroups(idle, now: now)
        XCTAssertEqual(idleGroups.map(\.key), ["session"])
        XCTAssertEqual(idleGroups[0].cards[0].caption, "Starts when a message is sent")
        XCTAssertEqual(idleGroups[0].cards[0].severity, .normal)
        XCTAssertTrue(AgentUsagePresentation.usageGroups(AgentUsage(windows: []), now: now).isEmpty)
    }

    // EXP-909: the COMPACT line takes at most three windows, in a FIXED
    // order — the session window, the weekly one, then the first per-model
    // one — and wears their WIRE labels, which is what lets three of them sit
    // on one row. Locked ×4 against this same fixture.
    func testMiniWindowsPickSessionWeeklyThenTheFirstModelWindow() throws {
        let usage = try XCTUnwrap(AgentUsagePresentation.parse("""
            {"fetchedAt":"2026-08-28T09:58:00Z","stale":false,"windows":[
            {"key":"credits","label":"Credits","percent":10},
            {"key":"model:fable","label":"Fable","percent":96},
            {"key":"model:opus","label":"Opus","percent":12},
            {"key":"weekly","label":"Week","percent":78},
            {"key":"session","label":"5h","percent":42}]}
            """))
        let mini = AgentUsagePresentation.miniWindows(usage)
        XCTAssertEqual(mini.map(\.label), ["5h", "Week", "Fable"])
        XCTAssertEqual(mini.map(\.key), ["session", "weekly", "model:fable"])
        XCTAssertEqual(mini.map(\.percent), [42, 78, 96])
        XCTAssertTrue(AgentUsagePresentation.miniWindows(nil).isEmpty)
        XCTAssertTrue(AgentUsagePresentation.miniWindows(AgentUsage(windows: [])).isEmpty)
    }

    // A report naming none of the three (codex credits, a machine's "Other"
    // windows) still draws a line: its first three windows, in REPORT order.
    func testMiniWindowsFallBackToReportOrder() throws {
        let usage = try XCTUnwrap(AgentUsagePresentation.parse("""
            {"fetchedAt":"2026-08-28T09:58:00Z","windows":[
            {"key":"credits","label":"Credits","percent":10},
            {"key":"43200","label":"Month","percent":20},
            {"key":"other","label":"Other","percent":30},
            {"key":"spare","label":"Spare","percent":40}]}
            """))
        XCTAssertEqual(
            AgentUsagePresentation.miniWindows(usage).map(\.label),
            ["Credits", "Month", "Other"]
        )
    }

    // EXP-909: numbers are never hidden for being old — they are dated. The
    // caption appears past the freshness window OR when the machine flagged
    // its own report stale, and never while the numbers are current.
    func testUsageAgeSaysAsOfWhenNotFreshOrStale() throws {
        let fresh = try XCTUnwrap(AgentUsagePresentation.parse(usageJson))
        XCTAssertNil(AgentUsagePresentation.usageAge(fresh, now: now))
        let old = AgentUsage(fetchedAt: "2026-08-28T09:00:00Z", stale: false, windows: [])
        XCTAssertEqual(
            AgentUsagePresentation.usageAge(old, now: now)?.hasPrefix("as of "),
            true
        )
        // Stale beats fresh: a report the machine could not refresh says so
        // even when the stamp is minutes old.
        let stale = AgentUsage(fetchedAt: "2026-08-28T09:58:00Z", stale: true, windows: [])
        XCTAssertEqual(
            AgentUsagePresentation.usageAge(stale, now: now)?.hasPrefix("as of "),
            true
        )
        // Nothing to date: no report, and an unreadable stamp.
        XCTAssertNil(AgentUsagePresentation.usageAge(nil, now: now))
        XCTAssertNil(
            AgentUsagePresentation.usageAge(AgentUsage(fetchedAt: "nonsense"), now: now)
        )
    }

    func testSeverityThresholds() {
        XCTAssertEqual(AgentUsagePresentation.severity(nil), .normal)
        XCTAssertEqual(AgentUsagePresentation.severity(0), .normal)
        XCTAssertEqual(AgentUsagePresentation.severity(42), .normal)
        XCTAssertEqual(AgentUsagePresentation.severity(74.9), .normal)
        XCTAssertEqual(AgentUsagePresentation.severity(75), .warning)
        XCTAssertEqual(AgentUsagePresentation.severity(94.9), .warning)
        XCTAssertEqual(AgentUsagePresentation.severity(95), .danger)
        XCTAssertEqual(AgentUsagePresentation.severity(100), .danger)
        XCTAssertEqual(AgentUsagePresentation.severity(150), .danger)
    }

    // Fail-closed: only numbers fetched inside the window may be drawn, and an
    // unreadable stamp is as good as none. A future stamp is clock skew.
    func testFreshnessWindow() {
        XCTAssertEqual(AgentUsagePresentation.freshWindow, 15 * 60)
        XCTAssertTrue(
            AgentUsagePresentation.isFresh(fetchedAt: "2026-08-28T09:58:00Z", now: now)
        )
        XCTAssertTrue(
            AgentUsagePresentation.isFresh(fetchedAt: "2026-08-28T09:45:01Z", now: now)
        )
        XCTAssertFalse(
            AgentUsagePresentation.isFresh(fetchedAt: "2026-08-28T09:45:00Z", now: now)
        )
        XCTAssertTrue(
            AgentUsagePresentation.isFresh(fetchedAt: "2026-08-28T10:05:00Z", now: now)
        )
        XCTAssertFalse(AgentUsagePresentation.isFresh(fetchedAt: nil, now: now))
        XCTAssertFalse(AgentUsagePresentation.isFresh(fetchedAt: "whenever", now: now))
    }

    // The four countdown strings are locked ×4 — no localization, no plurals,
    // and a zero smaller unit is dropped rather than printed.
    func testResetCountdownStrings() {
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-08-28T12:10:30Z", now: now),
            "resets in 2h 10m"
        )
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-09-01T00:00:00Z", now: now),
            "resets in 3d 14h"
        )
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-08-28T10:45:00Z", now: now),
            "resets in 45m"
        )
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-08-28T10:00:30Z", now: now),
            "resets soon"
        )
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-08-28T09:00:00Z", now: now),
            "resets soon"
        )
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-08-28T12:00:00Z", now: now),
            "resets in 2h"
        )
        XCTAssertEqual(
            AgentUsagePresentation.resetCountdown(resetsAt: "2026-08-31T10:00:00Z", now: now),
            "resets in 3d"
        )
        XCTAssertNil(AgentUsagePresentation.resetCountdown(resetsAt: nil, now: now))
        XCTAssertNil(AgentUsagePresentation.resetCountdown(resetsAt: "whenever", now: now))
    }

    // EXP-944: under a mini bar, only the two WINDOWS carry a reset — the
    // per-model bar ("Fable") rides the weekly window's, so repeating it would
    // say the same time twice, and a window with no stamp captions nothing.
    func testOnlyTheTwoWindowsCaptionTheirReset() {
        func window(_ key: String, resetsAt: String?) -> UsageMiniWindow {
            UsageMiniWindow(key: key, label: key, percent: 40, resetsAt: resetsAt)
        }
        XCTAssertEqual(
            AgentUsagePresentation.miniWindowReset(
                window("session", resetsAt: "2026-08-28T12:00:00Z"), now: now
            ),
            "resets in 2h"
        )
        XCTAssertEqual(
            AgentUsagePresentation.miniWindowReset(
                window("weekly", resetsAt: "2026-08-31T10:00:00Z"), now: now
            ),
            "resets in 3d"
        )
        XCTAssertNil(
            AgentUsagePresentation.miniWindowReset(
                window("model:fable", resetsAt: "2026-08-31T10:00:00Z"), now: now
            )
        )
        XCTAssertNil(
            AgentUsagePresentation.miniWindowReset(window("session", resetsAt: nil), now: now)
        )
    }

    // claude reports email + plan, codex may be signed out, an external
    // agent may report a provider and never an email. A machine that never probed is `unknown` —
    // which is NOT "signed out". EXP-694: an email wins outright — no "signed
    // in as" prefix and no " · <plan>" suffix.
    func testAccountCaptions() throws {
        let accounts = try XCTUnwrap(AgentUsagePresentation.parseAccounts(accountsJson))
        XCTAssertEqual(
            AgentUsagePresentation.accountRow(agent: "claude", account: accounts["claude"]),
            "claude · danny@yourev.at"
        )
        XCTAssertEqual(
            AgentUsagePresentation.accountRow(agent: "codex", account: accounts["codex"]),
            "codex · signed out"
        )
        XCTAssertEqual(
            AgentUsagePresentation.accountRow(agent: "zed", account: accounts["zed"]),
            "zed · anthropic (oauth)"
        )
        XCTAssertEqual(
            AgentUsagePresentation.accountRow(agent: "codex", account: nil),
            "codex · unknown"
        )
        XCTAssertEqual(
            AgentUsagePresentation.accountCaption(
                AgentAccount(signedIn: true, email: "danny@yourev.at")
            ),
            "danny@yourev.at"
        )
        XCTAssertEqual(
            AgentUsagePresentation.accountCaption(AgentAccount(signedIn: true)),
            "signed in"
        )
    }

    // The session bar renders only for a live run whose own machine reported
    // FRESH, non-empty numbers for the agent the run uses.
    func testSessionUsageHiddenCases() {
        let row = device(agentUsage: #"{"claude":\#(usageJson)}"#)
        XCTAssertEqual(usage(row, now: now)?.agent, "claude")
        XCTAssertEqual(usage(row, now: now)?.usage.windows?.count, 3)
        // Ended run: the host's limits stopped being the viewer's business.
        XCTAssertNil(usage(row, status: "ended", now: now))
        // #EXP-1791: no agent recorded on the run (every chat root) = claude.
        XCTAssertEqual(usage(row, agent: nil, now: now)?.agent, "claude")
        // The run's agent is not the one the machine reported for.
        XCTAssertNil(usage(row, agent: "codex", now: now))
        // No devices row for the stamped id, and no stamped id at all.
        XCTAssertNil(usage(nil, now: now))
        XCTAssertNil(usage(row, deviceId: nil, now: now))
        // Stale numbers must not read as current ones.
        XCTAssertNil(usage(row, now: WireTimestamps.parse("2026-08-28T10:20:00Z")!))
        // Reported, but with nothing to draw.
        XCTAssertNil(usage(
            device(agentUsage: #"{"claude":{"fetchedAt":"2026-08-28T09:58:00Z","windows":[]}}"#),
            now: now
        ))
        XCTAssertNil(usage(device(agentUsage: nil), now: now))
    }

    func testParsesAgentLoginResult() {
        // Codex publishes a device code beside the URL.
        let withCode = AgentUsagePresentation.parseAgentLoginResult(
            #"{"agent":"codex","phase":"url","url":"https://auth.openai.com/device","code":"ABCD-EFGHI"}"#
        )
        XCTAssertEqual(withCode?.url, "https://auth.openai.com/device")
        XCTAssertEqual(withCode?.code, "ABCD-EFGHI")
        // Claude's flow has none — the link alone is the whole answer.
        let urlOnly = AgentUsagePresentation.parseAgentLoginResult(
            #"{"agent":"claude","phase":"url","url":"https://claude.ai/oauth/authorize?x=1"}"#
        )
        XCTAssertEqual(urlOnly?.url, "https://claude.ai/oauth/authorize?x=1")
        XCTAssertNil(urlOnly?.code)
        // Anything that is not a link payload — a failure sentence, an older
        // build's plain text, nothing at all — is shown verbatim instead.
        XCTAssertNil(AgentUsagePresentation.parseAgentLoginResult("The machine refused the command."))
        XCTAssertNil(AgentUsagePresentation.parseAgentLoginResult(
            #"{"agent":"claude","phase":"failed","message":"timed out"}"#
        ))
        XCTAssertNil(AgentUsagePresentation.parseAgentLoginResult(nil))
    }

    // MARK: - Session context + spend (EXP-746)

    func testContextUsageReadsUsedOverSizeWithAPercent() {
        XCTAssertEqual(
            AgentUsagePresentation.formatContextUsage(used: 124_000, size: 200_000),
            "124k / 200k (62%)"
        )
        // Counts below a thousand print raw; the percent FLOORS.
        XCTAssertEqual(AgentUsagePresentation.formatContextUsage(used: 999, size: 1000), "999 / 1k (99%)")
        XCTAssertEqual(
            AgentUsagePresentation.formatContextUsage(used: 129_999, size: 200_000),
            "130k / 200k (64%)"
        )
        // The fixtures that catch ×4 arithmetic drift, one per trap:
        // an exact fraction (the percent must be `used * 100 / size`)...
        XCTAssertEqual(
            AgentUsagePresentation.formatContextUsage(used: 116_000, size: 200_000),
            "116k / 200k (58%)"
        )
        // ...a count that is not a round thousand (k ROUNDS, never truncates,
        // so this is 125k and not 124k)...
        XCTAssertEqual(
            AgentUsagePresentation.formatContextUsage(used: 124_600, size: 200_000),
            "125k / 200k (62%)"
        )
        XCTAssertEqual(
            AgentUsagePresentation.formatContextUsage(used: 1_500, size: 200_000),
            "2k / 200k (0%)"
        )
        // ...and a run past its own window, which reads full rather than 150%.
        XCTAssertEqual(
            AgentUsagePresentation.formatContextUsage(used: 300, size: 200),
            "300 / 200 (100%)"
        )
        // An unknown size has nothing honest to print.
        XCTAssertNil(AgentUsagePresentation.formatContextUsage(used: 10, size: 0))
        XCTAssertEqual(AgentUsagePresentation.contextSectionTitle, "Context")
    }

    func testACostUnderHalfACentRendersNothing() {
        XCTAssertEqual(AgentUsagePresentation.formatUsageCost(1.24), "$1.24")
        XCTAssertEqual(AgentUsagePresentation.formatUsageCost(1.239), "$1.24")
        XCTAssertEqual(AgentUsagePresentation.formatUsageCost(0.005), "$0.01")
        XCTAssertNil(AgentUsagePresentation.formatUsageCost(0.004))
        XCTAssertNil(AgentUsagePresentation.formatUsageCost(0))
        XCTAssertNil(AgentUsagePresentation.formatUsageCost(nil))
    }

    // EXP-804: the usage wall's badge. Strings are locked ×4 (web
    // `blockedBadgeLabel`, desktop `blocked_badge_label`, Android's twin) and
    // this fixture is theirs: NOW = 2026-08-28T10:00Z, reset two hours out.
    func testBlockedBadgeNamesTheWallAndCountsDown() {
        func blocked(_ kind: String, _ resetsAt: String?) -> SessionBlocked {
            SessionBlocked(kind: kind, agent: "claude", window: "session", resetsAt: resetsAt)
        }
        XCTAssertEqual(
            AgentUsagePresentation.blockedBadgeLabel(
                blocked("rate_limit", "2026-08-28T12:00:00.000Z"), now: now
            ),
            "Rate limited · resets in 2h"
        )
        // No reset time, or one this build cannot read, still gets a badge —
        // silence is the failure the badge exists to prevent.
        XCTAssertEqual(
            AgentUsagePresentation.blockedBadgeLabel(blocked("rate_limit", nil), now: now),
            "Rate limited"
        )
        XCTAssertEqual(
            AgentUsagePresentation.blockedBadgeLabel(blocked("rate_limit", "later"), now: now),
            "Rate limited"
        )
        // An unrecognised kind from a newer device degrades to `Blocked`,
        // never to nothing.
        XCTAssertEqual(
            AgentUsagePresentation.blockedBadgeLabel(
                blocked("quota", "2026-08-28T12:00:00.000Z"), now: now
            ),
            "Blocked · resets in 2h"
        )
        XCTAssertNil(AgentUsagePresentation.blockedBadgeLabel(nil, now: now))
    }

    // NEW-1: a watchdog flag names itself with the session card's word and
    // never counts down (web `blockedBadgeLabel`); Switch account is for a
    // usage wall alone.
    func testAWatchdogFlagReadsItsWordWithNoCountdown() {
        func blocked(_ kind: String?) -> SessionBlocked {
            SessionBlocked(kind: kind, agent: "claude", window: nil, resetsAt: "2026-08-28T12:00:00.000Z")
        }
        // S-3: an interruption is invisible.
        XCTAssertNil(AgentUsagePresentation.blockedBadgeLabel(blocked("device_offline"), now: now))
        XCTAssertNil(AgentUsagePresentation.blockedBadgeLabel(blocked("restarted"), now: now))
        XCTAssertEqual(AgentUsagePresentation.blockedBadgeLabel(blocked("unclaimed"), now: now), "Not picked up")
        XCTAssertEqual(AgentUsagePresentation.blockedBadgeLabel(blocked("stuck"), now: now), "Stuck")
        // EXP-1536: a failed start reads as failed, no countdown.
        XCTAssertEqual(AgentUsagePresentation.blockedBadgeLabel(blocked("start_failed"), now: now), "Couldn't start")
        XCTAssertTrue(AgentUsagePresentation.isUsageWall(blocked("rate_limit")))
        XCTAssertTrue(AgentUsagePresentation.isUsageWall(blocked(nil)))
        XCTAssertTrue(AgentUsagePresentation.isUsageWall(nil))
        for kind in ["device_offline", "unclaimed", "stuck", "start_failed"] {
            XCTAssertFalse(AgentUsagePresentation.isUsageWall(blocked(kind)), kind)
        }
    }

    // #FEED-350: the Dock banner over a watchdog flag never reads Usage limit.
    func testTheBannerOverAWatchdogFlagIsNoUsageLimit() {
        func head(_ kind: String?) -> String {
            let head = AgentUsagePresentation.blockedBannerHead(
                SessionBlocked(kind: kind, agent: nil, window: nil, resetsAt: nil)
            )
            return "\(head.label)|\(head.icon)"
        }
        for kind in ["unclaimed", "stuck", "start_failed"] {
            XCTAssertEqual(head(kind), "Needs you|ui-warning", kind)
        }
        XCTAssertEqual(head("rate_limit"), "Usage limit|ui-usage")
        XCTAssertEqual(head(nil), "Usage limit|ui-usage")
        XCTAssertEqual(head("quota"), "Usage limit|ui-usage")
    }

    // The column is a TOLERANT decode for the same reason the server's zod
    // mirror is `.nullish()` throughout: an unreadable field must degrade,
    // never blank the wall and render a walled run healthy.
    func testParseBlockedToleratesGarbage() {
        XCTAssertNil(AgentUsagePresentation.parseBlocked(nil))
        XCTAssertNil(AgentUsagePresentation.parseBlocked(""))
        XCTAssertNil(AgentUsagePresentation.parseBlocked("nope"))
        XCTAssertEqual(AgentUsagePresentation.parseBlocked("{}"), SessionBlocked())
        let parsed = AgentUsagePresentation.parseBlocked("""
            {"kind":"rate_limit","agent":"claude","window":"session",
            "resetsAt":"2026-08-28T12:00:00.000Z","since":"2026-08-28T09:00:00Z"}
            """)
        XCTAssertEqual(parsed?.kind, "rate_limit")
        XCTAssertEqual(parsed?.window, "session")
        XCTAssertEqual(parsed?.resetsAt, "2026-08-28T12:00:00.000Z")
        // A bare `{}` is still "blocked" — the badge falls back to the
        // rate-limit wording rather than showing nothing.
        XCTAssertEqual(
            AgentUsagePresentation.blockedBadgeLabel(SessionBlocked(), now: now),
            "Rate limited"
        )
    }

    private func usage(
        _ row: DeviceEntity?,
        agent: String? = "claude",
        status: String = "running",
        deviceId: String? = "dev-1",
        now: Date
    ) -> SessionAgentUsage? {
        AgentUsagePresentation.sessionUsage(
            status: status, cli: agent, deviceId: deviceId, userId: "me",
            devices: row.map { [$0] } ?? [], now: now
        )
    }

    private func device(agentUsage: String?) -> DeviceEntity {
        DeviceEntity(
            id: "row-1", userId: "me", deviceId: "dev-1", label: "macbook",
            agentAccounts: accountsJson, agentUsage: agentUsage,
            agentUsageAt: "2026-08-28T09:58:00Z"
        )
    }
}
