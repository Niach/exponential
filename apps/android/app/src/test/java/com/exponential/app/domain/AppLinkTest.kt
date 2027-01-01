package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * EXP-1188: the in-app link rule, locked ×4 (web `app-link.test.ts`, iOS
 * `AppLinkTests`, desktop `domain::app_link`) against the ONE contract fixture
 * `app-link.json` — same cases, same names.
 */
class AppLinkTest {

    private val fixture = Json.parseToJsonElement(contractFixtureJson("app-link.json")).jsonObject

    @Test
    fun everyCaseClassifiesTheSame() {
        val origin = fixture.getValue("origin").jsonPrimitive.content
        val defaultTeam = fixture.getValue("team").jsonPrimitive.content
        val cases = fixture.getValue("cases").jsonArray
        assertTrue(cases.isNotEmpty())
        cases.forEach { element ->
            val case = element.jsonObject
            val name = case.getValue("name").jsonPrimitive.content
            val href = case.getValue("href").jsonPrimitive.content
            // #EXP-1674: absent = the fixture's team; null = no team.
            val team = case["team"].let { if (it == null) defaultTeam else it.jsonPrimitive.contentOrNull }
            assertEquals(name, expected(case.getValue("link").jsonObject), classifyAppLink(href, origin, team))
        }
    }

