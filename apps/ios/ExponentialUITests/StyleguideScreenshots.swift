import XCTest

/// Styleguide screenshots (fastlane snapshot, `fastlane styleguide_screenshots`).
///
/// A SECOND capture suite next to StoreScreenshots: where the store set sells
/// the product in eight slides, this one photographs the SURFACES — the shots a
/// cross-platform design review compares side by side against the web, desktop
/// and Android captures of the same screens.
///
/// The names below are a CROSS-PLATFORM CONTRACT and byte-exact: the other
/// clients emit the same `sg_*` basenames so the compositor can pair them up.
/// Never rename or reorder them without changing every client — and never add
/// one here without the paired Android shot in StyleguideScreenshotsTest.kt.
/// `packages/view-catalog/src/views.test.ts` gates both directions, and
/// additionally requires the iOS and Android `sg_*` sets to be IDENTICAL.
///
///   sg_sign-in ·
///   sg_board-empty ·
///   sg_board-bulk-edit · sg_issue-comments · sg_issue-reporter-comments · sg_issue-properties ·
///   sg_issue-create · sg_issue-create-board (#EXP-2668) · sg_search · sg_my-issues · sg_agents ·
///   sg_chat · sg_composer-menu · sg_chat-issues ·
///   sg_machine-settings · sg_settings-agents · sg_settings-team-agent · sg_settings-assistant · sg_settings-model-jobs · sg_chats ·
///   sg_session-row · sg_pr-row ·
///   sg_settings-root · sg_settings-team ·
///   sg_settings-account · sg_onboarding · sg_onboarding-create-team ·
///   sg_invite-accept · sg_onboarding-invite ·
///   sg_onboarding-devices · sg_agent-home · sg_search-list ·
///   sg_teams · sg_team · sg_assistant-tab ·
///   sg_getting-started · sg_feedback-states · sg_work-card ·
///   sg_script-card · sg_comment-call-card · sg_chat-screen · sg_agent-channel ·
///   sg_session · sg_trace · sg_code-block · sg_ask-dock · sg_dock-card · sg_record-form-field-states · sg_plan-card · sg_elicitation-card · sg_relay-ask ·
///   sg_chat-list · sg_phone-tab-bar · sg_phone-page-header · sg_chat-header ·
///   sg_chat-transcript · sg_sealed-locked · sg_chat-menus · sg_chat-selection · sg_schedule-picker · sg_mention-pill ·
///   sg_app-export · sg_app-import · sg_app-draft · sg_app-versions · sg_app-settings · sg_app-data · sg_voice-call · sg_call-controls · sg_call-pill · sg_device-readiness ·
///   sg_plan-page · sg_annotate (#EXP-2740) · sg_team-avatar ·
///   sg_share-targets · sg_share-composer · sg_composer-add-file ·
///   sg_add-server · sg_drafts · sg_composer-slash-menu · sg_session-slash-menu ·
///   sg_settings-assistant-meeting · sg_settings-boards · sg_settings-general · sg_settings-members ·
///   sg_settings-labels · sg_settings-repositories · sg_repo (EXP-1616) · sg_new-repository (EXP-2171) · sg_onboarding-join (EXP-1558) ·
///   sg_app-run (VAPP-242) ·
///   sg_app-record-table · sg_app-record-form · sg_app-calendar · sg_app-timeline · sg_app-catalog · sg_app-connect ·
///   sg_app-publish · sg_app-versions-sweep · sg_app-version-preview ·
///   sg_app-settings-links · sg_app-settings-automations · sg_app-events (#EXP-1850) ·
///   sg_app-csv-import · sg_app-record-history · sg_app-record-undo ·
///   sg_team-avatar · sg_device-attention ·
///   sg_os-live-activity · sg_os-live-activity-island · sg_os-notification-actions ·
///   sg_install-approval · sg_install-waiting (#EXP-1950) ·
///   sg_new-composer-issue · sg_new-composer-assistant · sg_new-composer-agent ·
///   sg_new-composer-device · sg_new-composer-teams · sg_new-composer-context (#EXP-2696) ·
///   sg_new-composer-plus · sg_session-composer (#EXP-2763) · sg_new-composer-design (#EXP-2772) ·
///   sg_new-composer-agents (#EXP-2974) · sg_new-composer-account (#EXP-2782) · sg_new-composer-model (Opus 5.6) · sg_composer-attachments (#EXP-2900)
///
/// EXP-1295 (Chats v2) repointed the shots whose screens left (Reviews,
/// the work faces, the Recent sheet, the builtin actions, the action page)
/// and retired `sg_chat-action`, `sg_action-runs`, `sg_action-create`,
/// `sg_run-changes` and `sg_trigger-editor`. EXP-1309 then moved every
/// shot off its hand-written specimen onto the LIVE app over the
/// seed web/desktop photograph, so they cannot drift from it again:
///   * `sg_agent-home` = the dawn home the app lands on (`agent-page`)
///     (`sg_session-row` is a specimen since session 20b7fdc2: the island's
///     rows, `walkSpecimens`; it used to photograph the Chats tab);
///   * `sg_chats` = the Chats tab (Agents band, Needs you · Running ·
///     Recent, each row's quiet word off its pull requests);
///     `sg_agent-channel` = the Triage agent's channel off its Agents row;
///     `sg_chat-screen` = the cold-start chat (DEMO_CHAT_ID); `sg_session` =
///     its "Profile the launch path" session card's page in that chat
///     (EXP-1343; DEMO_SESSION_ID, fed by the relay stub), its pending
///     question in the composer's place;
///   * `sg_settings-team-agent` = Settings → team → Agents → Triage;
///   * `sg_pr-row` = the issue page's pull-request row (S-3 retired
///     `sg_guide` + `sg_guide-section` with the Guide tab).
///
/// EXP-1284 added `sg_chat-screen` + `sg_agent-channel` (the CHAT screen).
///
/// EXP-1259 added the last four: the Agent HOME the app lands on (the
/// greeting over the composer, nothing beneath it), the `#` typeahead's
/// search-list sheet, Getting started's block (Settings' entry sheet) and the
/// Feedback states screen (`FeedbackStatesScreen`, opened by
/// `-uiTestingStyleguide feedback-states` on a signed-out relaunch). The run chat's three cards
/// (`sg_work-card`, `sg_script-card`, `sg_comment-call-card`, EXP-1240/1279/
/// 1241) ride the same seam (`ChatCardsScreen`).
///
/// EXP-909 retired `sg_usage`: the cross-device Accounts section it
/// photographed is gone — every machine lists its own logins under its row, so
/// `sg_agents` is the one shot of them. It still needs the relay stub's demo
/// device: its heartbeat announces the agent accounts those rows list.
///
/// EXP-725 added `sg_onboarding-invite` + `sg_onboarding-devices`: the wizard
/// runs the same four steps on every client now, and the last two need a
/// RESOLVED team, which the newcomer has not got. They are captured as the
/// starter identity, relaunched with `-uiTestingOnboardingStep invite` so the
/// wizard parks on step 3 without anything being submitted.
///
/// EXP-698 r5 added `sg_onboarding-create-team`: the create-or-join team
/// form. It used to be photographed in the New team sheet; it is now the
/// newcomer's wizard page (Create a team pushed off the choice page), the
/// full-screen step card web draws, beside `sg_onboarding-join`.
/// #EXP-1384 retired `sg_board-switcher` with the sheet it
/// photographed. #EXP-2109 retired the board menu and added the live
/// `sg_teams`, `sg_team` and `sg_assistant-tab`.
///
/// EXP-642 reshuffled the front of the set: the old `sg_instance-picker` shot
/// IS the cloud Apple/Google chooser a first-run user meets, so it took over
/// the `sg_sign-in` name, and the password-form shot that used to carry it is
/// gone (the form is a self-hosting detail, not the sign-in surface). The
/// login flow itself is unchanged — the suite still signs in with it.
/// EXP-566 had earlier retired `sg_settings-personal` in favour of the properly
/// paired sg_settings-root (the top-level list) + sg_settings-account (the
/// server/account detail).
///
/// Prerequisites — a seeded dev server (`apps/web/scripts/seed-screenshots.ts`:
/// demo@exponential.at / screenshots-demo, team "Acme", boards "Mobile App" +
/// the empty "Launch Marketing", showcase issue APP-5, open PRs and the
/// chats holding them, the team agents, actions) PLUS, since EXP-642, the
/// relay stub: `bun run screenshots:desktop` (apps/web) registers the demo
/// user's OWN device row, which is what `sg_machine-settings` (gated `isMine
/// && registered`) and the `sg_chat*` shots photograph, and (EXP-1309)
/// serves the scripted feed `sg_session` watches over eNet (VAPP-168).
///
/// Every shot is gated on real seeded content, never on a container element —
/// an empty list still renders its container and would silently ship a blank
/// styleguide page. The capture-only card + feedback screens at the end draw
/// fake rows by design (no seed counterpart). Shared
/// launch/sign-in/tap helpers live in ScreenshotFlow.swift, including the
/// `snapshot(_:settle:)` overload every capture below goes through (it honours
/// the lane's optional `shots:` allowlist).
final class StyleguideScreenshots: XCTestCase {

    /// Set at the very end of the capture walk, so the `shots:` typo check in
    /// tearDown never piles a second failure onto a run that already broke.
    private var finished = false

    override func tearDown() {
        assertRequestedShotsWereReached(suiteFinished: finished)
        super.tearDown()
    }

    private static let teamName = "Acme"
    /// APP-5 — the showcase issue: the only one the seed gives comment replies
    /// (four comments, incl. an `@mention` + `#APP-2` issue ref).
    private static let showcaseTitle = "Reduce cold start below 800 ms"
    /// EXP-1341: the cold-start chat (DEMO_CHAT_ID) is titled off its
    /// linked issues (APP-5, APP-10, FB-3), session-title.json `titles.issues`:
    /// `#APP-5 Reduce cold start below 800 ms + 2`; matched on the issue title.
    private static let coldStartChatTitle = "Reduce cold start below 800 ms"
    /// First comment on APP-5, plain text before any markdown decoration.
    private static let showcaseCommentFragment = "Profiled on a mid-range device"
    /// #EXP-1754: the widget-filed issue (APP-19) and its deleted member's note.
    private static let widgetTitle = "Can't sign in on the iPad app"
    private static let widgetCommentFragment = "Same spinner on an iPad Air here"
    /// Assigned to the demo user, so it is on My Issues.
    private static let myIssueTitle = "Dark mode contrast pass across settings"
    /// APP-14: the seed's realPr issue (its open PR row).
    private static let guideTitle = "Group board issues by assignee"
    /// FB-9's chat (DEMO_AWAY_SESSION_ID), on the offline build server.
    private static let awayChatTitle = "Sort today's widget reports"
    /// APP-15: its chat carries the seeded quick replies.
    private static let batchGuideTitle = "Batch-edit labels from the board"
    private static let searchQuery = "by:alex"
    /// A seeded board — the anchor that says we are on TEAM settings rather
    /// than the outer Settings screen (both carry the nav title "Settings").
    private static let seededBoardName = "Mobile App"
    /// The seed's SECOND board: created empty on purpose, so the "no issues
    /// yet" state is photographable without deleting anything (EXP-642).
    private static let emptyBoardName = "Launch Marketing"
    /// EXP-1558: the bulk-edit selection = the board's first three rows
    /// (APP-6, APP-7, APP-9 at the top of Backlog), the ones web's
    /// `openBoardBulkEdit` checks, so every client photographs one selection.
    private static let bulkTitles = [
        "Push notification deep links open the wrong tab",
        "Add drag-and-drop reordering on the board",
        "Offline queue for issue edits",
    ]
    /// EXP-1551: the two issues every client's `chat-issues` chips, in order
    /// (web `demo-ids.ts` `CHAT_ISSUE_IDENTIFIERS`: `$issueA` APP-3, `$issueB`
    /// APP-6).
    private static let chatIssueTitles = [
        "Dark mode contrast pass across settings",
        "Push notification deep links open the wrong tab",
    ]
    /// The device `bun run screenshots:desktop` registers for the demo user.
    private static let demoDeviceName = "Alex's MacBook Pro"
    /// The login that device announces for its agents (`screenshot-demo.ts`
    /// `DEMO_AGENT_STATUS`) — EXP-909: the first login row UNDER the machine
    /// row names it.
    private static let demoAccountEmail = "demo@exponential.at"
    /// The Triage agent (`DEMO_AGENT_ID`): its channel and settings page.
    private static let agentName = "Triage"
    /// #EXP-1735: the seeded lead Assistant's member (the demo user).
    private static let leadName = "Alex Carter"
    /// The cold-start chat's child session (`DEMO_SESSION_ID`).
    private static let sessionTitle = "Profile the launch path"
    /// Its id (`DEMO_SESSION_ID`): the strip chip of its chat page.
    private static let sessionId = "7c1f0a52-6f3c-4e19-9a2b-2d5d0f7c8e41"
    /// VAPP-122: the seeded Working hours app (`DEMO_APP_SLUG`, with
    /// records), whose editor's Preview tab is the `app` shot.
    private static let appSlug = "working-hours"
    private static let appName = "Working hours"
    /// VAPP-176: the seeded Release checklist app (`DEMO_APP_EMPTY_ID`): no
    /// version and no editor session = a DRAFT (Jonas's, so leaving its
    /// editor never discards it).
    private static let draftAppSlug = "release-checklist"
    private static let draftAppName = "Release checklist"
    /// EXP-1558: the demo user's title-less seeded draft's row, which only
    /// the Drafts list draws (its other draft shares APP-9's title).
    private static let draftTitle = "Untitled draft"

