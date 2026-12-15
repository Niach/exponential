package com.exponential.app.domain

/**
 * Builds the canonical web-app URL for sharing an issue. Mirrors the web route
 * shape and the iOS `WebLinks` helper:
 *   issue  {base}/t/{team}/boards/{board}/issues/{identifier}
 *   agent  {base}/t/{team}/agent                          (EXP-825)
 *   board  {base}/t/{team}/boards/{board}                 (EXP-2109)
 *   app    {base}/t/{team}/apps/{app}                     (EXP-2109)
 *   session {base}/t/{team}/sessions/{id}                 (EXP-2109)
 *   device {base}/devices/{id}                            (EXP-2126)
 *
 * `base` is the account's instance URL; its trailing slash is trimmed so the
 * joined path never doubles up. All slugs/identifiers are synced locally, so
 * this composes without a network call.
 */
object WebLinks {
    fun issueUrl(
        base: String,
        teamSlug: String,
        boardSlug: String,
        identifier: String,
    ): String = "${base.trimEnd('/')}/t/$teamSlug/boards/$boardSlug/issues/$identifier"

    /** #EXP-2109: what a sidebar row's Copy link holds, the web's own routes. */
    fun boardUrl(base: String, teamSlug: String, boardSlug: String): String = "${teamBase(base, teamSlug)}/boards/${encodeRouteValue(boardSlug)}"

    fun appUrl(base: String, teamSlug: String, appSlug: String): String = "${teamBase(base, teamSlug)}/apps/${encodeRouteValue(appSlug)}"

    /** #EXP-2773: a design system's specimen page. */
    fun designSystemUrl(base: String, teamSlug: String, designSystemId: String): String =
        "${teamBase(base, teamSlug)}/settings/design-systems/${encodeRouteValue(designSystemId)}"

    fun sessionUrl(base: String, teamSlug: String, sessionId: String): String = "${teamBase(base, teamSlug)}/sessions/${encodeRouteValue(sessionId)}"

    fun deviceUrl(base: String, deviceId: String): String = "${base.trimEnd('/')}/devices/${encodeRouteValue(deviceId)}"

    private fun teamBase(base: String, teamSlug: String): String = "${base.trimEnd('/')}/t/${encodeRouteValue(teamSlug)}"

    /**
     * EXP-825: the team's Agent page — the ONE launcher — as the web serves
     * it. Minted for the same reason [issueUrl] is: every client names the
     * same route, so a link pasted from the phone opens the composer there.
     */
    fun agentUrl(base: String, teamSlug: String): String =
        "${base.trimEnd('/')}/t/$teamSlug/agent"

    /**
     * The shareable link for an invite token (EXP-725), or null when the
     * account has no resolved instance URL — a bare `/invite/<token>` path is
     * not something a teammate can open, so the creator simply shows nothing
     * rather than handing over a broken link. Inverse of [extractInviteToken].
     */
    fun invite(instanceUrl: String?, token: String): String? {
        val base = instanceUrl?.trim()?.trimEnd('/').orEmpty()
        if (base.isEmpty() || token.isBlank()) return null
        return "$base/invite/$token"
    }

    /** A web-app URL the native app can render (EXP-92 App Links). */
    sealed interface Parsed {
        data class IssueRef(
            val teamSlug: String,
            val boardSlug: String,
            val identifier: String,
        ) : Parsed

        data class Invite(val token: String) : Parsed

        /** EXP-825: `/t/{team}/agent` — the Agent page (the composer). */
        data class Agent(val teamSlug: String) : Parsed

        /** EXP-1291: `/t/{team}/sessions/{id}` — the PR body footer's link; a
         *  root opens its chat, a child its session view. */
        data class SessionRef(val teamSlug: String, val sessionId: String) : Parsed
    }

    /**
     * Inverse of [issueUrl] and [agentUrl] plus the invite and session routes.
     * Only the invite is read off an App Link today: every in-app route opens
     * through [classifyAppLink] (#EXP-1674). Takes the already-decoded path
     * (Uri.getPath) rather than a Uri so it stays JVM-unit-testable; empty
     * segments are dropped (trailing slash tolerated) and deeper paths fail
     * the exact-length match — the app only claims what it can render.
     *
     * Only the current `/t/{team}/boards/{board}/issues/{id}` form is accepted
     * (the great rename, EXP-180): the web serves no `/w/` or `/projects/`
     * routes anymore — those legacy shapes are dead, so parsing them would
     * claim links the app can no longer resolve.
     */
    fun parsePath(path: String?): Parsed? {
        val parts = path.orEmpty().split('/').filter { it.isNotEmpty() }
        return when {
            parts.size == 6 && parts[0] == "t" &&
                parts[2] == "boards" && parts[4] == "issues" ->
                Parsed.IssueRef(parts[1], parts[3], parts[5])
            parts.size == 2 && parts[0] == "invite" -> Parsed.Invite(parts[1])
            // EXP-825: the Agent page. The team slug rides along, but the
            // composer opens on the ACTIVE account's selected team — a slug
            // is not resolvable to an account without the issue index the
            // issue link has.
            parts.size == 3 && parts[0] == "t" && parts[2] == "agent" -> Parsed.Agent(parts[1])
            parts.size == 4 && parts[0] == "t" && parts[2] == "sessions" ->
                Parsed.SessionRef(parts[1], parts[3])
            else -> null
        }
    }

    /**
     * Paste tolerance for the join-team flows (EXP-188): accepts a full
     * `https://…/invite/<token>` link OR a bare token — the mirror of the
     * desktop `extract_token` helper. Query/fragment and a trailing slash are
     * trimmed off link forms; a non-link paste containing whitespace is
     * rejected (it can't be a token).
     */
    fun extractInviteToken(input: String): String? {
        val trimmed = input.trim()
        if (trimmed.isEmpty()) return null
        val marker = "/invite/"
        val pos = trimmed.indexOf(marker)
        if (pos >= 0) {
            val token = trimmed.substring(pos + marker.length)
                .substringBefore('?')
                .substringBefore('#')
                .trimEnd('/')
            return token.ifEmpty { null }
        }
        return if (trimmed.any { it.isWhitespace() }) null else trimmed
    }
}
