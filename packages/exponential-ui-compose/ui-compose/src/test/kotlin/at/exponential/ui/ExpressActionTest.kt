package at.exponential.ui

import at.exponential.ui.host.Actions
import at.exponential.ui.host.ExponentialHost
import at.exponential.ui.host.ExpressActionPlan
import at.exponential.ui.host.ExpressActionRequest
import at.exponential.ui.host.FunctionCallInfo
import at.exponential.ui.host.FunctionOutcome
import at.exponential.ui.host.HostOptions
import at.exponential.ui.host.SurfaceActionEvent
import at.exponential.ui.json.JsonValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #VAPP-324: `HostOptions.expressAction`: a MARKED view (`express: {actions}`)
 * runs its presses through the host's engine (the desktop host's
 * `express_action` twin): the plan's writes as ONE `records_batch`, its sets,
 * then `after`; a failure lands nothing and is the action's failure.
 */
class ExpressActionTest {
    private val pkg = """{"formatVersion":6,"id":"acme.marked","name":"Marked","version":"1.0.0",
        "catalogId":"${ExponentialUICatalog.catalogId}","express":{"actions":["log"]},
        "templates":{"main":{"components":[{"id":"root","component":"Text","text":"hi"}]}}}"""

    private class Rig(pkg: String, plan: (ExpressActionRequest) -> Result<ExpressActionPlan>) {
        val requests = ArrayList<ExpressActionRequest>()
        val batches = ArrayList<JsonValue>()
        val failed = ArrayList<String>()
        var after = 0
        val host = ExponentialHost(
            HostOptions(
                functions = mapOf(
                    Actions.BATCH_FUNCTION to { args, _ ->
                        batches.add(args["writes"]!!)
                        mapOf("ids" to listOf("r1"))
                    },
                ),
                packages = listOf(pkg),
                onActionFailed = { failed.add(it.message) },
                expressAction = { request ->
                    requests.add(request)
                    plan(request).map { p -> ExpressActionPlan(p.writes, p.sets) { after++ } }
                },
            ),
            CoroutineScope(Dispatchers.Unconfined),
        )

        init {
            host.receive(JsonValue.parse("""{"version":"1.0","applyTemplate":{"surfaceId":"s","packageId":"acme.marked","templateId":"main"}}"""), trusted = true)
        }

        suspend fun call(name: String, args: Map<String, JsonValue>): FunctionOutcome = host.callFunction(FunctionCallInfo("s", "root", name, args))
    }

    private val write = JsonValue.parse("""{"op":"upsert","kind":"Entry","data":{"hours":2},"newId":"0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"}""")

    private fun committed(): (ExpressActionRequest) -> Result<ExpressActionPlan> = {
        Result.success(ExpressActionPlan(listOf(write), listOf("/draft/open" to JsonValue.Bool(false))))
    }

    @Test
    fun aMarkedPressRunsTheEngineThenOneBatchTheSetsAndAfter() = runBlocking {
        val r = Rig(pkg, committed())
        assertNotNull(r.host.surface("s"))
        assertEquals(listOf("log"), r.host.expressActionsOf("s"))
        val out = r.call("actions_log", mapOf("hours" to JsonValue.Num(2.0)))
        assertNull(out.error)
        assertEquals(listOf(ExpressActionRequest("s", "acme.marked", "log", mapOf("hours" to JsonValue.Num(2.0)))), r.requests)
        assertEquals(listOf<JsonValue>(JsonValue.Arr(listOf(write))), r.batches)
        assertEquals(JsonValue.Bool(false), r.host.surface("s")!!.data["draft"]?.get("open"))
        assertEquals(1, r.after)
    }

    @Test
    fun aRefusalLandsNothingAndIsTheFailuresMessage() = runBlocking {
        val r = Rig(pkg) { Result.failure(IllegalStateException("Log more than 0 hours")) }
        val out = r.call("actions_log", emptyMap())
        assertEquals("Log more than 0 hours", out.error)
        assertEquals(listOf("Log more than 0 hours"), r.failed)
        assertTrue(r.batches.isEmpty())
        assertEquals(0, r.after)
    }

    @Test
    fun aPressNamingNoEngineActionFailsWithoutTheEngine() = runBlocking {
        val r = Rig(pkg, committed())
        val out = r.call("actions_other", emptyMap())
        assertEquals("no action other", out.error)
        assertTrue(r.requests.isEmpty())
    }

    @Test
    fun anEventNamingAnEngineActionIsThePress() {
        val r = Rig(pkg, committed())
        r.host.surfaceHost.onAction(SurfaceActionEvent("s", "press", "log", "root", JsonValue.Obj(mapOf("hours" to JsonValue.Num(1.0))), null, null))
        assertEquals(listOf("log"), r.requests.map { it.action })
        assertEquals(JsonValue.Num(1.0), r.requests.single().args["hours"])
        assertEquals(1, r.batches.size)
    }

    @Test
    fun anUnmarkedPackageKeepsItsPackageActions() {
        val r = Rig(pkg.replace(""""express":{"actions":["log"]},""", ""), committed())
        assertNull(r.host.expressActionsOf("s"))
    }
}
