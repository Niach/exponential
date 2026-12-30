package com.exponential.app.ui.apps

import at.exponential.engine.ffi.ExpressPorts
import at.exponential.engine.ffi.PortAnswer
import java.io.File
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test

/**
 * #VAPP-340: Android serves the `exponential` port to format 7 apps, the
 * web's `express-run-ports.test.ts` cases: a call is gated BEFORE the
 * commit, run after it, before the ui effects; a refusal lands nothing; a
 * failed call skips the ui effects; a `read` answers during the run (the
 * replay), each one gated and run once, in order. Over a scripted engine,
 * then (when the host library is built) the real one on express-host.json's
 * `portEnvelope` (a converted linear-sync-shaped app).
 */
class AppExpressPortsTest {
    private val app = "0b5c9a52-6f43-4c1e-9a8e-2f7c2d1e3a41"
    private val device = "4b3c2d1e-0f9a-4b8c-8d7e-6f5a4b3c2d1e"
    private val inputs = AppExpress.RunInputs(1_796_292_000_000, "ab".repeat(32), "android")

    private fun obj(text: String): JsonObject = Json.parseToJsonElement(text).jsonObject

    /** The engine's host functions, scripted: [run] = the run (it may call the ports), [outbox] = `hostOutbox`'s answer. */
    private class FakeEngine(
        val outbox: String = """{"ui":[],"calls":[]}""",
        val run: (ExpressPorts) -> String = { COMMITTED },
    ) : AppExpress.Engine {
        var runs = 0
        val requests = mutableListOf<JsonObject>()

        override fun portKinds(): String = """{"exponential":{"ops":{}}}"""
        override fun state(requestJson: String): String = "{}"
        override fun args(requestJson: String): String = Json.parseToJsonElement(requestJson).jsonObject["args"].toString()
        override fun run(requestJson: String, ports: ExpressPorts): String {
            runs += 1
            requests += Json.parseToJsonElement(requestJson).jsonObject
            return run(ports)
        }
        override fun changes(requestJson: String): String = """{"changes":[{"op":"insert","kind":"Run","id":"r1","data":{"device":"d1"}}]}"""
        override fun portCall(requestJson: String): String {
            val r = Json.parseToJsonElement(requestJson).jsonObject
            val op = r["op"]!!.jsonPrimitive.content
            if (op == "issues.explode") return """{"error":"opUnknown"}"""
            return buildJsonObject { put("function", "exponential_" + op.replaceFirst('.', '_')); put("args", r["args"]!!) }.toString()
        }
        override fun outbox(requestJson: String): String = outbox

        companion object {
            const val COMMITTED = """{"outcome":"committed","state":{},"outbox":[]}"""
        }
    }

    private val projected = AppExpress.Projected(
        envelope = Json.parseToJsonElement("""{"id":"acme-linear-sync","body":{"ports":{}}}""").jsonObject,
        viewJson = "{}",
        engineBody = JsonObject(emptyMap()),
        actions = listOf("start", "count"),
    )

    /** The host's side: the log of gates, commits, calls and (on success) the ui effects. */
    private class Harness(val refuse: String? = null, val callError: String? = null) {
        val log = mutableListOf<String>()
        val commits = mutableListOf<List<JsonObject>>()
        val called = mutableListOf<AppExpress.HostCall>()
        val deps = AppExpress.RunDeps(
            gate = { c ->
                log += "gate:${c.function}"
                refuse
            },
            call = { c ->
                log += "call:${c.function}"
                called += c
                callError?.let { error(it) }
                if (c.function == "exponential_issues_list") Json.parseToJsonElement("""{"issues":[],"total":0}""") else Json.parseToJsonElement("""{"id":"s1"}""")
            },
            commit = { writes ->
                log += "commit"
                commits += writes
            },
        )

        fun land(result: Result<AppExpress.Planned>): Result<AppExpress.Planned> = result.onSuccess { p ->
            for ((path, _) in p.sets) log += "ui:setSurface:$path"
            for ((message, _) in p.toasts) log += "ui:toast:$message"
        }.onFailure { log += "failed" }
    }

    private fun run(engine: AppExpress.Engine, h: Harness, action: String = "start", args: JsonObject = obj("""{"device":"$device"}"""), proj: AppExpress.Projected = projected) =
        h.land(runBlocking { AppExpress.run(app, proj, emptyList(), action, args, inputs, h.deps, engine) })