    @MainActor
    func testCaptureStyleguideScreenshots() throws {
        continueAfterFailure = false

        let app = makeScreenshotApp()

        if Self.specimensOnly {
            walkSpecimens(app)
            return
        }

        // ── sg_sign-in: the pre-login server chooser ─────────────────────────
        // EXP-1267: the simulator is no longer erased; `launchSignedOut`
        // relaunches the app in a fresh-install state with no account, so it
        // always boots onto InstanceView — its cloud (Apple / Google) buttons
        // plus the "Use a self-hosted instance" link, untouched.
        // `awaitLaunchStage` deliberately taps NOTHING, so this is the state a
        // first-run user sees, and it is what the web/desktop `sign-in` shots
        // show too.
        launchSignedOut(app)
        let launch = awaitLaunchStage(app)
        guard launch == .instancePicker else {
            XCTFail("sg_sign-in: expected the untouched instance picker, found \(launch) — is the -uiTestingReset seam compiled in (DEBUG)?")
            return
        }
        snapshot("sg_sign-in", settle: 1)

        // The password form is deliberately NOT photographed any more
        // (EXP-642): relaunch signed in with the reused demo session (the
        // login UI only as the fallback).
        let injected = launchSignedIn(app)

        // ── sg_agent-home: the composer page (EXP-1253/1295; #EXP-2109: the
        // New popup's Chat) ─────────────────────────────────────────────────
        // EXP-1316: the column pinned to the bottom, the dawn standing on the
        // composer card, its options line under it; no Running band.
        openNewChat(app)
        expect(
            anyElement(app, identified: "agent-page"),
            within: Wait.firstSync,
            "New › Chat opened no composer page"
        )
        // #EXP-2696: the page IS THE New composer (its tabs, the Assistant
        // picked).
        expect(
            anyElement(app, identified: "new-composer"),
            within: Wait.sync,
            "The home drew no composer"
        )
        // The demo user's ONE New composer draft is shared by every client
        // (and a run that failed midway leaves one): discard it, reopen.
        discardNewComposerDraft(app)
        snapshot("sg_agent-home", settle: 2)
        closeNewComposer(app)

        // ── sg_assistant-tab · sg_teams · sg_teams-menu (#EXP-2109, live) ────────
        if ScreenshotShots.isWanted("sg_assistant-tab") {
            showTab(app, "tab-assistant", root: "assistant-tab")
            // #FEED-271: an agent's header has no tabs: wait on its `…`.
            expect(anyElement(app, identified: "session-menu"), within: Wait.sync, "The Assistant tab drew no chat")
            snapshot("sg_assistant-tab", settle: 3)
        }
        if ScreenshotShots.isWanted("sg_teams") || ScreenshotShots.isWanted("sg_teams-menu") {
            showTeam(app)
            expect(
                app.buttons.matching(identifier: "tree-row-board").firstMatch, within: Wait.sync, "The tree drew no board"
            )
            snapshot("sg_teams", settle: 2)
            treeRow(app, "board", "Mobile App").press(forDuration: 0.8)
            expect(anyElement(app, identified: "team-menu"), within: Wait.nav, "A board's hold raised no menu")
            snapshot("sg_teams-menu", settle: 1)
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.1)).tap()
        }
        // ── sg_new-repository (#EXP-2171, repo-page.json NEW › REPOSITORY):
        // the first team row's + (THE New list) › Repository; the page on its
        // preselected Host on Exponential tile. Back returns to the tree.
        if ScreenshotShots.isWanted("sg_new-repository") {
            showTeam(app)
            let add = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", "team-new-")).firstMatch
            expect(add, within: Wait.sync, "The tree drew no team row +")
            add.tap()
            let pick = app.buttons.matching(identifier: "sidebar-new-repository").firstMatch
            expect(pick, within: Wait.nav, "The New list has no Repository")
            pick.tap()
            expect(anyElement(app, identified: "new-repository-page"), within: Wait.nav, "New › Repository opened no page")
            expect(anyElement(app, identified: "new-repo-create"), within: Wait.nav, "The page drew no hosted form")
            snapshot("sg_new-repository", settle: 2)
            goBack(app)
        }

        // ── sg_app: the tree's app rows, then
        // the Team dashboard editor (VAPP-110, DEMO_APP_SLUG) on its Chat tab.
        // Gated: opening the editor and leaving it ENDS the seeded editor
        // session, so only a run that wants these shots visits.
        // VAPP-121: sg_app-export · sg_app-import ride the same walk.
        // VAPP-176: sg_app-draft too (the Release checklist draft's editor).
        // VAPP-177: sg_app-versions · sg_app-settings (the editor's … menu).
        // VAPP-178: sg_app-data (the editor's Data segment).
        // VAPP-242: sg_app-run (a row tap RUNS the app; the editor = … › Edit app).
        if ["sg_app-run", "sg_app", "sg_app-export", "sg_app-import", "sg_app-draft", "sg_app-versions", "sg_app-settings", "sg_app-data"]
            .map(ScreenshotShots.isWanted).contains(true) || Self.richAppShots.map(ScreenshotShots.isWanted).contains(true) {
            walkApps(app)
        }
        // The rich demo apps (CRM, Leave planner, Ops desk) + Team dashboard's
        // publish states: walkRichApps ends on the team page.
        if Self.richAppShots.map(ScreenshotShots.isWanted).contains(true) {
            walkRichApps(app)
            returnToTeam(app)
        }

        // Teams › Acme › the board.
        showBoard(app)

        // The FIRST sync after sign-in: the one long wait of the run.
        let showcaseRowTitle = app.staticTexts[Self.showcaseTitle]
        expect(
            showcaseRowTitle,
            within: Wait.firstSync,
            "Issue list never synced (missing showcase issue \(Self.showcaseTitle))"
        )
        if !injected { dismissSavePasswordSheet(timeout: 3) }

        // ── sg_board-empty: a board with no issues on it ─────────────────────
        // The seed's second board ("Launch Marketing") is created empty for
        // exactly this shot, so nothing has to be deleted to reach the state.
        showBoard(app, Self.emptyBoardName)
        expect(
            app.staticTexts["No issues yet"],
            within: Wait.sync,
            "\(Self.emptyBoardName) did not render its empty state"
        )
        snapshot("sg_board-empty", settle: 2)
        showBoard(app, Self.seededBoardName)
        expect(
            showcaseRowTitle,
            within: Wait.sync,
            "Did not get back to \(Self.seededBoardName)"
        )

        // ── sg_board-bulk-edit: multi-select + the bulk action bar ───────────
        // Long-press enters selection mode (with a haptic tick); a plain tap on
        // each further row then adds it. EXP-1558: the first three rows, at
        // the top of the list as the board opens (web's selection).
        let bulkRows = Self.bulkTitles.map { app.staticTexts[$0].firstMatch }
        for (title, row) in zip(Self.bulkTitles, bulkRows) {
            XCTAssertTrue(row.waitForExistence(timeout: Wait.sync) && row.isHittable, "\(title) is not on screen as the board opens")
        }
        bulkRows[0].press(forDuration: 1.0)
        let bulkBar = anyElement(app, identified: "bulk-selection-bar")
        expect(
            bulkBar,
            within: Wait.nav,
            "Long-press did not enter multi-select"
        )
        for row in bulkRows.dropFirst() {
            row.tap()
        }
        expect(
            bulkBar.staticTexts["\(Self.bulkTitles.count)"],
            within: Wait.nav,
            "The bulk bar does not count \(Self.bulkTitles.count) selected rows"
        )
        snapshot("sg_board-bulk-edit", settle: 2)
        // Leave selection mode — every later shot assumes the plain list.
        app.buttons["Clear selection"].firstMatch.tap()
        _ = bulkBar.waitForNonExistence(timeout: Wait.nav)

        // ── sg_board-flow (#EXP-2583, board-flow.json): the board's `…` ›
        // Flow, the seeded board's last 12 weeks. A detour back to the board.
        if ScreenshotShots.isWanted("sg_board-flow") {
            anyElement(app, identified: "board-menu").tap()
            let flow = anyElement(app, identified: "sidebar-menu-flow")
            expect(flow, within: Wait.nav, "The board menu has no Flow")
            flow.tap()
            expect(anyElement(app, identified: "board-flow-page"), within: Wait.sync, "The Flow page never loaded")
            snapshot("sg_board-flow", settle: 3)
            goBack(app)
            expect(showcaseRowTitle, within: Wait.nav, "Did not return from the Flow page")
        }

        // ── sg_issue-comments: APP-5 scrolled to its comments ──────────
        // Tap the row's TITLE text, never the `issue-row-*` element (EXP-348).
        expect(showcaseRowTitle, within: Wait.nav, "Did not return to the board")
        openIssue(app, title: Self.showcaseTitle)
        let commentsHeader = app.staticTexts["comment-replies-header"]
        expect(commentsHeader, within: Wait.nav, "Issue detail did not open")
        // The comments shape can lag the issues shape by tens of seconds right
        // after the first login — gate on a real comment body, not the header.
        expect(
            anyElement(app, containing: Self.showcaseCommentFragment),
            within: Wait.sync,
            "The comments on APP-5 never synced"
        )
        // ── sg_issue-properties: the combined properties sheet ───────────────
        // EXP-1676: BEFORE the comments scroll: the page at its top behind the
        // sheet, the backdrop web-mobile photographs.
        // Still on APP-5: the bottom bar's leading circle opens it (moderators
        // only — the demo user owns the team). The sheet rows carry the
        // property name inside the row BUTTON's merged label, so match on a
        // contained fragment rather than an exact staticText.
        //
        // A self-contained DETOUR: it opens a sheet and closes it again, and
        // no later shot depends on it. So unlike the rest of the walk it is
        // skipped whole when a `shots:` run did not ask for it — a broken
        // properties sheet must not cost a scoped run its unrelated shots.
        // `isWanted` still records the id as reached for the typo check.
        if ScreenshotShots.isWanted("sg_issue-properties") {
            let propertiesButton = app.buttons["issue-properties-button"]
            expect(propertiesButton, within: Wait.nav, "Properties button missing on the issue detail")
            let propertiesHeadline = app.staticTexts["Properties"]
            // ONE tap, on purpose (EXP-1160): this is the first sheet the
            // page presents since the screen opened, the case the paged
            // `TabView` broke (it presented the sheet twice and tore both
            // down). A retry here would hide that regression.
            propertiesButton.tap()
            expect(
                propertiesHeadline,
                within: Wait.nav,
                "Properties sheet did not open on its first tap"
            )
            expect(
                anyElement(app, containing: "Priority"),
                within: Wait.nav,
                "Properties sheet never showed its property rows"
            )
            snapshot("sg_issue-properties", settle: 2)
            // EXP-687: no sheet has a close button any more. Let the sheet
            // finish animating out before the nav-bar back tap, or that tap
            // lands on the dismissing sheet.
            dismissSheet(app, whileVisible: propertiesHeadline)
            _ = propertiesHeadline.waitForNonExistence(timeout: Wait.nav)
            settle(1)
        }
        // The detail is one long ScrollView with no scroll-to anchor; walk down
        // until the "Activity" header is on screen, then two more swipes so the
        // chat — not the header — fills the frame.
        scrollUntilVisible(app, commentsHeader, attempts: 14)
        // EXP-1676: web's and Android's frame = the END of the page's scroller.
        for _ in 0..<6 { app.swipeUp() }
        settle(1)
        snapshot("sg_issue-comments", settle: 2)

        goBack(app)

        // ── sg_issue-reporter-comments: APP-19, the widget-filed issue, at
        // its comments (#EXP-1754): the reporter's reply in the hue of their
        // name, a deleted member's note grey. A self-contained detour, skipped
        // whole when a scoped `shots:` run did not ask for it.
        if ScreenshotShots.isWanted("sg_issue-reporter-comments") {
            expect(showcaseRowTitle, within: Wait.nav, "Did not return to the board")
            openIssue(app, title: Self.widgetTitle)
            let widgetComments = app.staticTexts["comment-replies-header"]
            expect(widgetComments, within: Wait.nav, "The widget issue did not open")
            expect(
                anyElement(app, containing: Self.widgetCommentFragment),
                within: Wait.sync,
                "The comments on APP-19 never synced"
            )
            scrollUntilVisible(app, widgetComments, attempts: 14)
            for _ in 0..<6 { app.swipeUp() }
            settle(1)
            snapshot("sg_issue-reporter-comments", settle: 2)
            goBack(app)
        }

        // ── sg_issue-create: the new-issue page ─────────────────────────────
        // The bar's New › Issue, from the board it files into. The title
        // field takes focus on appear; EXP-1558: the shot lowers the keyboard,
        // the state the other clients photograph. EXP-1654: nothing is typed
        // — every other platform shows the EMPTY form (placeholder title,
        // Create disabled), and an untyped page autosaves no draft.
        showBoard(app)
        expect(showcaseRowTitle, within: Wait.nav, "Board did not come back for the compose shot")
        openNewMenu(app, "Issue")
        // #EXP-2696: New › Issue = THE New composer on its Issue tab.
        let titleField = app.textFields["new-composer-title"]
        expect(titleField, within: Wait.nav, "Create-issue page did not open")
        dismissKeyboard(app)
        snapshot("sg_issue-create", settle: 2)
        // ── sg_issue-create-board (#EXP-2668): the FIRST chip, the board,
        // open: THE genUI Select of the team › board pick. Nothing is picked,
        // so the page stays empty; a scrim tap closes the popup again.
        if ScreenshotShots.isWanted("sg_issue-create-board") {
            let boardChip = app.buttons["issue-draft-board-chip"].firstMatch
            expect(boardChip, within: Wait.nav, "The New issue page has no board chip")
            boardChip.tap()
            snapshot("sg_issue-create-board", settle: 2)
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.08)).tap()
            settle(1)
        }
        // EXP-1170: the run must not leave anything in the seed; Back from
        // an empty page writes nothing (and deletes a transient row if one
        // was ever written).
        app.buttons["Back"].firstMatch.tap()
        // A clear that left a character behind (a slow keyboard) keeps
        // content on the page, so Back asks the EXP-1212 leave prompt:
        // Discard it — the run must leave nothing in the seed either way.
        let discard = app.buttons["Discard"].firstMatch
        if discard.waitForExistence(timeout: 2) { discard.tap() }
        _ = titleField.waitForNonExistence(timeout: Wait.nav)

        // ── sg_search: the search view with seeded results ───────────────────
        // EXP-686: Search is a push off a root page's header.
        showTab(app, "tab-chats", root: "chats-inbox")
        let searchButton = app.buttons["header-search"]
        expect(searchButton, within: Wait.nav, "Search button missing")
        searchButton.tap()
        let searchField = app.textFields["search-field"]
        expect(searchField, within: Wait.nav, "Search field missing")
        focus(searchField)
        searchField.typeText(Self.searchQuery)
        // SLOP-28: the result is THE search-list row, labelled
        // "IDENT Title" — match the title inside it.
        expect(
            anyElement(app, containing: Self.showcaseTitle),
            within: Wait.sync,
            "Search never returned the seeded issue for \"\(Self.searchQuery)\""
        )
        // EXP-1676: the keyboard down, the state the other clients photograph.
        dismissKeyboard(app)
        snapshot("sg_search", settle: 2)
        goBack(app)

        // ── sg_my-issues: the board's "My issues" tab (EXP-1373/#EXP-1836) ──
        showBoard(app)
        let myIssuesChip = anyElement(app, identified: "board-chip-mine")
        expect(myIssuesChip, within: Wait.nav, "My issues chip missing")
        myIssuesChip.tap()
        expect(
            app.staticTexts[Self.myIssueTitle].firstMatch,
            within: Wait.sync,
            "My Issues never showed the issues assigned to the demo user"
        )
        snapshot("sg_my-issues", settle: 2)
        // ── sg_drafts: the board's Drafts chip (EXP-1558; web-mobile's
        // `?chip=drafts`): the demo user's seeded drafts. A detour.
        if ScreenshotShots.isWanted("sg_drafts") {
            let draftsChip = anyElement(app, identified: "board-chip-drafts")
            expect(draftsChip, within: Wait.nav, "The board has no Drafts chip — reseed with `bun run seed:screenshots` (the demo user's drafts)")
            draftsChip.tap()
            // EXP-1647: a draft row is ONE combined button (title + age).
            expect(
                anyElement(app, containing: Self.draftTitle),
                within: Wait.sync,
                "The Drafts chip never listed the seeded draft \"\(Self.draftTitle)\""
            )
            snapshot("sg_drafts", settle: 2)
        }
        anyElement(app, identified: "board-chip-all").tap()

        // ── sg_agents: the machines / command centre ─────────────────────────
        // Since EXP-642 this lane needs the relay stub (`screenshots:desktop`):
        // the demo user's own device row is what the next three shots are
        // taken from, and an empty machines list is not a useful reference
        // shot either. EXP-686 renamed the surface to Devices (the shot id
        // stays sg_agents).
        // #EXP-1384: Devices is the Team page's last settings row.
        openDevices(app)
        expect(
            app.navigationBars["Devices"],
            within: Wait.nav,
            "Devices surface never appeared"
        )
        expect(
            app.staticTexts[Self.demoDeviceName].firstMatch,
            within: Wait.network,
            "No \(Self.demoDeviceName) row — is `bun run screenshots:desktop` running?"
        )
        // EXP-1560 (`devices-list.json`): a device is ONE card in a grid,
        // its logins as brand-mark icons (the email rides the icon's
        // accessibility label), so the demo login is in frame straight away.
        expect(
            anyElement(app, containing: Self.demoAccountEmail),
            within: Wait.network,
            "No \(Self.demoAccountEmail) login icon — is the stub device reporting agent accounts?"
        )
        // EXP-1560 (the "Device card" entry): a login with an attention item
        // wears the amber run-mark badge; soft — the demo logins may all be
        // healthy. The outdated demo desktop's update line lives in its `⋯`.
        _ = app.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier BEGINSWITH 'device-login-badge-'"))
            .firstMatch.waitForExistence(timeout: Wait.sync)
        // FEED-149: the demo user OWNS Acme, so the teammate's shared build
        // server's card carries a `⋯` (the owner's Remove from this team) —
        // beside the demo user's own card's `⋯`.
        let deviceActions = app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH 'device-actions-'")
        )
        expect(deviceActions.element(boundBy: 1), within: Wait.sync,
               "No ⋯ on the shared team device — is the demo user Acme's owner?")
        snapshot("sg_agents", settle: 2)

        // ── sg_add-server: the band's Add device sheet (EXP-1169; web's
        // `openAddServer`): the desktop download and the CLI one-liner. A
        // detour: the sheet is swiped away again.
        if ScreenshotShots.isWanted("sg_add-server") {
            let addDevice = app.buttons["Add device"].firstMatch
            expect(addDevice, within: Wait.nav, "The Devices band has no Add device pill")
            addDevice.tap()
            let addSheet = anyElement(app, identified: "add-device-sheet")
            expect(addSheet, within: Wait.nav, "Add device opened no sheet")
            expect(anyElement(app, identified: "install-snippet"), within: Wait.sync, "The Add device sheet drew no install one-liner")
            snapshot("sg_add-server", settle: 2)
            dismissSheet(app, whileVisible: app.staticTexts["Add device"].firstMatch)
            _ = addSheet.waitForNonExistence(timeout: Wait.nav)
            settle(1)
        }

        // ── sg_chat / sg_chat-issues: the home composer ─────────────────────
        // EXP-825: the ONE launcher. EXP-909: a device row starts nothing any
        // more (its one control is the settings gear), so the bar's New ›
        // Chat opens the composer on the default device: an empty composer
        // starts a free request; Implement issue › chips two issues.
        // Nothing is ever submitted — a session would land on a real machine.
        openNewChat(app)
        // #EXP-2696: THE New composer, the Assistant tab picked by default
        // (new-composer.json `tabs`): that is `sg_chat`.
        expect(anyElement(app, identified: "new-composer"), within: Wait.nav, "Agent page did not open")
        expect(anyElement(app, identified: "new-composer-tabs"), within: Wait.sync, "The composer drew no tabs")
        snapshot("sg_chat", settle: 2)
        // ── sg_composer-slash-menu: `/` in the composer (NEW-7; web's
        // `typeSlashInComposer`): the team's seeded prompts over the bottom
        // row. EXP-1676: the menu follows the draft, so the keyboard is put
        // away like web's frame and the menu stays. Nothing is picked.
        if ScreenshotShots.isWanted("sg_composer-slash-menu") {
            let slashField = anyElement(app, identified: "new-composer-field")
            expect(slashField, within: Wait.nav, "The composer has no field")
            for dy in [0.05, 0.1, 0.2, 0.05, 0.1] where !app.keyboards.firstMatch.exists {
                slashField.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: dy)).tap()
                _ = app.keyboards.firstMatch.waitForExistence(timeout: Wait.nav)
            }
            expect(app.keyboards.firstMatch, within: Wait.nav, "The composer never took focus for the / shot")
            // #EXP-2185: `/` opens the menu only on an empty line; a draft an
            // earlier (failed) attempt left behind is cleared first.
            clearText(of: slashField.textViews.firstMatch)
            app.typeText("/")
            expect(
                anyElement(app, identified: "agent-composer-slash-menu"),
                within: Wait.sync,
                "Typing / opened no prompts menu — does the seed insert the team's prompts?"
            )
            dismissKeyboard(app)
            expect(
                anyElement(app, identified: "agent-composer-slash-menu"),
                within: Wait.nav,
                "The / menu closed with the keyboard — it follows the draft"
            )
            snapshot("sg_composer-slash-menu", settle: 2)
            clearSlashDraft(app, field: slashField)
        }

        // EXP-1249: the "+" is the composer's ONLY tool — its sheet of the
        // `composer-menu.json` rows is `sg_composer-menu`. #EXP-2696: its
        // Issue page is the Context multi-pick: each pick lands as an
        // inline `#IDENT` chip in the text, the list stays open.
        anyElement(app, identified: "new-composer-plus").tap()
        let plusMenu = anyElement(app, identified: "agent-composer-menu")
        expect(plusMenu, within: Wait.nav, "The + menu did not open")
        snapshot("sg_composer-menu", settle: 2)
        anyElement(app, identified: "agent-composer-menu-implement-issue").tap()
        let issuePicker = anyElement(app, identified: "new-composer-context-picker")
        expect(issuePicker, within: Wait.nav, "The Context page did not open")
        // EXP-1551: the same two issues web chips (APP-3 then APP-6), each
        // filtered first so its row is on screen whatever the list's order.
        let issueSearch = app.textFields.firstMatch
        expect(issueSearch, within: Wait.nav, "The Context page has no search input")
        for title in Self.chatIssueTitles {
            issueSearch.coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap()
            clearText(of: issueSearch)
            issueSearch.typeText(title)
            let row = app.descendants(matching: .any)
                .matching(identifier: "search-list-row")
                .matching(NSPredicate(format: "label CONTAINS %@", title))
                .firstMatch
            expect(row, within: Wait.sync, "The Context page never listed \"\(title)\"")
            row.tap()
        }
        dismissSheet(app, whileVisible: issuePicker)
        _ = issuePicker.waitForNonExistence(timeout: Wait.nav)
        dismissKeyboard(app)
        snapshot("sg_chat-issues", settle: 2)

        // ── sg_search-list: the `#` typeahead's sheet (SLOP-28) ─────────────
        // Typing `#` in the composer opens THE search list as a bottom sheet,
        // its input focused and prefilled with the token after the `#`.
        let composerField = anyElement(app, identified: "new-composer-field")
        // EXP-1558: the field is a block editor in a scroll view. #EXP-2696:
        // its text holds the two issue chips (a tap on one opens the issue)
        // and the box's blank space under them puts the caret at the end
        // (plan v4), so tap that and wait for the keyboard before typing.
        let composerText = composerField.textViews.firstMatch
        composerField.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.97)).tap()
        _ = app.keyboards.firstMatch.waitForExistence(timeout: Wait.nav)
        for (dx, dy) in [(0.95, 0.8), (0.95, 0.5), (0.95, 0.2)] where !app.keyboards.firstMatch.exists {
            composerText.coordinate(withNormalizedOffset: CGVector(dx: dx, dy: dy)).tap()
            _ = app.keyboards.firstMatch.waitForExistence(timeout: Wait.nav)
        }
        app.typeText("Explain #")
        let refSheet = anyElement(app, identified: "issue-ref-search-sheet")
        expect(refSheet, within: Wait.nav, "Typing # did not open the search-list sheet")
        // EXP-1558: `APP`, the seeded board's key, as web types it
        // (view-recipes `typeIssueRef`): every issue matches, the list's
        // uncapped face. #EXP-2185: the sheet's input takes focus a beat
        // after the sheet appears; typed before that, part of the token
        // lands in the composer. Type once the input owns the keyboard.
        let refInput = refSheet.descendants(matching: .any).matching(identifier: "search-list-input").firstMatch
        expect(refInput, within: Wait.nav, "The # sheet drew no search input")
        let focused = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: refInput)
        XCTAssertEqual(XCTWaiter().wait(for: [focused], timeout: Wait.nav), .completed, "The # sheet's input never took focus")
        refInput.typeText("APP")
        expect(
            app.descendants(matching: .any).matching(identifier: "search-list-row").element(boundBy: 2),
            within: Wait.sync,
            "The # sheet never listed the seeded issues for \"APP\""
        )
        // EXP-1676: the keyboard down, the state the other clients photograph.
        dismissKeyboard(app)
        snapshot("sg_search-list", settle: 2)
        dismissSheet(app, whileVisible: refSheet)
        _ = refSheet.waitForNonExistence(timeout: Wait.nav)
        // The composer keeps focus, and the keyboard hides the floating bar:
        // empty it (nothing left behind) and drag the page to dismiss it.
        // #EXP-2185: the text lives in the field's text view (the field is
        // its scroll view, which carries no value): clear THAT, or the
        // `Explain #` draft outlives the walk.
        clearText(of: composerField.textViews.firstMatch)
        for _ in 0..<3 where app.keyboards.firstMatch.exists {
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
                .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9)))
            usleep(600_000)
        }
        // #EXP-2696 plan v4: the composer sheet lies over Devices.
        closeNewComposer(app)
        expect(
            app.navigationBars["Devices"],
            within: Wait.nav,
            "Did not return to the Devices surface"
        )
        settle(1)

        // ── sg_machine-settings: the device settings sheet ───────────────────
        // EXP-1560: Device settings is the own card's `⋯` item, and only on
        // own registered machines — which is why the relay stub is a
        // prerequisite. #EXP-2305: the stub's desktop (`screenshot-demo-desktop`),
        // not the first card (the seeded phone sorts before it and has no CI row).
        let ownActions = app.buttons["device-actions-screenshot-demo-desktop"].firstMatch
        expect(
            ownActions,
            within: Wait.sync,
            "No ⋯ on the device card — the stub device must be the demo user's OWN, registered machine"
        )
        ownActions.tap()
        let machineSettings = app.buttons["machine-settings"].firstMatch
        expect(machineSettings, within: Wait.nav, "No Device settings in the card's ⋯ menu")
        machineSettings.tap()
        let deviceSheet = anyElement(app, identified: "device-settings-sheet")
        expect(deviceSheet, within: Wait.nav, "Device settings sheet did not open")
        snapshot("sg_machine-settings", settle: 2)
        // EXP-694: the sheet autosaves and has no Done button — swipe it away.
        dismissSheet(app, whileVisible: deviceSheet)
        _ = deviceSheet.waitForNonExistence(timeout: Wait.nav)
        settle(1)

        // EXP-1553: sg_pr-row is a specimen now (THE PrRow: ring lead, tree
        // guides, the stack rail; `walkSpecimens`). Back on the board for the
        // issue walk below.
        showBoard(app)
        settle(1)

        // ── sg_chat-replies: the quick replies (EXP-1211) ──────────────────
        // APP-15's chat again, left on its Conversation: the seeded
        // `replies` card's row over the composer capsule.
        if ScreenshotShots.isWanted("sg_chat-replies") || ScreenshotShots.isWanted("sg_session-slash-menu") {
            openIssue(app, title: Self.batchGuideTitle)
            let chatChip = anyElement(app, identified: "issue-chat-chip")
            _ = scrollUntilVisible(app, chatChip)
            expect(chatChip, within: Wait.sync, "APP-15 sits in no chat — reseed with `bun run seed:screenshots`")
            chatChip.tap()
            let replies = anyElement(app, identified: "chat-replies")
            expect(replies, within: Wait.sync, "APP-15's chat drew no quick replies — reseed with `bun run seed:screenshots`")
            snapshot("sg_chat-replies", settle: 2)
            // ── sg_session-slash-menu: `/` in the same chat's composer
            // (NEW-7; web's `typeSlashInSessionComposer` on APP-15's chat):
            // the builtins, then the team's prompts. Nothing is sent.
            if ScreenshotShots.isWanted("sg_session-slash-menu") {
                // #EXP-1732: the chat is THE session screen; its composer
                // (`agent-composer-*`) may sit collapsed or already open.
                let capsule = anyElement(app, identified: "agent-composer-collapsed")
                if capsule.waitForExistence(timeout: 2), capsule.isHittable { capsule.tap() }
                let field = anyElement(app, identified: "agent-composer-field")
                expect(field, within: Wait.nav, "APP-15's chat has no composer field")
                for dy in [0.5, 0.25, 0.75] where !app.keyboards.firstMatch.exists {
                    field.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: dy)).tap()
                    _ = app.keyboards.firstMatch.waitForExistence(timeout: Wait.nav)
                }
                expect(app.keyboards.firstMatch, within: Wait.nav, "APP-15's chat composer never took focus for the / shot")
                app.typeText("/")
                expect(
                    app.descendants(matching: .any)
                        .matching(NSPredicate(format: "identifier BEGINSWITH 'slash-prompt-'"))
                        .firstMatch,
                    within: Wait.sync,
                    "Typing / in the chat composer listed no prompts — does the seed insert the team's prompts?"
                )
                // EXP-1676: web's frame has no keyboard; the menu follows the draft.
                dismissKeyboard(app)
                expect(
                    app.descendants(matching: .any)
                        .matching(NSPredicate(format: "identifier BEGINSWITH 'slash-prompt-'"))
                        .firstMatch,
                    within: Wait.nav,
                    "The / menu closed with the keyboard — it follows the draft"
                )
                snapshot("sg_session-slash-menu", settle: 2)
                clearSlashDraft(app, field: anyElement(app, identified: "agent-composer-field"))
            }
            // Chat → issue → board.
            goBack(app)
            goBack(app)
            settle(1)
        }

        // ── sg_chats · sg_agent-channel · sg_chat-screen · sg_session ──────────
        // EXP-1309: the Chats tab and the screens it opens, LIVE over the
        // seed web/desktop photograph (no specimen to drift). Taken this
        // late on purpose: every shape (issues for the chips, pull requests
        // for the row words) has synced by now, and an agent text parsed
        // before its issues landed would cache without its pills. A detour:
        // it leaves through the Issues tab it came from.
        let chatShots = ["sg_chats", "sg_agent-channel", "sg_chat-screen", "sg_session", "sg_script-card", "sg_work-card"]
        if chatShots.map(ScreenshotShots.isWanted).contains(true) {
            walkChats(app)
            showBoard(app)
            settle(1)
        }

        // ── sg_chat-results: APP-14's chat on its Results tab ──────────
        // results-tab.json, LIVE: from Chats, APP-14's chat (the stack top
        // over APP-15, the seeded PR with a real GitHub diff), then the
        // strip's last tab (icon-only, pinned right). Gate on the Changes row
        // (the PR's files loaded) and a result.
        if ScreenshotShots.isWanted("sg_chat-results") {
            walkChatResults(app)
            showBoard(app)
            settle(1)
        }

        // ── sg_review-diff: APP-14's complete diff, one file viewed ─────
        if ScreenshotShots.isWanted("sg_review-diff") {
            walkReviewDiff(app)
            showBoard(app)
            settle(1)
        }

        // ── sg_session-details: APP-14's chat › … › Session details ────
        // #EXP-2295 (session-screen.json DETAILS): THE session details page,
        // a pushed settings-style page (its device, model, branch, PR and
        // the chat's issues).
        if ScreenshotShots.isWanted("sg_session-details") {
            walkSessionDetails(app)
            showBoard(app)
            settle(1)
        }

        // ── sg_session-synced-tail: FB-9's chat, its device away ───────
        // #EXP-2075 (steer-enet.json SYNCED TAIL): a NOT-live transcript
        // drawing the session's synced messages, a teammate's presses among
        // them.
        if ScreenshotShots.isWanted("sg_session-synced-tail") {
            walkSyncedTail(app)
            showBoard(app)
            settle(1)
        }

        // ── sg_settings-root: THE SETTINGS LIST (#EXP-2549, settings-nav.json
        // `dialog.phone`; More › Settings): the search field, Personal,
        // Devices, Team with its switcher, About.
        showMore(app, "settings", root: "settings-tab")
        expect(
            app.buttons["settings-account-row"],
            within: Wait.nav,
            "The Settings list has no Account row"
        )
        snapshot("sg_settings-root", settle: 2)

        // The list searching "digest" (`dialog.search`) and the Notifications
        // page, captured on demand only (EXP_ADHOC_SETTINGS; no view).
        if ProcessInfo.processInfo.environment["EXP_ADHOC_SETTINGS"] != nil {
            let search = app.textFields["settings-search"].firstMatch
            expect(search, within: Wait.nav, "The Settings list has no search field")
            search.tap()
            search.typeText("digest")
            expect(anyElement(app, identified: "settings-search-results"), within: Wait.nav, "Searching drew no results")
            settle(2)
            let adhoc = "adhoc-settings-search"
            Snapshot.snapshot(adhoc, timeWaitingForIdle: 0)
            // Cleared, then submitted: the keyboard goes with the focus.
            search.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 6) + "\n")
            expect(app.buttons["settings-account-row"], within: Wait.nav, "Clearing the search did not return the list")
        }

        if ProcessInfo.processInfo.environment["EXP_ADHOC_SETTINGS"] != nil {
            app.buttons["settings-notifications-row"].tap()
            expect(anyElement(app, identified: "settings-notifications-page"), within: Wait.nav, "Notifications did not open")
            settle(3)
            let adhoc = "adhoc-settings-notifications"
            Snapshot.snapshot(adhoc, timeWaitingForIdle: 0)
            // #EXP-2549: the email card under the source switches.
            let delivery = anyElement(app, identified: "email-digest")
            scrollUntilVisible(app, delivery, attempts: 4)
            settle(1)
            let email = "adhoc-settings-notifications-email"
            Snapshot.snapshot(email, timeWaitingForIdle: 0)
            goBack(app)
            expect(app.buttons["settings-account-row"], within: Wait.nav, "Did not return to the Settings list")
        }

        // ── sg_getting-started: the block behind Settings' entry (EXP-1270) ─
        // The row shows while the demo team has open steps (the seed never
        // sets up a server), and opens the block in a bottom sheet.
        let gettingStartedEntry = anyElement(app, identified: "getting-started-entry")
        expect(
            gettingStartedEntry,
            within: Wait.sync,
            "Settings has no Getting started row — is every step of the demo team done?"
        )
        gettingStartedEntry.tap()
        let gettingStartedSheet = anyElement(app, identified: "getting-started-sheet")
        expect(
            anyElement(app, identified: "getting-started-completed"),
            within: Wait.nav,
            "The Getting started sheet never drew its rows"
        )
        snapshot("sg_getting-started", settle: 2)
        dismissSheet(app, whileVisible: gettingStartedSheet)
        _ = gettingStartedSheet.waitForNonExistence(timeout: Wait.nav)

        // ── sg_settings-team: team settings ─────────────────────────────────
        // Teams › Acme › … › Settings = THE SETTINGS LIST with Acme in the
        // Team band's switcher (#EXP-2549), scrolled to the team rows; each
        // opens its OWN page: the Boards page lists the seeded board.
        showTeamSettings(app)
        let teamRow = teamSettingsRow(app, "Boards")
        expect(teamRow, within: Wait.nav, "The team's settings have no Boards row")
        scrollUntilVisible(app, teamRow, attempts: 6)
        expect(anyElement(app, identified: "settings-team-switcher"), within: Wait.nav, "The Team band has no switcher")
        snapshot("sg_settings-team", settle: 2)
        // The row can sit under the floating tab bar (a tap there lands on a
        // tab): lift it above the bar first.
        let tabBarTop = app.buttons["tab-chats"].firstMatch.frame.minY
        for _ in 0..<3 where teamRow.frame.maxY > tabBarTop - 8 {
            app.swipeUp()
            settle(1)
        }
        teamRow.tap()
        expect(
            anyElement(app, containing: Self.seededBoardName),
            within: Wait.sync,
            "Team settings never listed the seeded boards"
        )
        // ── sg_settings-boards (#EXP-2767, renames.json): the seeded board's
        // own page (Name, URL, Prefix), opened from its Boards row.
        if ScreenshotShots.isWanted("sg_settings-boards") {
            app.buttons.matching(identifier: "settings-board-row")
                .matching(NSPredicate(format: "label == %@", Self.seededBoardName)).firstMatch.tap()
            expect(anyElement(app, identified: "board-settings-general"), within: Wait.nav, "The board row opened no board page")
            snapshot("sg_settings-boards", settle: 2)
            goBack(app)
            expect(anyElement(app, containing: Self.seededBoardName), within: Wait.nav, "Did not return to the Boards page")
        }
        goBack(app)

        // ── sg_settings-general · -members · -labels · -repositories: the
        // phone's own pages of web's General / Members / Labels /
        // Repositories (settings-nav.json `phone`), each a detour off the
        // Team tab gated on its seeded content (EXP-1558).
        // EXP-1676: from the page's top: the walk left it scrolled, General sat
        // under the glass header (it "exists", so scrollUntilVisible never
        // moved, and the tap landed on the header).
        if ScreenshotShots.isWanted("sg_settings-general") {
            for _ in 0..<2 { app.swipeDown() }
            settle(1)
        }
        for (label, shot, gate) in [
            ("General", "sg_settings-general", "team-settings-identity"),
            ("Members", "sg_settings-members", ScreenshotSeed.demoEmail),
            ("Labels", "sg_settings-labels", "Bug"),
            ("Repositories", "sg_settings-repositories", "acme/mobile-app"),
        ] where ScreenshotShots.isWanted(shot) || (shot == "sg_settings-repositories" && ScreenshotShots.isWanted("sg_repo")) {
            let row = teamSettingsRow(app, label)
            scrollUntilVisible(app, row, attempts: 4)
            expect(row, within: Wait.nav, "The team settings have no \(label) row")
            row.tap()
            expect(anyElement(app, identified: "team-settings-page"), within: Wait.nav, "\(label) opened no settings page")
            let content = label == "General" ? anyElement(app, identified: gate) : anyElement(app, containing: gate)
            expect(content, within: Wait.network, "The \(label) page never showed \"\(gate)\"")
            switch shot {
            case "sg_settings-general": snapshot("sg_settings-general", settle: 2)
            case "sg_settings-members": snapshot("sg_settings-members", settle: 2)
            case "sg_settings-labels": snapshot("sg_settings-labels", settle: 2)
            default:
                if ScreenshotShots.isWanted("sg_settings-repositories") {
                    snapshot("sg_settings-repositories", settle: 2)
                }
                // ── sg_repo (#EXP-1616, repo-page.json): the seeded
                // Exponential repo's page on its default tab (#EXP-2227:
                // Code, the seeded history's root), gated on the painted
                // Code surface; Back returns here.
                if ScreenshotShots.isWanted("sg_repo") {
                    let open = app.buttons.matching(
                        NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "repo-row-open", "acme/engine")
                    ).firstMatch
                    scrollUntilVisible(app, open, attempts: 4)
                    expect(open, within: Wait.nav, "The Repositories page lists no acme/engine row")
                    open.tap()
                    expect(anyElement(app, identified: "repo-page"), within: Wait.nav, "acme/engine opened no repo page")
                    expect(anyElement(app, identified: "repo-code"), within: Wait.sync, "The repo page never showed its Code tab")
                    snapshot("sg_repo", settle: 4)
                    goBack(app)
                    expect(anyElement(app, identified: "team-settings-page"), within: Wait.nav, "Did not return to Repositories")
                }
            }
            goBack(app)
            expect(teamSettingsRow(app, "Boards"), within: Wait.nav, "Did not return to the team settings")
        }

        // ── sg_settings-team-agent: Settings → Agents, one agent's page ─────
        // EXP-1293/1309: the Triage agent (DEMO_AGENT_ID) — its build
        // server, login, daily Schedule row and the server-only instructions
        // (`sessions.getAgent`, so gate on their text). A detour: nothing is
        // edited, Back returns to the team settings.
        // #EXP-1735: on the way, sg_settings-agents = the Agents page's top:
        // the Lead Assistant row naming the seeded lead (the demo user, read
        // through `agents.lead`) over the agents list.
        let wantsAgentsPage = ScreenshotShots.isWanted("sg_settings-agents")
        if ScreenshotShots.isWanted("sg_settings-team-agent") || wantsAgentsPage {
            let agentsRow = teamSettingsRow(app, "Agents")
            // #EXP-2185: the row may sit under the docked tab bar (#EXP-2184):
            // scroll it into the readable band, then tap it there.
            revealAndTap(app, agentsRow, "Team settings › Agents never cleared the tab bar")
            if wantsAgentsPage {
                let lead = anyElement(app, identified: "settings-agents-lead")
                expect(lead, within: Wait.sync, "The Agents page drew no Lead Assistant row")
                let named = app.descendants(matching: .any).matching(
                    NSPredicate(format: "identifier == %@ AND label CONTAINS %@", "settings-agents-lead", Self.leadName)
                ).firstMatch
                let nested = lead.descendants(matching: .any).matching(
                    NSPredicate(format: "label CONTAINS %@", Self.leadName)
                ).firstMatch
                let deadline = Date().addingTimeInterval(Wait.network)
                while !named.exists && !nested.exists && Date() < deadline { settle(1) }
                XCTAssertTrue(named.exists || nested.exists, "The Lead Assistant row never named \(Self.leadName) (agents.lead)")
                snapshot("sg_settings-agents", settle: 2)
            }
        }
        if ScreenshotShots.isWanted("sg_settings-team-agent") {
            let agentRow = app.buttons
                .matching(identifier: "agent-settings-row")
                .matching(NSPredicate(format: "label CONTAINS %@", Self.agentName))
                .firstMatch
            expect(agentRow, within: Wait.sync, "Team settings listed no \(Self.agentName) agent")
            revealAndTap(app, agentRow, "The Triage agent row never cleared the tab bar")
            expect(anyElement(app, identified: "trigger-row"), within: Wait.sync, "\(Self.agentName)'s page drew no Schedule row")
            // The editor mounts only once `sessions.getAgent` answered
            // (a failure draws a retry instead), so it IS the content gate.
            let instructions = anyElement(app, identified: "agent-instructions")
            // #EXP-1847: the Voice section pushed the card below the fold and
            // the List builds a row only once scrolled near: scroll down to
            // it, gate, then back to the page's top for the shot.
            for _ in 0..<6 where !instructions.exists {
                app.swipeUp()
                _ = instructions.waitForExistence(timeout: 1)
            }
            expect(instructions, within: Wait.network, "\(Self.agentName)'s instructions never loaded (sessions.getAgent)")
            for _ in 0..<6 { app.swipeDown() }
            snapshot("sg_settings-team-agent", settle: 2)
            goBack(app)
            expect(agentRow, within: Wait.nav, "Did not return to the Agents page")
            goBack(app)
        } else if wantsAgentsPage {
            goBack(app)
        }

        // ── sg_settings-model-jobs: Settings › Personal › Models (#AOS-4) ───
        if ScreenshotShots.isWanted("sg_settings-model-jobs") {
            showMore(app, "settings", root: "settings-tab")
            let modelsRow = app.buttons["settings-model-jobs-row"]
            scrollUntilVisible(app, modelsRow, attempts: 8)
            expect(modelsRow, within: Wait.sync, "Settings has no Personal › Models row")
            modelsRow.tap()
            expect(
                anyElement(app, identified: "settings-model-jobs"),
                within: Wait.network,
                "The Models page drew no rows (modelJobs.get)"
            )
            snapshot("sg_settings-model-jobs", settle: 2)
            goBack(app)
            expect(modelsRow, within: Wait.nav, "Did not return to Settings")
            showTeamSettings(app)
        }

        // ── sg_settings-assistant: Settings › Personal › Assistant ─────────
        // #EXP-1987: the viewer's OWN Assistant is an account page (the
        // Personal group's `assistant` row after Account, brand mark; the
        // page ensures it): identity, Runs on, Check in, the Voice block. A
        // detour: nothing is edited.
        if ScreenshotShots.isWanted("sg_settings-assistant") || ScreenshotShots.isWanted("sg_settings-assistant-meeting") {
            showMore(app, "settings", root: "settings-tab")
            let assistantRow = app.buttons["assistant-settings-row"]
            scrollUntilVisible(app, assistantRow, attempts: 8)
            expect(assistantRow, within: Wait.sync, "Settings has no Personal › Assistant row")
            assistantRow.tap()
            expect(
                anyElement(app, identified: "agent-check-in-row"),
                within: Wait.network,
                "The Assistant page drew no Check in row (no Assistant synced: does the demo member own a device?)"
            )
            snapshot("sg_settings-assistant", settle: 2)
            // ── sg_settings-assistant-meeting: the same page scrolled to its
            // Meeting mode rows (#NEW-57; web's `scrollToMeetingMode`).
            if ScreenshotShots.isWanted("sg_settings-assistant-meeting") {
                // The page is a List: the row joins the tree only once
                // scrolled near, so scroll first, then gate.
                let autoStop = anyElement(app, identified: "settings-voice-auto-stop")
                for _ in 0..<8 where !(autoStop.exists && autoStop.isHittable) {
                    app.swipeUp()
                    _ = autoStop.waitForExistence(timeout: 1)
                }
                expect(autoStop, within: Wait.network, "The Assistant page drew no Meeting mode Stop after row (voice settings)")
                XCTAssertTrue(autoStop.isHittable, "Stop after never scrolled into view")
                snapshot("sg_settings-assistant-meeting", settle: 2)
            }
            goBack(app)
            expect(assistantRow, within: Wait.nav, "Did not return to Settings")
            showTeamSettings(app)
        }

        // ── sg_settings-prompts · sg_settings-prompt: Settings → Prompts ────
        // NEW-7: the team settings page's Prompts section (the band with New
        // prompt over one row per prompt) scrolled into view, then New prompt
        // (the owner pill): the same page an existing prompt opens, in create
        // mode so the capture needs no seeded id. Nothing is saved.
        if ScreenshotShots.isWanted("sg_settings-prompts") || ScreenshotShots.isWanted("sg_settings-prompt") {
            let promptsRow = teamSettingsRow(app, "Prompts")
            revealAndTap(app, promptsRow, "Team settings › Prompts never cleared the tab bar")
            let newPrompt = anyElement(app, identified: "prompts-new")
            scrollUntilVisible(app, newPrompt, attempts: 10)
            expect(newPrompt, within: Wait.sync, "Team settings drew no Prompts band with New prompt")
            snapshot("sg_settings-prompts", settle: 2)
            newPrompt.tap()
            expect(anyElement(app, identified: "prompt-form"), within: Wait.nav, "New prompt did not open its form")
            snapshot("sg_settings-prompt", settle: 2)
            goBack(app)
            expect(newPrompt, within: Wait.nav, "Did not return to the Prompts page")
            goBack(app)
        }

        // ── sg_settings-skills · sg_settings-skill: Settings → Skills ───────
        // #EXP-1661: the read-only list (skills.json `list`), then the first
        // row's read-only page when the seed has a skill. Nothing is saved.
        if ScreenshotShots.isWanted("sg_settings-skills") || ScreenshotShots.isWanted("sg_settings-skill") {
            let skillsRow = teamSettingsRow(app, "Skills")
            revealAndTap(app, skillsRow, "Team settings › Skills never cleared the tab bar")
            expect(anyElement(app, identified: "settings-skills-page"), within: Wait.sync, "Settings › Skills did not open")
            snapshot("sg_settings-skills", settle: 2)
            let firstSkill = anyElement(app, identified: "settings-skills-row")
            if ScreenshotShots.isWanted("sg_settings-skill"), firstSkill.waitForExistence(timeout: 2) {
                firstSkill.tap()
                expect(anyElement(app, identified: "skill-form"), within: Wait.nav, "A skill row did not open its page")
                snapshot("sg_settings-skill", settle: 2)
                goBack(app)
            }
            goBack(app)
        }

        // ── sg_settings-design-systems · sg_settings-design-system ·
        // sg_design-system-editor (#EXP-2329): THE LIST, the seeded Invoice
        // system's specimen page (its draft over v1), then its editor (the
        // seeded editor chat). Nothing is saved.
        let wantsDesignSystem = ScreenshotShots.isWanted("sg_settings-design-system")
            || ScreenshotShots.isWanted("sg_design-system-editor")
        if ScreenshotShots.isWanted("sg_settings-design-systems") || wantsDesignSystem {
            // #EXP-3001: a page of its own: Teams › Acme › … › Design systems.
            showTeam(app)
            teamButton(app, "team-actions").tap()
            let item = anyElement(app, identified: "sidebar-menu-design-systems")
            expect(item, within: Wait.nav, "The team menu has no Design systems")
            item.tap()
            expect(anyElement(app, identified: "design-systems-list"), within: Wait.sync, "Acme's design systems did not open")
            expect(anyElement(app, containing: "Invoice"), within: Wait.network, "The design systems list never showed Invoice")
            snapshot("sg_settings-design-systems", settle: 2)
            if wantsDesignSystem {
                anyElement(app, containing: "Invoice").tap()
                expect(anyElement(app, identified: "design-system-page"), within: Wait.nav, "Invoice opened no specimen page")
                expect(anyElement(app, identified: "design-system-specimen"), within: Wait.network, "The specimen never painted")
                snapshot("sg_settings-design-system", settle: 3)
                if ScreenshotShots.isWanted("sg_design-system-editor") {
                    anyElement(app, identified: "design-system-edit").tap()
                    expect(anyElement(app, identified: "design-system-editor"), within: Wait.nav, "Edit opened no editor")
                    settle(4)
                    snapshot("sg_design-system-editor", settle: 2)
                    goBack(app)
                }
                goBack(app)
            }
        }

        // ── sg_settings-account: the account / server detail ──────────────────
        // There is no separate profile screen (EXP-311): the signed-in
        // identity, sign out and delete account live on the server row's
        // detail view. The row is titled by the SERVER, with the email below,
        // so match on the email.
        // #EXP-2549: the Settings list's Account row opens it.
        showMore(app, "settings", root: "settings-tab")
        app.buttons["settings-account-row"].tap()
        scrollUntilVisible(app, app.buttons["Sign out"], attempts: 4)
        expect(
            app.buttons["Sign out"],
            within: Wait.nav,
            "Account settings did not open"
        )
        snapshot("sg_settings-account", settle: 2)

        // ── sg_onboarding: the first-run create-or-join wizard ───────────────
        // LAST on purpose: it switches the signed-in identity. EXP-1267: a
        // relaunch signed in as the newcomer (their reused session; the login
        // UI only as the fallback) replaces the old Sign out + login form.
        //
        // The newcomer (`newcomer@exponential.at`) is a member of nothing with
        // a null `onboardingCompletedAt`, so the app opens the wizard. NOTHING
        // is submitted: creating a team or accepting an invite would mutate the
        // seed and burn the invite the desktop/web lanes photograph.
        launchSignedIn(
            app,
            email: ScreenshotSeed.newcomerEmail,
            password: ScreenshotSeed.newcomerPassword
        )
        // The wizard opens on web's choice page: the mark over "Welcome to
        // Exponential" and the two outline buttons (polish round ×4).
        expect(
            app.staticTexts["Welcome to Exponential"],
            within: Wait.sync,
            "The onboarding wizard never appeared for \(ScreenshotSeed.newcomerEmail) — reseed with `bun run seed:screenshots`"
        )
        expect(
            app.buttons["team-setup-create"],
            within: Wait.sync,
            "The team step never rendered its Create a team choice"
        )
        snapshot("sg_onboarding", settle: 2)

        // ── sg_onboarding-create-team: the choice page's Create a team (web's
        // wizard CreateTeamStep), the newcomer's full-screen step card, never
        // the New team sheet. Nothing is typed or submitted; Back returns to
        // the choice page for the join shot.
        if ScreenshotShots.isWanted("sg_onboarding-create-team") {
            app.buttons["team-setup-create"].tap()
            expect(app.staticTexts["Team name"].firstMatch, within: Wait.nav, "Create a team never pushed its form")
            dismissKeyboard(app)
            snapshot("sg_onboarding-create-team", settle: 2)
            app.buttons["Back"].firstMatch.tap()
            expect(app.buttons["team-setup-join"], within: Wait.nav, "Back never returned to the choice page")
        }

        // ── sg_onboarding-join: the choice page's Join a team (web's
        // `openOnboardingJoin`): the invite-link form. Nothing is pasted or
        // submitted; the relaunch below leaves it.
        if ScreenshotShots.isWanted("sg_onboarding-join") {
            app.buttons["team-setup-join"].tap()
            expect(app.staticTexts["Invite link"].firstMatch, within: Wait.nav, "Join a team never pushed its invite-link form")
            dismissKeyboard(app)
            snapshot("sg_onboarding-join", settle: 2)
        }

        // ── sg_invite-accept (#EXP-1632): the newcomer opening the seeded
        // invite link (`screenshots-demo-invite`, the token web and desktop
        // photograph) mid-wizard: the landing card, read and shown, NEVER
        // accepted (Accept would burn the token). The capture hook
        // `-uiTestingOpenInvite` routes the token through the deep-link bus
        // exactly as a tapped `exponential://invite/<token>` would.
        if ScreenshotShots.isWanted("sg_invite-accept") {
            launchSignedIn(
                app,
                email: ScreenshotSeed.newcomerEmail,
                password: ScreenshotSeed.newcomerPassword,
                extraArguments: ["-uiTestingOpenInvite", "screenshots-demo-invite"]
            )
            expect(
                app.buttons["onboarding-advance"],
                within: Wait.sync,
                "The join step never rendered its Join button — reseed with `bun run seed:screenshots`"
            )
            snapshot("sg_invite-accept", settle: 2)
        }

        // ── sg_onboarding-invite / sg_onboarding-devices ─────────────────────
        // The wizard's last two steps (EXP-725) need a RESOLVED team, which
        // the newcomer has not got — creating one would mutate the seed. The
        // starter identity owns one and is still un-onboarded, so ONE
        // relaunch signed in as them (EXP-1267: reused session, the login UI
        // as the fallback) with `-uiTestingOnboardingStep invite` parks the
        // wizard on step 3. NOTHING is submitted here either: no invite is
        // minted, no board is created.
        launchSignedIn(
            app,
            email: ScreenshotSeed.starterEmail,
            password: ScreenshotSeed.starterPassword,
            extraArguments: ["-uiTestingOnboardingStep", "invite"]
        )

        let inviteStep = app.otherElements["onboarding-invite-step"]
        expect(
            inviteStep,
            within: Wait.firstSync,
            "The wizard never parked on its invite step — is -uiTestingOnboardingStep wired?"
        )
        // Gate on the real control, not just the container.
        expect(
            app.buttons["team-setup-copy-link"],
            within: Wait.sync,
            "The people step never rendered its invite link row"
        )
        snapshot("sg_onboarding-invite", settle: 2)

        // #EXP-2185: Skip is disabled while the step is busy and a tap then
        // does nothing: tap the wizard's own Skip once it is enabled, and
        // again while the invite step still stands.
        let skip = app.buttons["team-setup-skip"]
        let devicesStep = anyElement(app, identified: "onboarding-devices-step")
        for _ in 0..<3 where !devicesStep.exists {
            let enabled = XCTNSPredicateExpectation(predicate: NSPredicate(format: "isEnabled == true AND isHittable == true"), object: skip)
            _ = XCTWaiter().wait(for: [enabled], timeout: Wait.nav)
            if skip.exists, skip.isHittable { skip.tap() }
            _ = devicesStep.waitForExistence(timeout: Wait.nav)
        }
        expect(devicesStep, within: Wait.nav, "The wizard never reached its devices step")
        snapshot("sg_onboarding-devices", settle: 2)

        // ── sg_feedback-states: the six feedback kinds (EXP-1275) ────────────
        // A capture-only screen over a signed-out relaunch: every kind drawn
        // by its real primitive in web's six numbered cards (EXP-1554).
        launchSignedOut(app, extraArguments: ["-uiTestingStyleguide", "feedback-states"])
        expect(
            anyElement(app, identified: "feedback-states-screen"),
            within: Wait.launch,
            "The Feedback states screen never opened — is -uiTestingStyleguide wired?"
        )
        snapshot("sg_feedback-states", settle: 2)

        // ── sg_work-card · sg_script-card · sg_comment-call-card: the run
        // chat's cards (EXP-1240/1279/1241) ─────────────────────────────────
        // Capture-only specimens over the real views, one relaunch each. The
        // names stay literal: views.test.ts reads them off the source.
        // EXP-1654: sg_work-card + sg_script-card are the live session
        // walk's (walkChats, in the transcript like web and desktop).
        openChatCards(app, "comment-call-card")
        snapshot("sg_comment-call-card", settle: 2)
        // ── sg_trace · sg_code-block: THE Trace + Queue and THE CodeBlock
        // (EXP-1324), capture-only specimens over the real ExpUI views.
        openChatCards(app, "trace")
        snapshot("sg_trace", settle: 2)
        openChatCards(app, "code-block")
        snapshot("sg_code-block", settle: 2)
        // ── sg_dock-card: THE DockCard primitive (fixtures/dock.json): one
        // card, a banner with its action, the pile, the fan, the sheet frame.
        openChatCards(app, "dock-card")
        snapshot("sg_dock-card", settle: 2)
        // ── sg_plan-card: THE rich plan / question card (EXP-1280,
        // fixtures/plan-card.json): a pending plan with a picture-tile
        // question, a multiple one and the inline surface; an answered
        // question with several picks; an approved plan with feedback.
        openChatCards(app, "plan-card")
        snapshot("sg_plan-card", settle: 2)
        // ── sg_chat-list · sg_phone-tab-bar · sg_phone-board-menu ·
        // sg_phone-page-header · sg_chat-header · sg_chat-transcript ·
        // sg_chat-menus · sg_chat-selection (#EXP-1388) · sg_schedule-picker · sg_mention-pill (session 58cb32df / e4a04d22, chats.json +
        // schedule-picker.json) · sg_voice-call (NEW-69, voice-call.json) ·
        // sg_call-controls (S-3, the round call buttons) · sg_call-pill (EXP-1681) ·
        // sg_device-readiness (EXP-1375) · sg_pr-checks (#EXP-1611) ·
        // sg_ci-run · sg_runner-settings (#EXP-1804) · sg_ci (#EXP-2172) ·
        // sg_repo-runs · sg_repo-ci (#EXP-1617) ·
        // sg_needs-you · sg_results-tab (#FEED-191): the
        // styleguide entries' specimens.
        walkSpecimens(app)
        // ── sg_app-consent (VAPP-120, app-actions.json): the consent card an
        // app raises for an ungranted typed action, with the operation's own
        // words, drawn by the real card over a stand-in surface (the painted
        // surface's rows are not reachable from XCUITest, so no live walk).
        if ScreenshotShots.isWanted("sg_app-consent") {
            openChatCards(app, "app-consent")
            expect(anyElement(app, containing: "Allow this surface to comment on issue APP-15?"), within: Wait.nav, "The app-consent specimen raised no consent card")
            snapshot("sg_app-consent", settle: 2)
        }

        finished = true
    }

    // MARK: - Helpers

    /// #EXP-1381: a team settings row (`team-settings-row`, settings-nav.json)
    /// by its label.
    @MainActor
    private func teamSettingsRow(_ app: XCUIApplication, _ label: String) -> XCUIElement {
        app.buttons
            .matching(identifier: "team-settings-row")
            .matching(NSPredicate(format: "label BEGINSWITH %@", label))
            .firstMatch
    }

    /// The bar's New popup › `item` (Issue, Chat).
    @MainActor
    private func openNewMenu(_ app: XCUIApplication, _ item: String) {
        let new = app.buttons["tab-new"]
        expect(new, within: Wait.sync, "The bar has no New")
        new.tap()
        let row = app.buttons.matching(NSPredicate(format: "identifier == 'new-menu-row' AND label == %@", item)).firstMatch
        expect(row, within: Wait.nav, "The New popup has no \(item)")
        row.tap()
    }

    @MainActor
    private func openNewChat(_ app: XCUIApplication) {
        openNewMenu(app, "Chat")
    }

    /// Teams › Acme › … › Settings.
    @MainActor
    private func showTeamSettings(_ app: XCUIApplication) {
        showTeam(app)
        teamButton(app, "team-actions").tap()
        let item = anyElement(app, identified: "sidebar-menu-settings")
        expect(item, within: Wait.nav, "The team menu has no Settings")
        item.tap()
        expect(anyElement(app, identified: "team-settings"), within: Wait.nav, "The team's settings never opened")
    }

    /// #EXP-2109 (header-actions.json `rows.team`): a team row's own + or
    /// `…` (`team-new-<id>` / `team-actions-<id>`), the team named `name`.
    @MainActor
    private func teamButton(_ app: XCUIApplication, _ prefix: String, _ name: String = "Acme") -> XCUIElement {
        let button = app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH %@ AND label ENDSWITH %@", "\(prefix)-", ": \(name)")
        ).firstMatch
        expect(button, within: Wait.nav, "The \(name) row has no \(prefix)")
        return button
    }

    /// More › Devices (#EXP-2171; the iPad: its sidebar entry).
    @MainActor
    private func openDevices(_ app: XCUIApplication) {
        let sidebar = app.buttons["sidebar-devices"]
        if sidebar.exists, sidebar.isHittable { return sidebar.tap() }
        let cell = shellEntry(app, "tab-more", within: Wait.nav)
        expect(cell, within: 1, "The bar has no More")
        cell.tap()
        let row = moreRow(app, "devices")
        expect(row, within: Wait.nav, "The More menu has no Devices")
        row.tap()
    }

    /// The styleguide entries photographed as capture-only specimens
    /// (`-uiTestingStyleguide <entry>`, signed out): no account, no seed.
    static let specimenEntries = [
        "chat-list", "phone-tab-bar", "phone-page-header", "chat-header", "chat-transcript",
        "chat-menus", "chat-selection", "schedule-picker", "mention-pill", "voice-call",
        "call-controls", "call-pill", "device-readiness",
        "sealed-locked", "plan-page", "pr-row", "pr-checks", "ci-run", "ci", "runner-settings", "device-sandbox", "cloud-device", "cloud-device-page", "device-signed-out", "repo-runs", "repo-ci", "session-row",
        "team-avatar", "device-attention", "share-targets", "share-composer", "composer-add-file",
        "needs-you", "results-tab", "install-approval", "install-waiting", "record-form-field-states", "elicitation-card", "relay-ask",
        "os-live-activity", "os-live-activity-island", "os-notification-actions", "ask-dock", "annotate",
        // #EXP-2696: THE New composer (new-composer.json), its specimen pages.
        "new-composer-issue", "new-composer-assistant", "new-composer-agent", "new-composer-device",
        "new-composer-teams", "new-composer-context", "new-composer-plus",
        // #EXP-2772: the device tab's + with its Design row.
        "new-composer-design",
        // #EXP-2782: the device tab's Account pick open (THE account picker).
        "new-composer-account",
        // Owner 2026-12-21: the Assistant tab's Model pick open (Opus 5.6).
        "new-composer-model",
        // #EXP-2974: the grouped top row, its agent picker's menu open.
        "new-composer-agents",
        // #EXP-2763: an existing chat's composer (no team pick).
        "session-composer",
        // #EXP-2900: the same composer holding 25 attachments.
        "composer-attachments",
    ]

    /// EXP-1635: the entries whose capture-only screen has another name.
    static let specimenScreens = ["share-targets": "share-to", "composer-add-file": "composer-attach-menu"]

    /// A scoped run that wants only specimens (`--views sealed-locked`)
    /// needs none of the seeded walk before them.
    static var specimensOnly: Bool {
        guard let requested = ScreenshotShots.requested, !requested.isEmpty else { return false }
        let specimens = Set(specimenEntries.map { "sg_\($0)" })
        return requested.isSubset(of: specimens)
    }

    @MainActor
    private func walkSpecimens(_ app: XCUIApplication) {
        for entry in Self.specimenEntries {
            guard ScreenshotShots.isWanted("sg_\(entry)") else { continue }
            // A simulator has no camera: the add-file menu forces its row.
            openChatCards(
                app,
                Self.specimenScreens[entry] ?? entry,
                extraArguments: entry == "composer-add-file" ? ["-uiTestingCameraRow"] : []
            )
            switch entry {
            case "chat-list": snapshot("sg_chat-list", settle: 2)
            case "phone-tab-bar": snapshot("sg_phone-tab-bar", settle: 2)
            case "phone-page-header": snapshot("sg_phone-page-header", settle: 2)
            case "chat-header": snapshot("sg_chat-header", settle: 2)
            case "chat-transcript": snapshot("sg_chat-transcript", settle: 2)
            case "chat-menus": snapshot("sg_chat-menus", settle: 2)
            case "chat-selection": snapshot("sg_chat-selection", settle: 2)
            case "mention-pill": snapshot("sg_mention-pill", settle: 2)
            case "ask-dock":
                // THE decision card (fixtures/decision-card.json): a plan's
                // second page, Review, a question, the folded pile; slow
                // drags (no fling) bring the question card up (#EXP-2326:
                // its whole prompt wraps in the header). The drags run in
                // the page's left padding, outside the cards' own scrolls.
                let question = app.staticTexts["A question"]
                expect(question, within: Wait.nav, "The ask-dock specimen drew no question card")
                for _ in 0..<3 {
                    let lift = min(question.frame.minY - app.windows.firstMatch.frame.minY - 120, 600)
                    guard lift > 8 else { break }
                    let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.015, dy: 0.85))
                    from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: -lift)), withVelocity: .slow, thenHoldForDuration: 0.4)
                }
                snapshot("sg_ask-dock", settle: 2)
            case "voice-call":
                // FEED-272: the shot shows the last frame, the call's "Chat
                // tab" (the tabs and the docked row over the chat): slow
                // drags without momentum bring its caption near the bottom.
                let caption = app.staticTexts["Chat tab"]
                expect(caption, within: Wait.nav, "The voice-call specimens drew no Chat tab frame")
                let captionBottom = app.frame.height - 48
                for _ in 0..<16 where caption.frame.maxY > captionBottom + 4 {
                    let step = min(caption.frame.maxY - captionBottom, app.frame.height * 0.6)
                    let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.85))
                    from.press(
                        forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: -step)),
                        withVelocity: .slow, thenHoldForDuration: 0.3
                    )
                }
                snapshot("sg_voice-call", settle: 2)
            case "call-controls": snapshot("sg_call-controls", settle: 2)
            case "call-pill": snapshot("sg_call-pill", settle: 2)
            case "device-readiness": snapshot("sg_device-readiness", settle: 2)
            case "sealed-locked": snapshot("sg_sealed-locked", settle: 2)
            case "record-form-field-states": snapshot("sg_record-form-field-states", settle: 2)
            case "plan-page": snapshot("sg_plan-page", settle: 2)
            // #EXP-2740: THE viewer in annotate mode (annotation.json `specimen`).
            case "annotate":
                _ = anyElement(app, identified: "annotate-toolbar").waitForExistence(timeout: 8)
                snapshot("sg_annotate", settle: 2)
            // #NEW-146: THE elicitation card (elicitation-card.json specimen).
            case "elicitation-card": snapshot("sg_elicitation-card", settle: 2)
            // #EXP-2741: a child's forwarded plan = THE card in the parent chat.
            case "relay-ask": snapshot("sg_relay-ask", settle: 2)
            // #FEED-191: THE entry row + THE list, THE Results tab body.
            case "needs-you": snapshot("sg_needs-you", settle: 2)
            case "results-tab": snapshot("sg_results-tab", settle: 2)
            // #EXP-1950: the approval rows + the waiting state (install-trust.json).
            case "install-approval": snapshot("sg_install-approval", settle: 2)
            case "install-waiting": snapshot("sg_install-waiting", settle: 2)
            case "pr-row": snapshot("sg_pr-row", settle: 2)
            // Session 20b7fdc2: THE session row (web's `session-row` island).
            case "session-row": snapshot("sg_session-row", settle: 2)
            // #EXP-1611: the four Merge pills + the open Checks submenu.
            case "pr-checks": snapshot("sg_pr-checks", settle: 2)
            // #EXP-1804: the CI run page + the CI runner section (fixtures'
            // `specimen`s).
            case "ci-run": snapshot("sg_ci-run", settle: 2)
            // #EXP-2172: the CI page, #EXP-2247 its Overview tab (ci-page.json `scenario`).
            case "ci": snapshot("sg_ci", settle: 2)
            case "runner-settings": snapshot("sg_runner-settings", settle: 2)
            // #EXP-2231: the sandbox for shared devices (device-sandbox.json).
            case "device-sandbox": snapshot("sg_device-sandbox", settle: 2)
            // #EXP-2369: the cloud device's create card, progress and page (cloud-device.json).
            case "cloud-device": snapshot("sg_cloud-device", settle: 2)
            case "cloud-device-page": snapshot("sg_cloud-device-page", settle: 2)
            // #EXP-2873: a signed-out device (devices-list.json `signedOut`).
            case "device-signed-out": snapshot("sg_device-signed-out", settle: 2)
            // #EXP-2169: the repo page's Runs tab (ci-page.json `scenario`,
            // acme/engine) + #EXP-1617 the CI section of a GitHub repo.
            case "repo-runs": snapshot("sg_repo-runs", settle: 2)
            case "repo-ci": snapshot("sg_repo-ci", settle: 2)
            // #EXP-1645 / #EXP-1643: the specimens of states no seed draws.
            case "team-avatar": snapshot("sg_team-avatar", settle: 2)
            case "device-attention": snapshot("sg_device-attention", settle: 2)
            // EXP-1635: the share flow's two steps + the + menu's sub-choice.
            case "share-targets": snapshot("sg_share-targets", settle: 2)
            case "share-composer": snapshot("sg_share-composer", settle: 2)
            case "composer-add-file": snapshot("sg_composer-add-file", settle: 2)
            // #EXP-1639 / #EXP-1641: the OS-drawn surfaces (the Lock Screen
            // card, the Dynamic Island, the expanded notification's actions).
            case "os-live-activity": snapshot("sg_os-live-activity", settle: 2)
            case "os-live-activity-island": snapshot("sg_os-live-activity-island", settle: 2)
            case "os-notification-actions": snapshot("sg_os-notification-actions", settle: 2)
            case _ where entry.hasPrefix("new-composer-"): snapshotNewComposer(app, entry)
            case "session-composer":
                // #EXP-2782: a running chat draws no row under its box.
                expect(anyElement(app, identified: "session-composer-field"), within: Wait.nav, "The session-composer specimen drew no composer")
                snapshot("sg_session-composer", settle: 2)
            case "composer-attachments":
                expect(anyElement(app, identified: "session-composer-field"), within: Wait.nav, "The composer-attachments specimen drew no composer")
                snapshot("sg_composer-attachments", settle: 2)
            default: snapshot("sg_schedule-picker", settle: 2)
            }
        }
    }

    /// #EXP-2696 plan v4: close the phone's New composer: a chat tab's sheet
    /// by its dimmed page (the scrim), the Issue tab's page by Back.
    @MainActor
    private func closeNewComposer(_ app: XCUIApplication) {
        if app.keyboards.firstMatch.exists { dismissKeyboard(app) }
        let scrim = anyElement(app, identified: "new-composer-close")
        if scrim.waitForExistence(timeout: Wait.nav) {
            // Above the sheet, below the status bar (a tap there scrolls to top).
            app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.25)).tap()
            _ = scrim.waitForNonExistence(timeout: Wait.nav)
        } else {
            goBack(app)
        }
    }

    /// #EXP-2696: `···` › Discard draft (it closes the composer), then New › Chat
    /// again, so the home shot shows the empty composer.
    @MainActor
    private func discardNewComposerDraft(_ app: XCUIApplication) {
        let more = anyElement(app, identified: "new-composer-more")
        guard more.waitForExistence(timeout: Wait.nav) else { return }
        more.tap()
        let discard = app.buttons["Discard draft"].firstMatch
        guard discard.waitForExistence(timeout: Wait.nav) else { return }
        discard.tap()
        settle(1)
        openNewChat(app)
        expect(anyElement(app, identified: "new-composer"), within: Wait.sync, "New › Chat opened no composer after the discard")
    }

    /// #EXP-2696: the New composer's specimen pages; `teams` waits for the
    /// team filter's sheet, `context` for the + menu's Context page.
    @MainActor
    private func snapshotNewComposer(_ app: XCUIApplication, _ entry: String) {
        expect(anyElement(app, identified: "new-composer"), within: Wait.nav, "The \(entry) specimen drew no New composer")
        switch entry {
        case "new-composer-issue": snapshot("sg_new-composer-issue", settle: 2)
        case "new-composer-assistant": snapshot("sg_new-composer-assistant", settle: 2)
        case "new-composer-agent": snapshot("sg_new-composer-agent", settle: 2)
        case "new-composer-device": snapshot("sg_new-composer-device", settle: 2)
        case "new-composer-teams":
            // The genUI Select's sheet lifts over the window on mount.
            snapshot("sg_new-composer-teams", settle: 3)
        case "new-composer-plus":
            // #EXP-2763: the + sheet at its root, the Team row first
            // (#EXP-2782: on the device tab; an agent tab has none).
            expect(anyElement(app, identified: "composer-menu-team"), within: Wait.nav, "The + menu drew no Team row")
            snapshot("sg_new-composer-plus", settle: 2)
        case "new-composer-design":
            // #EXP-2772: the + on the device tab, `Design` · Acme ›.
            expect(
                anyElement(app, identified: "agent-composer-menu-design-system"), within: Wait.nav,
                "The + menu drew no Design row"
            )
            snapshot("sg_new-composer-design", settle: 2)
        case "new-composer-model":
            // THE genUI Select's sheet: Fable, Opus, Haiku; no Sonnet.
            expect(app.staticTexts["Haiku"].firstMatch, within: Wait.nav, "The model pick never opened")
            snapshot("sg_new-composer-model", settle: 3)
        case "new-composer-agents":
            // THE genUI Select's sheet over the grouped row: every agent.
            expect(anyElement(app, identified: "new-composer-devices"), within: Wait.nav, "The grouped row drew no device picker")
            expect(app.staticTexts["Bug hunter"].firstMatch, within: Wait.nav, "The agent picker never opened")
            snapshot("sg_new-composer-agents", settle: 3)
        case "new-composer-account":
            // #EXP-2782: THE account picker's sheet, every login over its bars.
            expect(app.staticTexts["ops@acme.dev"].firstMatch, within: Wait.nav, "The account picker never opened")
            snapshot("sg_new-composer-account", settle: 3)
        default:
            expect(anyElement(app, identified: "new-composer-context-picker"), within: Wait.nav, "The Context page never opened")
            snapshot("sg_new-composer-context", settle: 2)
        }
    }

    /// EXP-1259: relaunch signed out onto one chat cards specimen.
    @MainActor
    private func openChatCards(_ app: XCUIApplication, _ card: String, extraArguments: [String] = []) {
        launchSignedOut(app, extraArguments: ["-uiTestingStyleguide", card] + extraArguments)
        expect(
            anyElement(app, identified: "chat-cards-screen"),
            within: Wait.launch,
            "The \(card) screen never opened — is -uiTestingStyleguide wired?"
        )
    }

    /// The rich demo apps' shots (`demo-sample-apps.ts`, walkRichApps).
    private static let richAppShots = [
        "sg_app-record-table", "sg_app-record-form", "sg_app-calendar", "sg_app-timeline", "sg_app-catalog", "sg_app-connect",
        "sg_app-settings-links", "sg_app-settings-automations", "sg_app-events",
        "sg_app-publish", "sg_app-versions-sweep", "sg_app-version-preview",
        "sg_app-csv-import", "sg_app-record-history", "sg_app-record-undo",
    ]

    /// From the team page, back to it: CRM's RecordTable + RecordForm, Leave
    /// planner's Calendar + Timeline, Ops desk's Connect banner + Settings,
    /// Team dashboard's Publish + sweep + version preview (Publish is never
    /// pressed: it would supersede the seeded sweep), then CRM's Data tab:
    /// the CSV import (cancelled), a record's History, and LAST a delete's
    /// Undo toast, whose Undo brings the record back. The surface's own
    /// controls carry no test ids, only their labels.
    @MainActor
    private func walkRichApps(_ app: XCUIApplication) {
        let wanted = { (names: [String]) in names.map(ScreenshotShots.isWanted).contains(true) }

        if wanted(["sg_app-record-table", "sg_app-record-form"]) {
            openAppRun(app, slug: "crm")
            openAppScreen(app, "contacts")
            expect(app.staticTexts["Ada Novak"], within: Wait.sync, "CRM Contacts drew no seeded contact")
            snapshot("sg_app-record-table", settle: 2)
            if ScreenshotShots.isWanted("sg_app-record-form") {
                let add = app.buttons["Add"].firstMatch
                expect(add, within: Wait.nav, "CRM Contacts has no Add")
                add.tap()
                let save = app.buttons["Save"].firstMatch
                expect(save, within: Wait.nav, "Add opened no record form")
                snapshot("sg_app-record-form", settle: 2)
                app.buttons["Cancel"].firstMatch.tap()
                _ = save.waitForNonExistence(timeout: Wait.nav)
            }
            goBack(app)
            settle(1)
        }

        if wanted(["sg_app-calendar", "sg_app-timeline"]) {
            openAppRun(app, slug: "leave-planner")
            // The Page's subtitle: the shown month (the seed moves the sample's leave into it).
            let month = DateFormatter()
            month.locale = Locale(identifier: "en_US")
            month.dateFormat = "MMMM yyyy"
            expect(anyElement(app, containing: month.string(from: Date())), within: Wait.sync, "Leave planner drew no Calendar")
            // #EXP-2425: the seed leaves every month's 7th free: select it so the
            // agenda pictures an empty day ("Nothing on this day"), not today. The
            // painted grid has no accessibility children, so the tap is placed on
            // it: 7 Monday-first columns under the subtitle, 50 pt rows.
            let header = anyElement(app, containing: month.string(from: Date())).frame
            var calendar = Calendar(identifier: .gregorian)
            calendar.firstWeekday = 2
            if let first = calendar.date(from: calendar.dateComponents([.year, .month], from: Date())) {
                let cell = (calendar.component(.weekday, from: first) + 5) % 7 + 6
                let column = (header.width - 8) / 7
                app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(
                    dx: header.minX + 4 + column * (CGFloat(cell % 7) + 0.5),
                    dy: header.maxY + 117 + 50 * CGFloat(cell / 7)
                )).tap()
            }
            snapshot("sg_app-calendar", settle: 2)
            if ScreenshotShots.isWanted("sg_app-timeline") {
                openAppScreen(app, "timeline")
                expect(app.staticTexts["Who is out"], within: Wait.sync, "Leave planner drew no Timeline")
                snapshot("sg_app-timeline", settle: 2)
            }
            goBack(app)
            settle(1)
        }

        // #VAPP-316: the Invoices sample's bundled catalog in its own theme.
        if wanted(["sg_app-catalog"]) {
            openAppRun(app, slug: "invoices")
            expect(anyElement(app, containing: "2026-0042"), within: Wait.sync, "Invoices drew no InvoicePaper")
            snapshot("sg_app-catalog", settle: 2)
            goBack(app)
            settle(1)
        }

        if wanted(["sg_app-connect", "sg_app-settings-links", "sg_app-settings-automations", "sg_app-events"]) {
            openAppRun(app, slug: "ops-desk")
            expect(anyElement(app, identified: "exponential-ui-upstream-connect"), within: Wait.network, "Ops desk raised no Connect banner")
            snapshot("sg_app-connect", settle: 2)
            if wanted(["sg_app-settings-links", "sg_app-settings-automations", "sg_app-events"]) {
                let runMenu = anyElement(app, identified: "app-run-menu")
                expect(runMenu, within: Wait.nav, "Ops desk's run view has no … menu")
                runMenu.tap()
                let editItem = anyElement(app, identified: "app-menu-edit")
                expect(editItem, within: Wait.nav, "Ops desk's menu has no Edit app")
                editItem.tap()
                // #EXP-1850: the Events tab = the agent's triggers (webhook,
                // schedule, record), Webhooks and Recent runs.
                if ScreenshotShots.isWanted("sg_app-events") {
                    let eventsTab = anyElement(app, identified: "session-tabs-events")
                    expect(eventsTab, within: Wait.sync, "Ops desk's editor has no Events segment")
                    eventsTab.tap()
                    expect(anyElement(app, identified: "app-events"), within: Wait.sync, "Ops desk's Events tab never drew")
                    expect(anyElement(app, identified: "app-event-run"), within: Wait.network, "Ops desk's Events tab drew no runs")
                    expect(anyElement(app, identified: "app-settings-webhooks"), within: Wait.network, "Ops desk's Events tab drew no Webhooks")
                    snapshot("sg_app-events", settle: 2)
                }
                // #FEED-239: App settings = THE `…`'s entry (an opened item).
                let menu = anyElement(app, identified: "session-menu")
                expect(menu, within: Wait.sync, "Ops desk's editor has no … menu")
                menu.tap()
                let settingsItem = anyElement(app, identified: "app-menu-settings")
                expect(settingsItem, within: Wait.nav, "Ops desk's … menu has no App settings")
                settingsItem.tap()
                let sheet = anyElement(app, identified: "app-editor-settings")
                expect(sheet, within: Wait.sync, "Ops desk's Settings page never opened")
                expect(anyElement(app, identified: "app-settings-share-links"), within: Wait.network, "Ops desk's Settings drew no Public links")
                snapshot("sg_app-settings-links", settle: 2)
                if ScreenshotShots.isWanted("sg_app-settings-automations") {
                    // Inside the page's scroller, down to its last groups.
                    let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.9))
                    from.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)))
                    // #EXP-1850: Automations are gone, Webhooks moved to Events.
                    expect(anyElement(app, identified: "app-settings-mcp-tools"), within: Wait.nav, "Ops desk's Settings drew no MCP tools")
                    snapshot("sg_app-settings-automations", settle: 2)
                }
                goBack(app)
                settle(1)
                goBack(app)
                settle(1)
            }
            goBack(app)
            settle(1)
        }

        if wanted(["sg_app-publish", "sg_app-versions-sweep", "sg_app-version-preview"]) {
            openAppEditor(app, slug: "team-dashboard")
            let menu = anyElement(app, identified: "session-menu")
            expect(menu, within: Wait.sync, "Team dashboard's editor has no … menu")
            menu.tap()
            let publish = anyElement(app, identified: "app-editor-publish")
            expect(publish, within: Wait.nav, "Team dashboard's menu has no Publish: is its head ahead of the published version?")
            snapshot("sg_app-publish", settle: 2)
            // #EXP-1732: Versions is a tab (the menu keeps Publish, Export, Delete).
            dismissSheet(app, whileVisible: publish)
            settle(1)
            let versionsTab = anyElement(app, identified: "session-tabs-versions")
            expect(versionsTab, within: Wait.nav, "Team dashboard's editor has no Versions tab")
            versionsTab.tap()
            let versions = anyElement(app, identified: "app-editor-versions")
            expect(versions, within: Wait.sync, "Team dashboard's Versions never opened")
            expect(anyElement(app, containing: "Migrating records"), within: Wait.sync, "Versions drew no sweep line: reseed (a Publish supersedes it)")
            snapshot("sg_app-versions-sweep", settle: 2)
            if ScreenshotShots.isWanted("sg_app-version-preview") {
                let preview = anyElement(app, identified: "app-version-preview")
                expect(preview, within: Wait.nav, "Versions has no Preview row")
                preview.tap()
                expect(anyElement(app, identified: "app-editor-viewing"), within: Wait.sync, "Preview opened no viewing banner")
                snapshot("sg_app-version-preview", settle: 3)
            }
            goBack(app)
            settle(1)
        }

        if wanted(["sg_app-csv-import", "sg_app-record-history", "sg_app-record-undo"]) {
            openAppEditor(app, slug: "crm")
            let dataTab = anyElement(app, identified: "session-tabs-data")
            expect(dataTab, within: Wait.sync, "CRM's editor has no Data tab")
            dataTab.tap()
            expect(anyElement(app, identified: "app-data-row"), within: Wait.sync, "CRM's Data tab drew no record")
            if ScreenshotShots.isWanted("sg_app-csv-import") {
                let importButton = anyElement(app, identified: "app-data-import")
                expect(importButton, within: Wait.nav, "The Data tab has no Import…")
                importButton.tap()
                let field = anyElement(app, identified: "app-csv-text")
                expect(field, within: Wait.nav, "Import… opened no CSV field")
                focus(field)
                field.typeText("name,stage,domain\nInitech,lead,initech.example\nUmbrella,active,umbrella.example\nHooli,nosuch,hooli.example")
                dismissKeyboard(app)
                expect(anyElement(app, identified: "app-csv-preview"), within: Wait.nav, "The pasted CSV drew no preview")
                snapshot("sg_app-csv-import", settle: 2)
                anyElement(app, identified: "app-csv-cancel").tap()
                _ = field.waitForNonExistence(timeout: Wait.nav)
            }
            let rowMenus = app.buttons.matching(identifier: "app-data-row-menu")
            if ScreenshotShots.isWanted("sg_app-record-history") {
                rowMenus.firstMatch.tap()
                let edit = anyElement(app, identified: "app-data-menu-edit")
                expect(edit, within: Wait.nav, "A Data row's menu has no Edit")
                edit.tap()
                expect(anyElement(app, identified: "app-data-history-row"), within: Wait.sync, "The record form drew no History row")
                snapshot("sg_app-record-history", settle: 2)
                let cancel = anyElement(app, identified: "app-data-cancel")
                cancel.tap()
                _ = cancel.waitForNonExistence(timeout: Wait.nav)
            }
            if ScreenshotShots.isWanted("sg_app-record-undo") {
                let rows = rowMenus.count
                rowMenus.element(boundBy: rows - 1).tap()
                let delete = anyElement(app, identified: "app-data-menu-delete")
                expect(delete, within: Wait.nav, "A Data row's menu has no Delete")
                delete.tap()
                let confirm = anyElement(app, identified: "glass-alert-app-data-delete-confirm")
                expect(confirm, within: Wait.nav, "Delete raised no confirm prompt")
                confirm.tap()
                let undo = app.buttons["Undo"].firstMatch
                expect(undo, within: Wait.nav, "The delete raised no Undo toast")
                snapshot("sg_app-record-undo", settle: 1)
                undo.tap()
                let restored = NSPredicate(format: "count == %d", rows)
                let back = expectation(for: restored, evaluatedWith: rowMenus)
                if XCTWaiter().wait(for: [back], timeout: Wait.sync) != .completed {
                    XCTFail("Undo did not bring the deleted record back: \(rowMenus.count) rows of \(rows)")
                }
            }
            goBack(app)
            settle(1)
        }
    }

    /// An Apps list row's tap: the app's run view.
    @MainActor
    private func openAppRun(_ app: XCUIApplication, slug: String) {
        returnToTeam(app)
        let name = ["crm": "CRM", "leave-planner": "Leave planner", "ops-desk": "Ops desk", "team-dashboard": "Team dashboard", "invoices": "Invoices"][slug] ?? slug
        let row = treeRow(app, "app", name)
        expect(row, within: Wait.sync, "The team page has no \(slug) row: reseed with `bun run seed:screenshots`")
        row.tap()
        expect(anyElement(app, identified: "app-run"), within: Wait.sync, "The \(slug) row opened no run view")
    }

    /// Back to the team page from whatever is pushed over it.
    @MainActor
    private func returnToTeam(_ app: XCUIApplication) {
        for _ in 0..<3 where !anyElement(app, identified: "teams-page").waitForExistence(timeout: 2) {
            goBack(app)
        }
    }

    /// An app's run view › … › Edit app: the app's editor.
    @MainActor
    private func openAppEditor(_ app: XCUIApplication, slug: String) {
        openAppRun(app, slug: slug)
        let menu = anyElement(app, identified: "app-run-menu")
        expect(menu, within: Wait.sync, "The \(slug) run view has no … menu")
        menu.tap()
        let edit = anyElement(app, identified: "app-menu-edit")
        expect(edit, within: Wait.nav, "The \(slug) run view's menu has no Edit app")
        edit.tap()
        expect(anyElement(app, identified: "session-tabs"), within: Wait.sync, "The \(slug) editor drew no tabs")
    }

    /// The run view's tab bar (`previewScreens`): one screen.
    @MainActor
    private func openAppScreen(_ app: XCUIApplication, _ screen: String) {
        let tab = anyElement(app, identified: "app-editor-preview-screens-\(screen)")
        expect(tab, within: Wait.sync, "The run view has no \(screen) screen")
        tab.tap()
    }

    /// VAPP-110: the team page (#EXP-2109) → VAPP-242: the app's row RUNS it (sg_app-run, gated on
    /// the run view) → its … › Edit app → the editor → the Preview tab (VAPP-122: the app
    /// rendered through the host over its records, gated on the preview
    /// frame) → VAPP-178: the Data tab (the records list) → back on the
    /// Chat segment (#EXP-1650: web-mobile opens the menu sheets over Chat)
    /// → VAPP-177: the header's … → Versions, then … → Settings (each a
    /// sheet, dismissed) → … → Export (VAPP-121) → back to the run view → back
    /// to the team page.
    @MainActor
    private func walkApps(_ app: XCUIApplication) {
        showTeam(app)
        if ScreenshotShots.isWanted("sg_app-import") {
            walkAppImport(app)
        }
        if ScreenshotShots.isWanted("sg_app-draft") {
            walkAppDraft(app)
        }
        guard ["sg_app-run", "sg_app", "sg_app-versions", "sg_app-settings", "sg_app-data", "sg_app-export"].map(ScreenshotShots.isWanted).contains(true) else { return }
        let appRow = treeRow(app, "app", Self.appName)
        expect(appRow, within: Wait.sync, "The team page has no \(Self.appName) row — reseed with `bun run seed:screenshots`")
        appRow.tap()
        expect(anyElement(app, identified: "app-run"), within: Wait.sync, "The \(Self.appName) row opened no run view")
        if ScreenshotShots.isWanted("sg_app-run") {
            snapshot("sg_app-run", settle: 3)
        }
        guard ["sg_app", "sg_app-versions", "sg_app-settings", "sg_app-data", "sg_app-export"].map(ScreenshotShots.isWanted).contains(true) else {
            goBack(app)
            settle(1)
            return
        }
        let runMenu = anyElement(app, identified: "app-run-menu")
        expect(runMenu, within: Wait.nav, "The run view has no … menu")
        runMenu.tap()
        let editItem = anyElement(app, identified: "app-menu-edit")
        expect(editItem, within: Wait.nav, "The run view's menu has no Edit app")
        editItem.tap()
        expect(anyElement(app, identified: "session-tabs"), within: Wait.sync, "The editor drew no session tabs")
        if ScreenshotShots.isWanted("sg_app") {
            let previewTab = anyElement(app, identified: "session-tabs-preview")
            expect(previewTab, within: Wait.nav, "The editor's control has no Preview segment")
            previewTab.tap()
            expect(
                anyElement(app, identified: "app-editor-preview"),
                within: Wait.sync,
                "The \(Self.appName) editor never drew its preview"
            )
            snapshot("sg_app", settle: 3)
        }
        if ScreenshotShots.isWanted("sg_app-data") {
            // VAPP-178 (app-records.json `dataTab`, PHONES): the Data
            // segment = the kind picker + Add record over the seeded
            // records' grouped list.
            let dataTab = anyElement(app, identified: "session-tabs-data")
            expect(dataTab, within: Wait.nav, "The editor's control has no Data segment")
            dataTab.tap()
            expect(
                anyElement(app, identified: "app-data-kind"),
                within: Wait.sync,
                "The \(Self.appName) Data tab drew no kind picker (the head package declares no records?)"
            )
            expect(
                anyElement(app, identified: "app-data-row"),
                within: Wait.sync,
                "The \(Self.appName) Data tab listed no record — reseed with `bun run seed:screenshots`"
            )
            snapshot("sg_app-data", settle: 2)
        }
        // #EXP-1650: the menu sheet opens over the Chat segment (web-mobile).
        if ["sg_app-settings", "sg_app-export"].map(ScreenshotShots.isWanted).contains(true) {
            let chatTab = anyElement(app, identified: "session-tabs-chat")
            expect(chatTab, within: Wait.nav, "The editor's control has no Chat segment")
            chatTab.tap()
            settle(1)
        }
        if ScreenshotShots.isWanted("sg_app-versions") {
            // #EXP-1732: Versions = a tab of THE session screen.
            let versionsTab = anyElement(app, identified: "session-tabs-versions")
            expect(versionsTab, within: Wait.nav, "The editor has no Versions tab")
            versionsTab.tap()
            expect(anyElement(app, identified: "app-editor-versions"), within: Wait.sync, "The Versions tab drew no list")
            snapshot("sg_app-versions", settle: 2)
            let chatTab = anyElement(app, identified: "session-tabs-chat")
            if chatTab.exists { chatTab.tap() }
            settle(1)
        }
        if ScreenshotShots.isWanted("sg_app-settings") {
            walkAppSettings(app)
        }
        if ScreenshotShots.isWanted("sg_app-export") {
            walkAppExport(app)
        }
        // The editor back to the run view, the run view back to the list.
        goBack(app)
        settle(1)
        goBack(app)
        settle(1)
    }

    /// #FEED-239 (session-screen.json `menuCases`): the editor header's `…`
    /// (`session-menu`) › App settings → the app's settings page (an opened
    /// item, gated on its container) → `sg_app-settings` → back; ends on the
    /// editor.
    @MainActor
    private func walkAppSettings(_ app: XCUIApplication) {
        let menu = anyElement(app, identified: "session-menu")
        expect(menu, within: Wait.nav, "The \(Self.appName) editor has no … menu")
        menu.tap()
        let settingsItem = anyElement(app, identified: "app-menu-settings")
        expect(settingsItem, within: Wait.nav, "The editor's … menu has no App settings")
        settingsItem.tap()
        let container = anyElement(app, identified: "app-editor-settings")
        expect(container, within: Wait.sync, "App settings opened no app-editor-settings page")
        snapshot("sg_app-settings", settle: 2)
        goBack(app)
        settle(1)
    }

    /// VAPP-121 (app-export.json `capture`): the editor header's `…` →
    /// Export → Include records ON → sg_app-export → dismissed; ends on the
    /// editor (#EXP-1650: over the Chat segment, like web-mobile).
    @MainActor
    private func walkAppExport(_ app: XCUIApplication) {
        let menu = anyElement(app, identified: "session-menu")
        expect(menu, within: Wait.nav, "The \(Self.appName) editor has no … menu")
        menu.tap()
        let exportItem = anyElement(app, identified: "app-menu-export")
        expect(exportItem, within: Wait.nav, "The editor's … menu has no Export (the app has no version?)")
        exportItem.tap()
        let dialog = anyElement(app, identified: "app-export-dialog")
        expect(dialog, within: Wait.nav, "Export opened no sheet")
        let records = anyElement(app, identified: "app-export-records")
        expect(records, within: Wait.sync, "The Export sheet has no Include records row — reseed with `bun run seed:screenshots`")
        for _ in 0..<3 where (records.value as? String) != "On" {
            records.tap()
            usleep(400_000)
        }
        snapshot("sg_app-export", settle: 2)
        dismissSheet(app, whileVisible: app.staticTexts["Export \(Self.appName)"])
        settle(1)
    }

    /// VAPP-176 (apps.json NEW APP): Apps list → the seeded Release checklist
    /// row's … › Edit app (VAPP-242; a draft: no version, no editor session) → its editor on the Chat
    /// tab: the Draft badge, `What should this app do?` with the starter
    /// pills, the composer → sg_app-draft → back to the Apps list.
    @MainActor
    private func walkAppDraft(_ app: XCUIApplication) {
        let row = treeRow(app, "app", Self.draftAppName)
        expect(row, within: Wait.sync, "The team page has no \(Self.draftAppName) row — reseed with `bun run seed:screenshots`")
        row.tap()
        let menu = anyElement(app, identified: "app-run-menu")
        expect(menu, within: Wait.sync, "The draft's run view has no … menu")
        menu.tap()
        let editItem = anyElement(app, identified: "app-menu-edit")
        expect(editItem, within: Wait.nav, "The row's menu has no Edit app")
        editItem.tap()
        expect(
            anyElement(app, identified: "app-editor-starter"),
            within: Wait.sync,
            "The \(Self.draftAppName) draft's editor drew no starter pills (has it a version or an editor session?)"
        )
        // EXP-1558: the composer takes focus on open; the other clients
        // photograph the page without a keyboard.
        dismissKeyboard(app)
        snapshot("sg_app-draft", settle: 2)
        goBack(app)
        settle(1)
        goBack(app)
        settle(1)
    }

    /// VAPP-121 + VAPP-242: Apps list → the band's New app pill → THE NEW
    /// MENU's Import… → the capture
    /// text typed → the server's `Package is required` row → sg_app-import
    /// → dismissed.
    @MainActor
    private func walkAppImport(_ app: XCUIApplication) {
        // #EXP-2109: the team row's + = THE new menu, its App = THE NEW MENU.
        teamButton(app, "team-new").tap()
        let item = anyElement(app, identified: "sidebar-new-app")
        expect(item, within: Wait.nav, "The team's new menu has no App")
        item.tap()
        let importItem = anyElement(app, identified: "apps-import")
        expect(importItem, within: Wait.nav, "THE NEW MENU has no Import…")
        importItem.tap()
        let field = anyElement(app, identified: "app-import-text")
        expect(field, within: Wait.nav, "The import step has no text field")
        focus(field)
        field.typeText(#"{"format":"exponential-app/1","app":{"name":"Todos"}}"#)
        expect(
            anyElement(app, containing: "Package is required"),
            within: Wait.network,
            "The import step never listed the server's /package issue"
        )
        dismissKeyboard(app)
        snapshot("sg_app-import", settle: 2)
        dismissSheet(app, whileVisible: app.staticTexts["Import an app"])
        settle(1)
    }

    /// #EXP-2075: Chats → FB-9's chat (DEMO_AWAY_SESSION_ID, on the seeded
    /// build server, which is offline): its Chat tab draws the synced tail,
    /// gated on the teammate's press marker; ends back on the Chats list.
    @MainActor
    private func walkSyncedTail(_ app: XCUIApplication) {
        let chatsTab = app.buttons["tab-chats"]
        expect(chatsTab, within: Wait.nav, "Chats tab missing")
        chatsTab.tap()
        let row = chatRow(app, containing: Self.awayChatTitle)
        expect(row, within: Wait.sync, "The Chats list has no \"\(Self.awayChatTitle)\" chat — reseed with `bun run seed:screenshots`")
        row.tap()
        expect(
            anyElement(app, identified: "express-action-marker"),
            within: Wait.sync,
            "The away chat drew no press marker — is its device seeded offline?"
        )
        snapshot("sg_session-synced-tail", settle: 3)
        goBack(app)
        settle(1)
    }

    /// results-tab.json: Chats → APP-14's chat → its Results tab
    /// (`sg_chat-results`); ends back on the Chats list.
    @MainActor
    private func walkChatResults(_ app: XCUIApplication) {
        let chatsTab = app.buttons["tab-chats"]
        expect(chatsTab, within: Wait.nav, "Chats tab missing")
        chatsTab.tap()
        let row = chatRow(app, containing: Self.guideTitle)
        expect(row, within: Wait.sync, "The Chats list has no \"\(Self.guideTitle)\" chat — reseed with `bun run seed:screenshots`")
        row.tap()
        let tab = anyElement(app, identified: "session-tabs-results")
        expect(tab, within: Wait.sync, "The session screen drew no Results tab")
        XCTAssertTrue(tab.isHittable, "The Results tab is off screen")
        tab.tap()
        expect(
            anyElement(app, identified: "chat-results-changes"),
            within: Wait.network,
            "The Results tab drew no Changes row — are the seeded PR's files reachable on GitHub?"
        )
        expect(anyElement(app, identified: "result-section"), within: Wait.sync, "The Results tab drew no result")
        snapshot("sg_chat-results", settle: 3)
        goBack(app)
        settle(1)
    }

    /// #EXP-2975: Chats → APP-14's chat → Results → the Changes row → THE
    /// review page with its first file marked as viewed (a rerun finds it so);
    /// ends back on the Chats list.
    @MainActor
    private func walkReviewDiff(_ app: XCUIApplication) {
        let chatsTab = app.buttons["tab-chats"]
        expect(chatsTab, within: Wait.nav, "Chats tab missing")
        chatsTab.tap()
        let row = chatRow(app, containing: Self.guideTitle)
        expect(row, within: Wait.sync, "The Chats list has no \"\(Self.guideTitle)\" chat — reseed with `bun run seed:screenshots`")
        row.tap()
        let tab = anyElement(app, identified: "session-tabs-results")
        expect(tab, within: Wait.sync, "The session screen drew no Results tab")
        tab.tap()
        let changes = anyElement(app, identified: "chat-results-changes")
        expect(changes, within: Wait.network, "The Results tab drew no Changes row — are the seeded PR's files reachable on GitHub?")
        changes.tap()
        expect(anyElement(app, identified: "review-viewed-progress"), within: Wait.network, "The review page shows no viewed files")
        settle(2)
        let viewed = app.buttons.matching(identifier: "file-diff-viewed").firstMatch
        if !viewed.exists {
            let mark = app.buttons.matching(identifier: "file-diff-mark-viewed").firstMatch
            expect(mark, within: Wait.nav, "The first file has no Viewed & next button")
            var swipes = 0
            while !mark.isHittable, swipes < 8 {
                app.swipeUp()
                swipes += 1
            }
            mark.tap()
            settle(1)
        }
        for _ in 0..<4 { app.swipeDown() }
        expect(viewed, within: Wait.nav, "The first file isn't marked as viewed")
        snapshot("sg_review-diff", settle: 3)
        let back = anyElement(app, identified: "chat-results-review-back")
        expect(back, within: Wait.nav, "The review page has no way back")
        back.tap()
        goBack(app)
        settle(1)
    }

    /// #EXP-2295: from Chats, APP-14's chat → its `…` › Session details →
    /// gated on the Session band's pull request row and an issue row; ends
    /// back on the Chats list.
    @MainActor
    private func walkSessionDetails(_ app: XCUIApplication) {
        let chatsTab = app.buttons["tab-chats"]
        expect(chatsTab, within: Wait.nav, "Chats tab missing")
        chatsTab.tap()
        let row = chatRow(app, containing: Self.guideTitle)
        expect(row, within: Wait.sync, "The Chats list has no \"\(Self.guideTitle)\" chat — reseed with `bun run seed:screenshots`")
        row.tap()
        let menu = anyElement(app, identified: "session-menu")
        expect(menu, within: Wait.sync, "\(Self.guideTitle)'s chat has no … menu")
        menu.tap()
        let item = anyElement(app, identified: "chat-menu-details")
        expect(item, within: Wait.nav, "The chat's … menu has no Session details")
        item.tap()
        expect(anyElement(app, identified: "session-details"), within: Wait.sync, "Session details opened no page")
        expect(
            anyElement(app, identified: "session-details-pullRequest"),
            within: Wait.sync,
            "The session details drew no Pull request row — reseed with `bun run seed:screenshots`"
        )
        snapshot("sg_session-details", settle: 2)
        goBack(app)
        settle(1)
        goBack(app)
        settle(1)
    }

    /// EXP-1309: the Chats tab → the Triage agent's channel → back → the
    /// cold-start chat → its "Profile the launch path" session, each shot
    /// gated on its seeded content; ends back on the Chats list.
    @MainActor
    private func walkChats(_ app: XCUIApplication) {
        let chatsTab = app.buttons["tab-chats"]
        expect(chatsTab, within: Wait.nav, "Chats tab missing")
        chatsTab.tap()
        // ── sg_chats: gate on the rows' quiet words (pull requests + the
        // pending question have synced), not on the list container.
        // EXP-1339: `merged` draws no word (only the violet lead).
        for word in ["Question", "stack"] {
            expect(
                chatRow(app, containing: word),
                within: Wait.sync,
                "No chat row says \"\(word)\" — reseed with `bun run seed:screenshots`"
            )
        }
        snapshot("sg_chats", settle: 2)

        // ── sg_agent-channel: the Triage agent's chat (DEMO_AGENT_ID) off its
        // pinned agent row (the agent rows sit above every
        // chat row, so the first `chat-row` named Triage is its own). Like Android, a scoped run that
        // does not ask for this shot skips the walk.
        if ScreenshotShots.isWanted("sg_agent-channel") {
            let agentRow = app.descendants(matching: .any)
                .matching(identifier: "chat-row")
                .matching(NSPredicate(format: "label CONTAINS %@", Self.agentName))
                .firstMatch
            expect(agentRow, within: Wait.sync, "The Chats list has no \(Self.agentName) agent row")
            agentRow.tap()
            // #EXP-1732: THE session screen = the agent root's own session
            // view (the seeded messages are no feed); #FEED-271: an agent's
            // header has no tabs, so wait on its `…`.
            expect(anyElement(app, identified: "session-menu"), within: Wait.sync, "\(Self.agentName)'s chat drew no session header")
            snapshot("sg_agent-channel", settle: 3)
            goBack(app)
        }
        // A subset run that wants neither of the next two stops here: the
        // session step needs the relay stub (`bun run screenshots:desktop`).
        let sessionShots = ["sg_session", "sg_script-card", "sg_work-card"]
        guard ScreenshotShots.isWanted("sg_chat-screen") || sessionShots.contains(where: ScreenshotShots.isWanted) else { return }

        // ── sg_chat-screen: the cold-start chat (DEMO_CHAT_ID) ──────────────
        let coldStart = chatRow(app, containing: Self.coldStartChatTitle)
        expect(coldStart, within: Wait.nav, "Did not return to the Chats list")
        // #EXP-2184: the row may sit under the docked tab bar: scroll it
        // into the readable band, then tap it there.
        revealAndTap(app, coldStart, "The cold-start chat row never cleared the tab bar")
        // #EXP-1732: THE session tabs under the header, Chat active (the
        // seeded question + the child's plan stay inline, not in the Dock).
        let chatSegment = anyElement(app, identified: "session-tabs-chat")
        expect(chatSegment, within: Wait.sync, "The session screen drew no Chat tab")
        // On screen = inside the window: with the root's feed scrolled under
        // the header band XCUITest stops calling the tab hittable, though it
        // draws (and the Sessions tab below still takes its tap).
        settle(1)
        XCTAssertTrue(app.windows.firstMatch.frame.contains(chatSegment.frame), "The Chat tab is off screen")
        // #EXP-1732 (owner): the Chat tab = the ROOT's own session view
        // (its raw-work feed, its cards, THE Dock, THE composer); a child's
        // plan and question live in that child's session (the Sessions tab).
        let jump = anyElement(app, identified: "jump-to-bottom")
        if jump.waitForExistence(timeout: 2), jump.isHittable { jump.tap() }
        // The stub holds the root as a stored replay with an empty journal,
        // so its feed may settle on the empty state (Android's walk alike).
        expect(
            app.descendants(matching: .any).matching(
                NSPredicate(
                    format: "identifier == %@ OR label CONTAINS %@ OR label CONTAINS %@",
                    "agent-feed", "Waiting for activity", "No live transcript"
                )
            ).firstMatch,
            within: Wait.sync,
            "The cold-start chat's Chat tab drew no session view"
        )
        snapshot("sg_chat-screen", settle: 2)
        guard sessionShots.contains(where: ScreenshotShots.isWanted) else {
            goBack(app)
            settle(1)
            return
        }

        // ── sg_session: that session's page in the chat (DEMO_SESSION_ID) ─
        // The relay stub's feed ends on an UNANSWERED question, whose card
        // waits in THE Dock (N-12). Nothing is answered.
        // #EXP-1732: the Sessions tab's row opens the child's session as an
        // item pushed over the tab.
        let sessionsTab = anyElement(app, identified: "session-tabs-sessions")
        expect(sessionsTab, within: Wait.nav, "The session screen drew no Sessions tab")
        sessionsTab.tap()
        let sessionRow = app.descendants(matching: .any)
            .matching(NSPredicate(
                format: "identifier BEGINSWITH %@ AND label CONTAINS %@", "session-sessions-row-", Self.sessionTitle
            ))
            .firstMatch
        expect(sessionRow, within: Wait.sync, "The Sessions tab listed no \"\(Self.sessionTitle)\" row")
        sessionRow.tap()
        // NEW-16: a tap that missed the card lands on the header's back
        // button and pops to the Chats list; say so instead of waiting a
        // minute for a Dock that can never draw.
        settle(1)
        if !anyElement(app, identified: "session-item-title").exists,
           chatRow(app, containing: Self.coldStartChatTitle).exists {
            XCTFail("Opening \"\(Self.sessionTitle)\" popped the chat back to the Chats list: the tap missed the row")
            return
        }
        // EXP-1343: a session chip of THIS chat opens as its page under
        // the chat's ONE header (the chat title, Stop while live) — no
        // pushed session screen, no back row (Android's `sg_session` is the
        // same page). S-3: the relay feed's pending question stays inline
        // (`feed-question`, dock.json) once the feed is live and answerable;
        // the neighbouring Conversation page's cards are off screen, so gate
        // on a HITTABLE one.
        let relayCard = app.descendants(matching: .any).matching(identifier: "feed-question")
        let deadline = Date().addingTimeInterval(Wait.firstSync)
        while Date() < deadline, !relayCard.allElementsBoundByIndex.contains(where: \.isHittable) {
            settle(1)
        }
        XCTAssertTrue(
            relayCard.allElementsBoundByIndex.contains(where: \.isHittable),
            "The session drew no pending question inline — is `bun run screenshots:desktop` publishing its feed?"
        )
        // #EXP-1732: the pushed item's header names the session.
        expect(
            app.descendants(matching: .any)
                .matching(identifier: "session-item-title")
                .matching(NSPredicate(format: "label == %@", Self.sessionTitle))
                .firstMatch,
            within: Wait.sync,
            "The session did not open as the chat's \"\(Self.sessionTitle)\" page"
        )
        // S-3: no header Stop (the composer's stop-turn is the one).
        snapshot("sg_session", settle: 2)
        // #EXP-1759: while the item's feed still sits pinned to the bottom
        // (nothing scrolled yet) the edge swipe pops it, the header owns its
        // area (Back's hit point is its centre, not a corner the feed left
        // free) and Back pops it; the row opens it again after each.
        let itemTitle = anyElement(app, identified: "session-item-title")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
            .withOffset(CGVector(dx: 2, dy: 0))
            .press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.5)))
        XCTAssertTrue(
            itemTitle.waitForNonExistence(timeout: Wait.nav),
            "The edge swipe did not pop the session item while its feed was pinned to the bottom (#EXP-1759)"
        )
        expect(sessionRow, within: Wait.sync, "The edge swipe from the session item left no Sessions tab row")
        sessionRow.tap()
        expect(itemTitle, within: Wait.sync, "The Sessions tab row did not open the session again")
        settle(2)
        let back = app.buttons.matching(identifier: "BackButton").firstMatch
        expect(back, within: Wait.nav, "The session item has no Back")
        if back.responds(to: NSSelectorFromString("hitPointCoordinate")),
           let hit = back.value(forKey: "hitPointCoordinate") as? XCUICoordinate {
            let point = hit.screenPoint
            XCTAssertTrue(
                abs(point.x - back.frame.midX) < 4 && abs(point.y - back.frame.midY) < 4,
                "The feed under the header shadows Back's centre: its hit point is \(point), its frame \(back.frame) (#EXP-1759)"
            )
        }
        goBack(app)
        XCTAssertTrue(
            itemTitle.waitForNonExistence(timeout: Wait.nav),
            "Back did not pop the session item while its feed was pinned to the bottom (#EXP-1759)"
        )
        expect(sessionRow, within: Wait.sync, "Back from the session item left no Sessions tab row")
        sessionRow.tap()
        expect(itemTitle, within: Wait.sync, "The Sessions tab row did not open the session again")
        // ── sg_script-card · sg_work-card (EXP-1654): the SAME relay feed
        // web and desktop photograph, dragged up from its tail to the
        // code-mode call's Script card, then the `cold-start-review`
        // workflow's Work card above it: in the session, never isolated.
        // A card under the floating strip still reads hittable, so it must
        // sit below the strip's bottom edge.
        // The names stay literal: views.test.ts reads them off the source.
        let strip = anyElement(app, identified: "session-item-title")
        // The Work card is found by its workflow's title: the feed holds more
        // than one `work-card` (firstMatch named one far above the strip).
        let revealFeedCard = { (id: String) in
            let card = id == "work-card"
                ? app.staticTexts["cold-start-review"].firstMatch
                : self.anyElement(app, identified: id)
            // #EXP-2185: the stub's pending plan fills THE Dock and leaves the
            // feed a short band above it, and a swipe on the dock card moves
            // nothing: drag inside the band between the strip and the dock.
            let dock = self.anyElement(app, identified: "dock")
            var drags = 0
            while drags < 40, !(card.exists && card.isHittable && card.frame.minY > strip.frame.maxY) {
                let window = app.windows.firstMatch.frame
                let top = strip.frame.maxY + 16
                let bottom = (dock.exists && dock.frame.minY > top + 80 ? dock.frame.minY : window.maxY * 0.6) - 16
                let origin = app.coordinate(withNormalizedOffset: .zero)
                origin.withOffset(CGVector(dx: window.midX, dy: top))
                    .press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: window.midX, dy: bottom)))
                drags += 1
            }
            XCTAssertTrue(
                card.exists && card.isHittable,
                "The session feed drew no \(id) — is `bun run screenshots:desktop` publishing its feed?"
            )
        }
        if ScreenshotShots.isWanted("sg_script-card") || ScreenshotShots.isWanted("sg_work-card") {
            // #EXP-2297: the card and its open patch need the room the
            // pending plan's decision card takes over the feed: fold it.
            if ScreenshotShots.isWanted("sg_script-card") {
                let fold = self.anyElement(app, identified: "decision-card-fold")
                if fold.exists, fold.isHittable {
                    fold.tap()
                    settle(1)
                }
            }
            revealFeedCard("script-card")
            // #EXP-2297: the Edited file row's patch, opened (web's recipe).
            let editFile = self.anyElement(app, identified: "script-card-files")
                .descendants(matching: .any).matching(identifier: "changes-file-row").firstMatch
            let opened = editFile.waitForExistence(timeout: 5) && editFile.isHittable
            if opened {
                editFile.tap()
                settle(1)
                // The feed keeps its tail: the open patch pushed the card's
                // top up under the strip. Short drags on the rows above it
                // (never on the patch, whose own scroller takes the drag)
                // bring it back down.
                let card = self.anyElement(app, identified: "script-card")
                var drags = 0
                while drags < 8, card.exists, card.frame.minY < strip.frame.maxY + 8 {
                    let from = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2))
                    from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: 110)))
                    drags += 1
                }
                revealFeedCard("script-card")
            }
            snapshot("sg_script-card", settle: 2)
            // Closed again, so the drags up to the Work card land on the feed.
            if opened, editFile.isHittable {
                editFile.tap()
                settle(1)
            }
            revealFeedCard("work-card")
            snapshot("sg_work-card", settle: 2)
        }
        // Back twice (#EXP-1732: the pushed session item → the chat → the
        // Chats list) on the back button (`goBack`: by name, never the `…`).
        goBack(app)
        settle(1)
        goBack(app)
        settle(1)
        expect(chatsTab, within: Wait.nav, "Did not get back to the Chats list")
    }

    /// A Chats row whose (combined) label contains `fragment`.
    @MainActor
    private func chatRow(_ app: XCUIApplication, containing fragment: String) -> XCUIElement {
        app.descendants(matching: .any)
            .matching(identifier: "chat-row")
            .matching(NSPredicate(format: "label CONTAINS %@", fragment))
            .firstMatch
    }
}
