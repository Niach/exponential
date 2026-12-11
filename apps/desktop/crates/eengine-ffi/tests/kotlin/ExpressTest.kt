// #VAPP-317: App Express's engine (eengine-core) through the Kotlin binding
// (JNA on the JVM; Android links the same bindings). Replays every
// packages/eengine/fixtures/express-*.json case the way the Rust, wasm and
// Swift replayers do: build the request from the case, compare with `expect`.
//   bash apps/desktop/crates/eengine-ffi/run-binding-tests.sh kotlin
package tests.express

import at.exponential.engine.ffi.*
import java.io.File
import java.math.BigDecimal
import kotlin.system.exitProcess

var failures = 0
var checks = 0

fun check(ok: Boolean, message: () -> String) {
    checks += 1
    if (!ok) {
        failures += 1
        println("FAIL: ${message()}")
    }
}

/** A JSON number kept exactly (ids, i64 bounds, hashes never pass through a Double). */
class Num(val text: String) {
    private val n = BigDecimal(text)
    override fun equals(other: Any?) = other is Num && n.compareTo(other.n) == 0
    override fun hashCode() = n.stripTrailingZeros().hashCode()
    override fun toString() = text
}

// A tiny JSON reader/writer (no library on the test classpath): Map (insertion
// order) / List / String / Num / Boolean / null. Map equality ignores order.
object Json {
    fun parse(text: String): Any? = Parser(text).value()
    fun write(v: Any?): String = StringBuilder().also { emit(v, it) }.toString()

    private fun emit(v: Any?, sb: StringBuilder) {
        when (v) {
            null -> sb.append("null")
            is String -> { sb.append('"'); for (c in v) when (c) { '"' -> sb.append("\\\""); '\\' -> sb.append("\\\\"); '\n' -> sb.append("\\n"); '\r' -> sb.append("\\r"); '\t' -> sb.append("\\t"); else -> if (c < ' ') sb.append(String.format("\\u%04x", c.code)) else sb.append(c) }; sb.append('"') }
            is Boolean, is Num -> sb.append(v)
            is Int, is Long -> sb.append(v)
            is Map<*, *> -> { sb.append('{'); var first = true; for ((k, x) in v) { if (!first) sb.append(','); first = false; emit(k as String, sb); sb.append(':'); emit(x, sb) }; sb.append('}') }
            is List<*> -> { sb.append('['); var first = true; for (x in v) { if (!first) sb.append(','); first = false; emit(x, sb) }; sb.append(']') }
            else -> error("not JSON: $v")
        }
    }

    private class Parser(val s: String) {
        var i = 0
        fun ws() { while (i < s.length && s[i].isWhitespace()) i++ }
        fun value(): Any? {
            ws()
            return when (s[i]) {
                '{' -> { i++; val m = LinkedHashMap<String, Any?>(); ws(); if (s[i] == '}') { i++; return m }; while (true) { ws(); val k = str(); ws(); i++; m[k] = value(); ws(); if (s[i] == ',') { i++; continue }; i++; return m } }
                '[' -> { i++; val l = ArrayList<Any?>(); ws(); if (s[i] == ']') { i++; return l }; while (true) { l.add(value()); ws(); if (s[i] == ',') { i++; continue }; i++; return l } }
                '"' -> str()
                't' -> { i += 4; true }
                'f' -> { i += 5; false }
                'n' -> { i += 4; null }
                else -> { val start = i; while (i < s.length && (s[i].isDigit() || s[i] in "+-.eE")) i++; Num(s.substring(start, i)) }
            }
        }
        fun str(): String {
            i++
            val sb = StringBuilder()
            while (s[i] != '"') {
                if (s[i] == '\\') { i++; when (s[i]) { 'n' -> sb.append('\n'); 't' -> sb.append('\t'); 'r' -> sb.append('\r'); 'b' -> sb.append('\b'); 'f' -> sb.append('\u000c'); 'u' -> { sb.append(s.substring(i + 1, i + 5).toInt(16).toChar()); i += 4 }; else -> sb.append(s[i]) }; i++ } else { sb.append(s[i]); i++ }
            }
            i++
            return sb.toString()
        }
    }
}

@Suppress("UNCHECKED_CAST")
fun obj(v: Any?) = v as Map<String, Any?>
@Suppress("UNCHECKED_CAST")
fun list(v: Any?) = (v as List<Any?>?) ?: emptyList()
fun parse(text: String) = obj(Json.parse(text))