    private val startOutbox = """{"ui":[{"op":"toast","args":{"message":"Started","tone":"info"}}],"calls":[{"function":"exponential_sessions_send","args":{"deviceId":"$device","text":"Sync Linear now"},"key":"k1"}]}"""

    @Test
    fun `start gates the call before the commit, runs it after, then the toast`() {
        val engine = FakeEngine(outbox = startOutbox)
        val h = Harness()
        val result = run(engine, h)
        assertTrue(result.exceptionOrNull()?.message, result.isSuccess)
        assertEquals(listOf("gate:exponential_sessions_send", "commit", "call:exponential_sessions_send", "ui:toast:Started"), h.log)
        assertEquals(listOf(AppExpress.HostCall("exponential_sessions_send", obj("""{"deviceId":"$device","text":"Sync Linear now"}"""))), h.called)
        assertEquals(listOf(listOf(obj("""{"op":"upsert","kind":"Run","data":{"device":"d1"},"newId":"r1"}"""))), h.commits)
        assertEquals(h.called, result.getOrThrow().calls)
        // Every run carries the served kinds.
        assertEquals(obj("""{"exponential":{"ops":{}}}"""), engine.requests.single()["portKinds"])
    }

    @Test
    fun `a refused call lands nothing`() {
        val h = Harness(refuse = "exponential_sessions_send was not allowed")
        val result = run(FakeEngine(outbox = startOutbox), h)
        assertEquals("exponential_sessions_send was not allowed", result.exceptionOrNull()?.message)
        assertEquals(listOf("gate:exponential_sessions_send", "failed"), h.log)
        assertEquals(emptyList<List<JsonObject>>(), h.commits)
        assertEquals(emptyList<AppExpress.HostCall>(), h.called)
    }

    @Test
    fun `a failed call is the action's failure and skips the ui effects`() {
        val h = Harness(callError = "Device is offline")
        val result = run(FakeEngine(outbox = startOutbox), h)
        assertEquals("Device is offline", result.exceptionOrNull()?.message)
        assertEquals(listOf("gate:exponential_sessions_send", "commit", "call:exponential_sessions_send", "failed"), h.log)
    }

    @Test
    fun `an unserved port in the outbox lands nothing`() {
        val h = Harness()
        val result = run(FakeEngine(outbox = """{"error":"portUnavailable","port":"http"}"""), h)
        assertEquals("portUnavailable", result.exceptionOrNull()?.message)
        assertEquals(listOf("failed"), h.log)
    }

    @Test
    fun `a drawn seq number lands nothing and says so`() {
        val h = Harness()
        val result = run(FakeEngine { """{"outcome":"committed","state":{"${'$'}seq":[{"name":"n","next":2}]},"outbox":[]}""" }, h)
        assertEquals("This app can't give out numbers yet.", result.exceptionOrNull()?.message)
        assertEquals(listOf("failed"), h.log)
    }

    /** Two reads; a run without both answers rolls back (as the engine does on a port error). */
    private fun readingEngine(seen: MutableList<List<String>>) = FakeEngine(outbox = """{"ui":[{"op":"toast","args":{"message":"Counted"}}],"calls":[]}""") { ports ->
        val answers = listOf("sync", "linear").map { search ->
            ports.call("acme-linear-sync", "exponential", "issues.list", """{"search":"$search","limit":5}""")
        }
        seen += answers.map { a -> if (a is PortAnswer.Result) "result" else (a as PortAnswer.Error).message }
        if (answers.all { it is PortAnswer.Result }) FakeEngine.COMMITTED else """{"outcome":"rolledBack","code":"portFailed"}"""
    }

    @Test
    fun `reads answer during the run, each one gated and run once, in order`() {
        val seen = mutableListOf<List<String>>()
        val engine = readingEngine(seen)
        val h = Harness()
        val result = run(engine, h, action = "count", args = JsonObject(emptyMap()))
        assertTrue(result.exceptionOrNull()?.message, result.isSuccess)
        assertEquals(3, engine.runs)
        assertEquals(listOf(listOf("pending", "pending"), listOf("result", "pending"), listOf("result", "result")), seen)
        assertEquals(
            listOf(
                AppExpress.HostCall("exponential_issues_list", obj("""{"search":"sync","limit":5}""")),
                AppExpress.HostCall("exponential_issues_list", obj("""{"search":"linear","limit":5}""")),
            ),
            h.called,
        )
        assertEquals(listOf("gate:exponential_issues_list", "call:exponential_issues_list", "gate:exponential_issues_list", "call:exponential_issues_list", "commit", "ui:toast:Counted"), h.log)
        // The replays run with the same invocation (now, rand, args).
        assertEquals(1, engine.requests.map { it["invocation"] }.toSet().size)
    }

