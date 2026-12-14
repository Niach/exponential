package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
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
 * #EXP-2742: THE one tokenizer ×4 (web `inline-refs.test.ts`, desktop
 * `domain::inline_refs`, iOS `InlineRefsTests`), replayed against
 * `fixtures/inline-refs.json`: EVERY `cases`, `chipCases` and `proseCases`
 * entry, comparing the WHOLE output.
 */
class InlineRefsTest {

    private val fixture = Json.parseToJsonElement(contractFixtureJson("inline-refs.json")).jsonObject
    private val origin = fixture.getValue("origin").jsonPrimitive.content

    private fun str(e: JsonElement?): String? = (e as? JsonPrimitive)?.takeUnless { e is JsonNull }?.contentOrNull

    /** A case's own `team` wins (null = none); absent = the fixture's. */
    private fun team(case: JsonObject): String? =
        if (case.containsKey("team")) str(case["team"]) else fixture.getValue("team").jsonPrimitive.content

    private fun bare(case: JsonObject) = case["bare"]?.jsonPrimitive?.boolean ?: false

    private fun token(o: JsonObject): InlineRefs.Token {
        val text = o.getValue("text").jsonPrimitive.content
        return when (val kind = o.getValue("kind").jsonPrimitive.content) {
            "issue" -> InlineRefs.Token.Issue(text, o.getValue("identifier").jsonPrimitive.content)
            "mention" -> InlineRefs.Token.Mention(text, o.getValue("email").jsonPrimitive.content)
            "url" -> InlineRefs.Token.Url(text)
            "link" -> InlineRefs.Token.Link(text, AppLinkTest.expected(o.getValue("link").jsonObject))
            else -> error("unknown token kind $kind")
        }
    }

    private val world: InlineRefs.World by lazy {
        val raw = fixture.getValue("world").jsonObject
        fun map(key: String) = raw[key]?.jsonObject?.mapValues { it.value.jsonPrimitive.content } ?: emptyMap()
        val issues = map("issues")
        val members = map("members")
        val boards = map("boards")
        val sessions = map("sessions")
        val agents = map("agents")
        val repos = raw.getValue("repos").jsonArray.map {
            val o = it.jsonObject
            RepoPage.LinkRepo(o.getValue("slug").jsonPrimitive.content, o.getValue("fullName").jsonPrimitive.content, o.getValue("provider").jsonPrimitive.content)
        }
        val pulls = raw.getValue("pulls").jsonArray.map { it.jsonObject }
        val runs = raw.getValue("ciRuns").jsonObject
        val jobs = raw.getValue("ciJobs").jsonObject
        val prefixes = raw["boardPrefixes"]?.jsonArray?.map { b ->
            val o = b.jsonObject
            Renames.PrefixHolder(o.getValue("prefix").jsonPrimitive.content, o.getValue("previousPrefixes").jsonArray.map { it.jsonPrimitive.content })
        } ?: emptyList()
        object : InlineRefs.World() {
            override fun issue(identifier: String) = issues[identifier]?.let { InlineRefs.IssueRow(identifier, it) }
            override fun member(email: String) = members[email]
            override fun session(id: String) = sessions[id]
            override fun board(slug: String) = boards[slug]
            override fun agent(id: String) = agents[id]
            override fun repos() = repos
            override fun pull(repo: RepoPage.LinkRepo, number: Int) = pulls.firstOrNull {
                it.getValue("repo").jsonPrimitive.content == repo.slug && it.getValue("number").jsonPrimitive.int == number
            }?.let { InlineRefs.PullRow(str(it["title"]), it.getValue("state").jsonPrimitive.content) }
            override fun ciRun(id: String) = runs[id]?.jsonObject?.let {
                InlineRefs.CiRunRow(it.getValue("name").jsonPrimitive.content, it.getValue("number").jsonPrimitive.int, it.getValue("status").jsonPrimitive.content)
            }
            override fun boardPrefixes() = prefixes
            override fun ciJob(id: String) = jobs[id]?.jsonObject?.let {
                InlineRefs.CiJobRow(it.getValue("runId").jsonPrimitive.content, it.getValue("name").jsonPrimitive.content, it.getValue("status").jsonPrimitive.content)
            }
        }
    }