/** Every key of `expect` matches the answer (`state: "unchanged"` = no state). */
fun matches(id: String, got: Map<String, Any?>, expect: Map<String, Any?>) {
    for ((k, want) in expect) {
        if (k == "state" && want == "unchanged") check(!got.containsKey("state")) { "$id: state changed" }
        else check(got[k] == want) { "$id: $k: got ${Json.write(got[k])}, want ${Json.write(want)}" }
    }
}

/** The fixture's `base` with a case's `body` merged in (sections by name; `invariants` appended, `[]` clears). */
fun merged(base: Map<String, Any?>, body: Any?): Map<String, Any?> {
    val b = LinkedHashMap(base)
    for ((k, v) in obj(body ?: emptyMap<String, Any?>())) {
        if (k == "invariants") b[k] = if (list(v).isEmpty()) emptyList<Any?>() else list(b[k]) + list(v)
        else b[k] = LinkedHashMap(obj(b[k] ?: emptyMap<String, Any?>())).also { it.putAll(obj(v)) }
    }
    return b
}

fun sortedDiags(v: Any?) = list(v).sortedWith(compareBy({ obj(it)["code"] as String }, { obj(it)["path"] as String }))

fun fixture(dir: File, name: String) = parse(File(dir, name).readText())

fun main(args: Array<String>) {
    val dir = File(args.getOrElse(0) { "packages/eengine/fixtures" })
    check(expressEngine() == 1uL) { "engine 1" }

    // express-package: envelope refusals
    for (c in list(fixture(dir, "express-package.json")["envelopeCases"]).map(::obj)) {
        val kinds = c["hostPortKinds"] ?: listOf("seq", "app")
        matches(c["id"] as String, parse(expressLoad(Json.write(c["package"]), Json.write(kinds))), obj(c["expect"]))
    }

    // express-grammar: the lowered IR loads
    for (c in list(fixture(dir, "express-grammar.json")["cases"]).map(::obj)) {
        val got = parse(expressParseIr(Json.write(obj(c["ir"])["body"])))
        check(got == mapOf("ok" to true)) { "${c["id"]}: ${Json.write(got)}" }
    }

    // express-values: Decimal and CEL
    val values = fixture(dir, "express-values.json")
    for (c in list(values["decimalCases"]).map(::obj)) {
        val got = parse(expressDecimal(c["a"] as String, c["op"] as String, c["b"] as String))
        val want = if (c.containsKey("value")) mapOf("value" to c["value"]) else mapOf("error" to c["error"])
        check(got == want) { "${c["id"]}: ${Json.write(got)}" }
    }
    for (c in list(values["celCases"]).map(::obj)) {
        val id = c["id"] as String
        val got = parse(expressEval(Json.write(mapOf("records" to values["shapes"], "expr" to c["expr"], "env" to c["env"]))))
        val exp = obj(c["expect"])
        if (exp.containsKey("error")) check(got == mapOf("error" to exp["error"])) { "$id: ${Json.write(got)}" }
        else {
            check(got["value"] == exp["value"]) { "$id: ${Json.write(got)}" }
            check((got["type"] as String).removeSuffix("?") == (exp["type"] as String).removeSuffix("?")) { "$id: type ${got["type"]}" }
        }
    }

    // express-check: the checker's verdicts
    val chk = fixture(dir, "express-check.json")
    val base = obj(chk["base"])
    var n = 0
    for (name in listOf("typeCases", "totalityCases", "portCases", "labelCases", "syncCases")) {
        for (c in list(chk[name]).map(::obj)) {
            n++
            val req = linkedMapOf("body" to merged(base, c["body"]), "portKinds" to chk["portKinds"])
            for (k in listOf("uses", "installed", "grants")) if (c.containsKey(k)) req[k] = c[k]
            val want = LinkedHashMap(obj(c["expect"]))
            for (k in listOf("errors", "refused", "warnings")) if (want.containsKey(k)) want[k] = sortedDiags(want[k])
            val got = parse(expressCheck(Json.write(req)))
            check(got == want) { "${c["id"]}: ${Json.write(got)}, want ${Json.write(want)}" }
        }
    }
    check(n > 60) { "check cases: $n" }

    // express-actions: one transaction per action, the ports answering the recorded inputs
    val acts = fixture(dir, "express-actions.json")
    val actionBase = LinkedHashMap(base)
    actionBase["ports"] = LinkedHashMap(obj(base["ports"])).also { it.putAll(obj(acts["extraPorts"])) }
    actionBase["actions"] = LinkedHashMap(obj(base["actions"])).also { it.putAll(obj(acts["extraActions"])) }
    for (c in list(acts["cases"]).map(::obj)) {
        val id = c["id"] as String
        val inputs = list(c["inputs"]).map(::obj)
        var next = 0
        val ports = object : ExpressPorts {
            override fun `call`(`package`: String, `port`: String, `op`: String, `argsJson`: String): PortAnswer {
                val i = inputs.getOrNull(next++) ?: return PortAnswer.Error("no recorded input for $port.$op").also { check(false) { "$id: no recorded input for $port.$op" } }
                check(i["port"] == port && i["op"] == op && i["args"] == Json.parse(argsJson)) { "$id: input $port.$op $argsJson" }
                return if (i.containsKey("error")) PortAnswer.Error(i["error"] as String) else PortAnswer.Result(Json.write(i["result"]))
            }
        }
        val req = mapOf("package" to acts["package"], "body" to merged(actionBase, c["body"]), "portKinds" to chk["portKinds"], "state" to c["state"], "invocation" to c["invocation"])
        val got = parse(expressRun(Json.write(req), ports))
        matches(id, got, obj(c["expect"]))
        if (got["outcome"] == "committed") check(next == inputs.size) { "$id: every input consumed ($next of ${inputs.size})" }
    }

    // express-actions: cross-app calls run inside the caller's transaction (no recorded inputs)
    for (c in list(acts["crossAppCases"]).map(::obj)) {
        val id = c["id"] as String
        val imports = obj(c["imports"]).mapValues { (_, i) -> LinkedHashMap(obj(i)).also { if (it["body"] == "base") it["body"] = actionBase } }
        val none = object : ExpressPorts {
            override fun `call`(`package`: String, `port`: String, `op`: String, `argsJson`: String): PortAnswer {
                check(false) { "$id: no recorded input for $port.$op" }
                return PortAnswer.Error("no recorded input")
            }
        }
        val req = mapOf("package" to c["callerPackage"], "body" to acts["crossAppBody"], "portKinds" to chk["portKinds"], "state" to c["state"], "imports" to imports, "invocation" to c["invocation"])
        matches(id, parse(expressRun(Json.write(req), none)), obj(c["expect"]))
    }

    // express-log: CVE, state roots, entry hashes
    val log = fixture(dir, "express-log.json")
    check(expressEmptyRoot() == log["emptyRoot"]) { "emptyRoot" }
    for (c in list(log["cveCases"]).map(::obj)) check(expressCveHex(Json.write(c["value"])) == c["hex"]) { "${c["id"]}: cve" }
    for (c in list(log["rootCases"]).map(::obj)) {
        val got = parse(expressRoot(Json.write(c["records"])))
        check(got == mapOf("leaves" to c["leaves"], "root" to c["root"])) { "${c["id"]}: ${Json.write(got)}" }
    }
    for (c in list(log["entryCases"]).map(::obj)) check(expressEntryHash(Json.write(c["entry"])) == obj(c["entry"])["hash"]) { "${c["id"]}: entry hash" }

    // #VAPP-324 express-host: a synced format 7 app's boundary (view, state, changes, stored kinds)
    val host = fixture(dir, "express-host.json")
    for (c in list(host["viewCases"]).map(::obj)) {
        val got = parse(expressHostView(Json.write(c["envelope"])))
        check(got == c["expect"]) { "${c["id"]}: view ${Json.write(got)}" }
    }
    for (c in list(host["stateCases"]).map(::obj)) {
        val got = parse(expressHostState(Json.write(mapOf("body" to host["body"], "rows" to c["rows"]))))
        check(got == c["expect"]) { "${c["id"]}: state ${Json.write(got)}" }
    }
    for (c in list(host["changeCases"]).map(::obj)) {
        val got = parse(expressHostChanges(Json.write(mapOf("app" to host["app"], "body" to host["body"], "rows" to c["rows"], "post" to c["post"]))))
        check(got == c["expect"]) { "${c["id"]}: changes ${Json.write(got)}" }
    }
    for (c in list(host["argsCases"]).map(::obj)) {
        val got = parse(expressHostArgs(Json.write(mapOf("body" to host["body"], "action" to c["action"], "args" to c["args"], "inputs" to c["inputs"], "rows" to c["rows"]))))
        check(got == c["expect"]) { "${c["id"]}: args ${Json.write(got)}" }
    }
    // #VAPP-340: the `exponential` port: the kinds a synced host serves, a call → its function, the outbox → ui + calls
    check(parse(expressHostPortKinds()).keys == list(host["servedKinds"]).filter { it != "ui" }.toSet()) { "portKinds ${expressHostPortKinds().take(80)}" }
    for (c in list(host["portCallCases"]).map(::obj)) {
        val got = parse(expressHostPortCall(Json.write(mapOf("body" to host["portBody"], "port" to c["port"], "op" to c["op"], "args" to c["args"]))))
        check(got == c["expect"]) { "${c["id"]}: portCall ${Json.write(got)}" }
    }
    for (c in list(host["outboxCases"]).map(::obj)) {
        val got = parse(expressHostOutbox(Json.write(mapOf("body" to host["portBody"], "outbox" to c["outbox"]))))
        check(got == c["expect"]) { "${c["id"]}: outbox ${Json.write(got)}" }
    }
    for (c in list(host["storedKindCases"]).map(::obj)) {
        check(expressHostStoredKind(c["kind"] as String, list(c["stored"]).map { it as String }) == c["expect"]) { "storedKind ${c["kind"]}" }
    }
    check(runCatching { expressHostState("{\"rows\": 1}") }.exceptionOrNull() is EngineException.Invalid) { "malformed host state" }

    // #VAPP-347 express-events: an app's events on the team log, every section through `expressEvents`.
    val ev = fixture(dir, "express-events.json")
    fun events(req: Map<String, Any?>): Any? = Json.parse(expressEvents(Json.write(req)))
    check(events(mapOf("fn" to "limits")) == ev["limits"]) { "events limits" }
    for (c in list(ev["nameCases"]).map(::obj)) {
        val a = list(c["args"])
        val fn = c["fn"] as String
        val req = when (fn) {
            "appEventName" -> mapOf("fn" to "names", "slug" to a[0], "name" to a[1])
            "recordEventName" -> mapOf("fn" to "names", "slug" to a[0], "op" to a[1])
            "hookEventName" -> mapOf("fn" to "names", "slug" to a[0], "hook" to a[1])
            else -> mapOf("fn" to "names", "appId" to a[0])
        }
        check(obj(events(req))[fn] == c["expect"]) { "events name $fn" }
    }
    for (c in list(ev["declareCases"]).map(::obj)) {
        val got = events(mapOf("fn" to "decls", "body" to c["body"]))
        check(got == c["expect"]) { "${c["id"]}: decls ${Json.write(got)}" }
    }
    for (c in list(ev["emitCases"]).map(::obj)) {
        val emit = obj(c["emit"])
        val got = events(mapOf("fn" to "emit", "slug" to c["slug"], "body" to c["body"], "name" to emit["name"], "payload" to emit["payload"]))
        check(got == c["expect"]) { "${c["id"]}: emit ${Json.write(got)}" }
    }
    for (c in list(ev["descriptorCases"]).map(::obj)) {
        val got = events(mapOf("fn" to "descriptors", "slug" to c["slug"], "body" to c["body"]))
        check(got == c["expect"]) { "${c["id"]}: descriptors ${Json.write(got)}" }
    }
    for (c in list(ev["patternCases"]).map(::obj)) {
        val got = events(mapOf("fn" to "pattern", "pattern" to c["pattern"], "name" to c["name"], "slug" to c["slug"]))
        check(got == mapOf("matches" to c["expect"])) { "pattern ${c["pattern"]} ~ ${c["name"]}: ${Json.write(got)}" }
    }
    for (c in list(ev["matchCases"]).map(::obj)) {
        val got = events(mapOf("fn" to "match", "app" to mapOf("slug" to c["slug"]), "body" to c["body"], "event" to c["event"], "params" to c["params"]))
        check(got == c["expect"]) { "${c["id"]}: match ${Json.write(got)}" }
    }
    for (c in list(ev["replayCases"]).map(::obj)) {
        val got = events(mapOf("fn" to "replay", "app" to mapOf("slug" to c["slug"]), "body" to c["body"], "cursor" to c["cursor"], "events" to c["events"]))
        check(got == c["expect"]) { "${c["id"]}: replay ${Json.write(got)}" }
    }
    check(runCatching { expressEvents("{\"fn\": \"nope\"}") }.exceptionOrNull() is EngineException.Invalid) { "unknown events fn" }

    // A malformed request is an EngineError, never a crash.
    check(runCatching { expressCheck("{}") }.exceptionOrNull() is EngineException.Invalid) { "malformed check" }

    println("express: $checks checks, $failures failures")
    if (failures > 0) exitProcess(1)
}