    @Test
    fun `a refused read lands nothing`() {
        val h = Harness(refuse = "exponential_issues_list was not allowed")
        val engine = readingEngine(mutableListOf())
        val result = run(engine, h, action = "count", args = JsonObject(emptyMap()))
        assertEquals("exponential_issues_list was not allowed", result.exceptionOrNull()?.message)
        assertEquals(1, engine.runs)
        assertEquals(emptyList<AppExpress.HostCall>(), h.called)
        assertEquals(emptyList<List<JsonObject>>(), h.commits)
    }

    @Test
    fun `an op the kind has not answers its error, nothing is gated`() {
        val engine = FakeEngine { ports ->
            val a = ports.call("p", "exponential", "issues.explode", "{}")
            """{"outcome":"rolledBack","code":"${(a as PortAnswer.Error).message}"}"""
        }
        val h = Harness()
        assertEquals("opUnknown", run(engine, h).exceptionOrNull()?.message)
        assertEquals(listOf("failed"), h.log)
    }

    @Test
    fun `a run that never settles stops after 32 reads`() {
        val engine = FakeEngine { ports ->
            var i = 0
            while (ports.call("p", "exponential", "issues.list", """{"limit":$i}""") is PortAnswer.Result) i++
            """{"outcome":"rolledBack","code":"portFailed"}"""
        }
        val h = Harness()
        assertEquals("portFailed", run(engine, h).exceptionOrNull()?.message)
        assertEquals(AppExpress.MAX_PORT_READS, h.called.size)
        assertEquals(AppExpress.MAX_PORT_READS + 1, engine.runs)
        assertEquals(emptyList<List<JsonObject>>(), h.commits)
    }

    // The real engine (the host library), on the converted linear-sync app.

    private fun engine() {
        val dir = System.getProperty("jna.library.path").orEmpty()
        assumeTrue("the Engine's host library", listOf("dylib", "so").any { File(dir, "libeengine_ffi.$it").exists() })
    }

    private fun linearSync(): AppExpress.Projected =
        AppExpress.project(obj(File(System.getProperty("exponential.apps.expressHost")!!).readText())["portEnvelope"].toString()).getOrThrow()

    @Test
    fun `the view lets screens call the declared exponential ops`() {
        engine()
        val view = obj(linearSync().viewJson)
        assertEquals("[\"records_*\",\"exponential_issues_list\",\"exponential_sessions_send\"]", view["functions"].toString())
    }

    @Test
    fun `the real engine runs start through the exponential port`() {
        engine()
        val h = Harness()
        val result = run(AppExpress.FfiEngine, h, proj = linearSync())
        assertTrue(result.exceptionOrNull()?.message, result.isSuccess)
        assertEquals(listOf("gate:exponential_sessions_send", "commit", "call:exponential_sessions_send", "ui:toast:Started"), h.log)
        val call = h.called.single()
        assertEquals("Sync Linear now", (call.args["text"] as JsonPrimitive).content)
        assertTrue(call.args.containsKey("deviceId"))
        val write = h.commits.single().single()
        assertEquals("Run", write["kind"]!!.jsonPrimitive.content)
    }

    @Test
    fun `the real engine replays reads in order`() {
        engine()
        val h = Harness()
        val result = run(AppExpress.FfiEngine, h, action = "count", args = JsonObject(emptyMap()), proj = linearSync())
        assertTrue(result.exceptionOrNull()?.message, result.isSuccess)
        assertEquals(
            listOf(
                AppExpress.HostCall("exponential_issues_list", obj("""{"search":"sync","limit":5}""")),
                AppExpress.HostCall("exponential_issues_list", obj("""{"search":"linear","limit":5}""")),
            ),
            h.called,
        )
        assertEquals("ui:toast:Counted", h.log.last())
    }

    @Test
    fun `plan without the port's io refuses a read`() {
        engine()
        val out = AppExpress.plan(app, linearSync(), emptyList(), "count", JsonObject(emptyMap()), inputs)
        assertEquals("portUnavailable", out.exceptionOrNull()?.message)
    }
}
