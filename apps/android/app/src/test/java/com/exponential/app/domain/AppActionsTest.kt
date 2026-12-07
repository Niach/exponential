package com.exponential.app.domain

import at.exponential.ui.json.JsonValue
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

// VAPP-120: replays `packages/domain-contract/fixtures/app-actions.json`
// (web, desktop and iOS replay the same cases) and locks the list, the tool
// map and the copy to the fixture.
class AppActionsTest {
    private fun read(relative: String): JsonValue {
        val candidates = listOf("../../../$relative", "../../$relative", relative)
        val file = candidates.map(::File).firstOrNull { it.isFile } ?: error("$relative not found from ${File(".").absolutePath}")
        return JsonValue.parse(file.readText())
    }

    private val fixture = read("packages/domain-contract/fixtures/app-actions.json")

    private fun cases(key: String): List<JsonValue> = fixture[key]!!.array!!

    private fun strings(v: JsonValue?): List<String> = v!!.array!!.map { it.string!! }

    private fun nullable(v: JsonValue?): JsonValue? = v?.takeIf { it != JsonValue.Null }

    @Test
    fun `the list, the tools and the copy match the fixture`() {
        assertEquals(fixture["prefix"]!!.string, AppActions.PREFIX)
        assertEquals(strings(fixture["functions"]), AppActions.ALL)
        val tools = fixture["tools"]!!.obj!!
        assertEquals(tools.keys, AppActions.TOOLS.keys)
        for ((name, target) in tools) {
            assertEquals(name, AppActions.Target(target["tool"]!!.string!!, nullable(target["op"])?.string), AppActions.TOOLS[name])
        }
        val copy = fixture["copy"]!!
        assertEquals(copy["title"]!!.string, AppActions.Copy.TITLE)
        assertEquals(copy["hint"]!!.string, AppActions.Copy.HINT)
        assertEquals(copy["none"]!!.string, AppActions.Copy.NONE)
        assertEquals(copy["granted"]!!.string, AppActions.Copy.GRANTED)
        assertEquals(copy["always"]!!.string, AppActions.Copy.ALWAYS)
        assertEquals(fixture["grantRole"]!!.string, AppActions.GRANT_ROLE)
        assertEquals(strings(fixture["destructiveWords"]), AppActions.DESTRUCTIVE_WORDS)
        assertEquals(strings(fixture["ownerActions"]), AppActions.OWNER_ACTIONS)
        assertEquals(fixture["destructiveArgs"]!!.obj!!.mapValues { strings(it.value) }, AppActions.DESTRUCTIVE_ARGS)
        // EXP-1657: the aliases match, are never offered and parse to their new name's target.
        assertEquals(fixture["aliases"]!!.obj!!.mapValues { it.value.string!! }, AppActions.ALIASES)
        for ((old, name) in AppActions.ALIASES) {
            assert(old !in AppActions.ALL) { old }
            assert(name in AppActions.ALL) { name }
            assertEquals(old, AppActions.parseActionName(name), AppActions.parseActionName(old))
        }
        for (excluded in strings(fixture["excluded"])) {
            assert(AppActions.ALL.none { it.startsWith("${AppActions.PREFIX}$excluded.") }) { excluded }
        }
    }

    @Test
    fun parseCases() {
        for (case in cases("parseCases")) {
            val name = case["name"]!!.string!!
            val got = AppActions.parseActionName(name)
            val expected = nullable(case["expected"])
            if (expected == null) {
                assertNull(name, got)
            } else {
                assertEquals(name, AppActions.Target(expected["tool"]!!.string!!, nullable(expected["op"])?.string), got)
            }
        }
    }

    @Test
    fun grantCases() {
        for (case in cases("grantCases")) {
            val name = case["name"]!!.string!!
            assertEquals(name, case["expected"] == JsonValue.Bool(true), AppActions.grantAllows(strings(case["granted"]), name, case["args"]?.obj ?: emptyMap()))
        }
    }

    @Test
    fun grantableCases() {
        for (case in cases("grantableCases")) {
            val name = case["name"]!!.string!!
            assertEquals(name, case["expected"] == JsonValue.Bool(true), AppActions.actionGrantable(name))
        }
    }

    @Test
    fun ownerOnlyCases() {
        for (case in cases("ownerOnlyCases")) {
            val name = case["name"]!!.string!!
            assertEquals(name, case["expected"] == JsonValue.Bool(true), AppActions.actionOwnerOnly(name))
        }
        // VAPP-158: an owner-only op stays a plain card (not the destructive variant).
        for (name in AppActions.OWNER_ACTIONS) {
            assertEquals(name, false, AppActions.callDestructive(name, emptyMap()))
            assertEquals(name, false, AppActions.actionGrantable(name))
        }
    }