    /** #EXP-1674: plan-card.json `linkCases`, the same cases ×4. */
    @Test
    fun everyCardLinkCaseOpensTheSame() {
        val card = Json.parseToJsonElement(contractFixtureJson("plan-card.json")).jsonObject
        val origin = card.getValue("linkOrigin").jsonPrimitive.content
        val defaultTeam = card.getValue("linkTeam").jsonPrimitive.content
        val cases = card.getValue("linkCases").jsonArray
        assertTrue(cases.isNotEmpty())
        cases.forEach { element ->
            val case = element.jsonObject
            val team = case["team"].let { if (it == null) defaultTeam else it.jsonPrimitive.contentOrNull }
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("opens").jsonPrimitive.boolean,
                cardLinkOpens(case.getValue("href").jsonPrimitive.content, origin, team),
            )
        }
    }

    /** #EXP-2282: `sessionTeamCases`, the same cases ×4. */
    @Test
    fun everySessionTeamCaseLandsTheSame() {
        val cases = fixture.getValue("sessionTeamCases").jsonArray
        assertTrue(cases.isNotEmpty())
        cases.forEach { element ->
            val case = element.jsonObject
            val row = case.getValue("row").let { if (it is JsonObject) it else null }?.let {
                SessionLinkRow(it.getValue("team").jsonPrimitive.contentOrNull, it.getValue("mine").jsonPrimitive.boolean)
            }
            val synced = case.getValue("synced").jsonArray.map { it.jsonPrimitive.content }
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("team").jsonPrimitive.contentOrNull,
                sessionLinkTeam(case.getValue("linkTeam").jsonPrimitive.content, row, synced),
            )
        }
    }

    /** #EXP-2516: `teamSlugCases`, the same cases ×4. */
    @Test
    fun everyTeamSlugCaseResolvesTheSame() {
        val cases = fixture.getValue("teamSlugCases").jsonArray
        assertTrue(cases.isNotEmpty())
        cases.forEach { element ->
            val case = element.jsonObject
            val teams = case.getValue("teams").jsonArray.map { team ->
                val t = team.jsonObject
                LinkTeam(
                    t.getValue("id").jsonPrimitive.content,
                    t.getValue("slug").jsonPrimitive.content,
                    t.getValue("previousSlugs").jsonArray.map { it.jsonPrimitive.content },
                )
            }
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("team").jsonPrimitive.contentOrNull,
                linkTeamId(case.getValue("slug").jsonPrimitive.content, teams),
            )
        }
    }

    @Test
    fun everyOpenCaseOutcomeIsTheSame() {
        val cases = fixture.getValue("openCases").jsonArray
        assertTrue(cases.isNotEmpty())
        cases.forEach { element ->
            val case = element.jsonObject
            val input = case.getValue("input").jsonObject
            fun flag(key: String) = input.getValue(key).jsonPrimitive.boolean
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("outcome").jsonPrimitive.content,
                linkOpenOutcome(flag("member"), flag("found"), flag("webOnly")).wire,
            )
        }
    }

    @Test
    fun theNoAccessCopyIsTheContracts() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.getValue("noAccess").jsonPrimitive.content, LINK_NO_ACCESS)
    }

    // `encodeURIComponent`, and it round-trips through the segment decoder.
    @Test
    fun theTeamSlugEncodesLikeEncodeUriComponent() {
        assertEquals("/t/a%20b%2Fc%C3%A9-_.!~*'()/inbox", expandTeamLink("~/inbox", "a b/cé-_.!~*'()"))
        assertEquals(
            AppLink.Inbox("a b/cé-_.!~*'()"),
            classifyAppLink("~/inbox", "https://app.exponential.at", "a b/cé-_.!~*'()"),
        )
    }

    @Test
    fun aLinksTeamIsReadOffItsRouteOrPath() {
        assertEquals("acme", appLinkTeam(AppLink.Inbox("acme")))
        assertEquals("my team", appLinkTeam(AppLink.App("/t/my%20team/reviews?tab=mine")))
        assertEquals(null, appLinkTeam(AppLink.App("/settings/account")))
        assertEquals(null, appLinkTeam(AppLink.External("https://example.com")))
        assertTrue(isAppsListPath("/t/acme/apps?x=1"))
        assertTrue(!isAppsListPath("/t/acme/apps/crm/deals/more"))
    }

    companion object {
    /** A fixture's `link` object as the [AppLink] it names (inline-refs.json reuses it). */
    fun expected(link: JsonObject): AppLink {
        fun s(key: String) = link.getValue(key).jsonPrimitive.content
        fun o(key: String) = link[key]?.jsonPrimitive?.contentOrNull
        return when (val kind = s("kind")) {
            "issue" -> AppLink.Issue(s("teamSlug"), s("boardSlug"), s("identifier"))
            "issueRef" -> AppLink.IssueRef(s("teamSlug"), s("identifier"))
            "board" -> AppLink.Board(s("teamSlug"), s("boardSlug"))
            "session" -> AppLink.Session(s("teamSlug"), s("sessionId"))
            "plan" -> AppLink.Plan(s("teamSlug"), s("sessionId"), s("messageId"))
            "chats" -> AppLink.Chats(s("teamSlug"))
            "agent" -> AppLink.Agent(s("teamSlug"), s("agentId"))
            "agentHome" -> AppLink.AgentHome(s("teamSlug"))
            "inbox" -> AppLink.Inbox(s("teamSlug"))
            "devices" -> AppLink.Devices(s("teamSlug"))
            "settings" -> AppLink.Settings(s("teamSlug"), s("section"))
            "appHome" -> AppLink.AppHome(s("teamSlug"), s("appSlug"))
            "appScreen" -> AppLink.AppScreen(
                s("teamSlug"),
                s("appSlug"),
                s("screen"),
                link.getValue("params").jsonObject.mapValues { it.value.jsonPrimitive.content },
            )
            "repo" -> AppLink.Repo(s("teamSlug"), s("repo"), o("tab"))
            "pull" -> AppLink.Pull(s("teamSlug"), s("repo"), link.getValue("number").jsonPrimitive.int)
            "branch" -> AppLink.Branch(s("teamSlug"), s("repo"), s("ref"))
            "commit" -> AppLink.Commit(s("teamSlug"), s("repo"), s("sha"))
            "designSystems" -> AppLink.DesignSystems(s("teamSlug"))
            "designSystem" -> AppLink.DesignSystem(s("teamSlug"), s("designSystemId"))
            "ciRun" -> AppLink.CiRun(s("teamSlug"), s("runId"), o("jobId"))
            "app" -> AppLink.App(s("path"))
            "external" -> AppLink.External(s("url"))
            "ignore" -> AppLink.Ignore
            else -> error("unknown kind $kind")
        }
    }
}
}