    private fun shown(e: JsonElement): InlineRefs.Shown {
        if (e is JsonPrimitive) return InlineRefs.Shown.Text(e.content)
        val o = e.jsonObject
        val text = o.getValue("text").jsonPrimitive.content
        val chip = o["chip"]?.jsonObject ?: return InlineRefs.Shown.Link(text, o.getValue("href").jsonPrimitive.content)
        return InlineRefs.Shown.ChipRef(
            text,
            str(o["href"]),
            InlineRefs.Chip(
                kind = InlineRefs.ChipKind.of(chip.getValue("kind").jsonPrimitive.content)!!,
                label = chip.getValue("label").jsonPrimitive.content,
                icon = str(chip["icon"]),
                ident = str(chip["ident"]),
                tone = str(chip["tone"])?.let { InlineRefs.Tone.of(it)!! },
            ),
        )
    }

    @Test
    fun everyCaseTokenizesTheSame() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.size >= 70)
        for (case in cases) {
            val name = case.getValue("name").jsonPrimitive.content
            val text = case.getValue("text").jsonPrimitive.content
            val expected = case.getValue("tokens").jsonArray.map { token(it.jsonObject) }
            assertEquals(name, expected, InlineRefs.tokens(text, origin, team(case), bare(case)))
            val joined = InlineRefs.segments(text, origin, team(case), bare(case)).joinToString("") {
                when (it) {
                    is InlineRefs.Segment.Text -> it.text
                    is InlineRefs.Segment.Ref -> it.token.text
                }
            }
            assertEquals("$name: the segments concatenate back", text, joined)
        }
    }

    @Test
    fun everyChipCaseRendersTheSame() {
        val cases = fixture.getValue("chipCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.size >= 30)
        for (case in cases) {
            val expected = case.getValue("segments").jsonArray.map(::shown)
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                expected,
                InlineRefs.chipSegments(case.getValue("text").jsonPrimitive.content, origin, team(case), bare(case), world),
            )
        }
    }

    @Test
    fun everyProseCaseRewritesTheSame() {
        val cases = fixture.getValue("proseCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.size >= 20)
        for (case in cases) {
            assertEquals(
                case.getValue("name").jsonPrimitive.content,
                case.getValue("out").jsonPrimitive.content,
                InlineRefs.appUrls(case.getValue("text").jsonPrimitive.content, origin, team(case), world),
            )
        }
    }

    @Test
    fun theKindsAreTheFixtures() {
        val kinds = fixture.getValue("kinds").jsonObject
        fun icon(kind: String) = str(kinds.getValue(kind).jsonObject["icon"])
        assertEquals(icon("issue"), InlineRefs.Kinds.ISSUE_ICON)
        assertEquals(icon("session"), InlineRefs.Kinds.SESSION_ICON)
        assertEquals(str(kinds.getValue("session").jsonObject["blank"]), InlineRefs.Kinds.SESSION_BLANK)
        assertEquals(icon("board"), InlineRefs.Kinds.BOARD_ICON)
        assertEquals(icon("agent"), InlineRefs.Kinds.AGENT_ICON)
        assertEquals(icon("repo"), InlineRefs.Kinds.REPO_ICON)
        assertEquals(icon("branch"), InlineRefs.Kinds.BRANCH_ICON)
        assertEquals(icon("commit"), InlineRefs.Kinds.COMMIT_ICON)
        assertEquals(kinds.getValue("commit").jsonObject.getValue("shaLength").jsonPrimitive.int, InlineRefs.Kinds.SHA_LENGTH)
        fun looks(o: JsonObject) = o.mapValues { (_, v) ->
            val look = v.jsonObject
            InlineRefs.Look(look.getValue("icon").jsonPrimitive.content, InlineRefs.Tone.of(look.getValue("tone").jsonPrimitive.content)!!)
        }
        assertEquals(looks(kinds.getValue("pull").jsonObject.getValue("states").jsonObject), InlineRefs.Kinds.PULL_STATES)
        assertEquals(looks(kinds.getValue("ci").jsonObject.getValue("statuses").jsonObject), InlineRefs.Kinds.CI_STATUSES)
    }
}