    @Test
    fun canGrantCases() {
        for (case in cases("canGrantCases")) {
            val role = case["role"]!!.string!!
            assertEquals(role, case["expected"] == JsonValue.Bool(true), AppActions.canGrantActions(role))
        }
        assertEquals(false, AppActions.canGrantActions(null))
    }

    @Test
    fun declaredCases() {
        for (case in cases("declaredCases")) {
            val functions = strings(case["functions"])
            assertEquals(functions.toString(), strings(case["expected"]), AppActions.declaredActions(functions))
        }
    }

    @Test
    fun consentCases() {
        for (case in cases("consentCases")) {
            val name = case["name"]!!.string!!
            val got = AppActions.actionConsent(name, case["args"]!!.obj!!)
            val expected = nullable(case["expected"])
            if (expected == null) {
                assertNull(name, got)
                continue
            }
            val gotJson = got?.let {
                JsonValue.of(mapOf("tool" to it.tool, "title" to it.title, "destructive" to it.destructive, "args" to it.args))
            }
            assertEquals(name, expected.json, gotJson?.json)
        }
    }

    @Test
    fun failureCases() {
        val failure = fixture["failure"]!!
        assertEquals(failure["runVerb"]!!.string, AppActions.FailureCopy.RUN_VERB)
        assertEquals(failure["fallback"]!!.string, AppActions.FailureCopy.FALLBACK)
        for (case in cases("failureCases")) {
            val name = case["name"]!!.string!!
            val got = AppActions.actionFailure(name, case["args"]!!.obj!!, case["result"])
            val expected = nullable(case["expected"])
            if (expected == null) {
                assertNull(name, got)
                continue
            }
            assertEquals(name, AppActions.ActionFailure(expected["verb"]!!.string!!, expected["thing"]!!.string!!, expected["description"]!!.string!!), got)
        }
    }

    @Test
    fun `the name's op wins over a forged op in the args`() {
        // Review of #1222: a granted `exponential_issues_get` can never run a delete.
        val get = AppActions.parseActionName("exponential_issues_get")!!
        assertEquals(
            mapOf("op" to JsonValue.Str("get"), "id" to JsonValue.Str("APP-5")),
            AppActions.arguments(get, mapOf("op" to JsonValue.Str("delete"), "id" to JsonValue.Str("APP-5"))),
        )
        assertEquals(
            mapOf("id" to JsonValue.Str("APP-5"), "op" to JsonValue.Str("get")),
            AppActions.arguments(get, mapOf("id" to JsonValue.Str("APP-5"))),
        )
        val send = AppActions.parseActionName("exponential_sessions_send")!!
        assertEquals(mapOf("text" to JsonValue.Str("hi")), AppActions.arguments(send, mapOf("text" to JsonValue.Str("hi"))))
    }

    @Test
    fun `the title is the display row's, the name otherwise`() {
        assertEquals("Set issue status", AppActions.actionTitle("exponential_issues_update_status"))
        assertEquals("harness_toast", AppActions.actionTitle("harness_toast"))
    }

    @Test
    fun `sealedWrites replays sealsCases, mergeCases and answerCases`() {
        // #VAPP-342: which calls a host seals, and what its tools/call carries.
        val sealed = fixture["sealedWrites"]!!
        assertEquals(strings(sealed["functions"]), AppActions.SEALED_FUNCTIONS)
        assertEquals(strings(sealed["keys"]), AppActions.SEALED_KEYS)
        for (case in sealed["sealsCases"]!!.array!!) {
            val name = case["name"]!!.string!!
            assertEquals(case.json, case["expected"] == JsonValue.Bool(true), AppActions.callSeals(name, case["args"]!!.obj!!))
        }
        for (case in sealed["mergeCases"]!!.array!!) {
            val got = AppActions.sealedCallArgs(case["args"]!!.obj!!, case["sealed"]!!.obj!!)
            assertEquals(case["id"]!!.string, case["expected"]!!.json, JsonValue.Obj(got).json)
        }
        for (case in sealed["answerCases"]!!.array!!) {
            val got = AppActions.sealedAnswerArg(case["answer"]!!.obj!!, case["messageId"]!!.string!!, case["sealedCard"]!!)
            assertEquals(case["id"]!!.string, case["expected"]!!.json, JsonValue.Obj(got).json)
        }
    }
}
