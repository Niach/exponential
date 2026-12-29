package at.exponential.runner

import at.exponential.engine.ffi.Capability
import at.exponential.engine.ffi.Engine
import at.exponential.engine.ffi.EngineException
import at.exponential.engine.ffi.EngineHost
import at.exponential.engine.ffi.EngineIdentity
import at.exponential.engine.ffi.EngineProviders
import at.exponential.engine.ffi.Vault
import at.exponential.ui.json.JsonValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import java.io.File
import java.util.concurrent.Executors

object Fixtures {
    private fun read(name: String) = JsonValue.parse(File(System.getProperty("eengine.fixtures"), name).readText())
    fun runner() = read("runner.json")
    fun lifecycle() = read("lifecycle.json")

    /** The Photobook as it is before anyone signs it, and a photo it can lay out. */
    fun photobook(): String {
        val file = JsonValue.parse(File(System.getProperty("eengine.fixtures"), "../../../samples/apps/v7/photobook/package.json").readText())
        return JsonValue.Obj(file.obj!! - "hash" - "signature").json
    }

    /** The Photobook with a last action over the devices: a record, then a save, a toast and a screen. */
    fun photobookThatFinishes(): String {
        val file = JsonValue.parse(photobook()).obj!!
        val body = file["body"]!!.obj!!
        val port = { port: String, call: String, args: Map<String, String> -> mapOf("op" to "port", "port" to port, "call" to call, "args" to args) }
        val finish = JsonValue.of(
            mapOf(
                "params" to emptyList<String>(),
                "uses" to listOf("files", "ui"),
                "steps" to listOf(
                    mapOf("op" to "insert", "kind" to "Album", "fields" to mapOf("title" to "\"Autumn\"")),
                    port("files", "save", mapOf("name" to "\"page.txt\"", "text" to "\"one page\"")),
                    port("ui", "toast", mapOf("message" to "\"Saved\"", "tone" to "\"success\"")),
                    port("ui", "navigate", mapOf("screen" to "\"albums\"")),
                ),
            ),
        )
        val ui = JsonValue.Obj(body["ports"]!!["ui"]!!.obj!! + ("ops" to JsonValue.of(listOf("setSurface", "toast", "navigate"))))
        val ports = JsonValue.Obj(body["ports"]!!.obj!! + ("ui" to ui))
        val actions = JsonValue.Obj(body["actions"]!!.obj!! + ("finish" to finish))
        return JsonValue.Obj(file + ("body" to JsonValue.Obj(body + mapOf("ports" to ports, "actions" to actions)))).json
    }
    fun photo(): String = read("device-ports.json")["pdfCases"]!!.array!!.firstNotNullOf { it["blobs"]?.get("jpg1")?.string }
}

class MemoryVault : Vault {
    val values = HashMap<String, String>()
    override fun `read`(`key`: String): String? = values[key]
    override fun `write`(`key`: String, `value`: String) { values[key] = value }
    override fun `delete`(`key`: String) { values.remove(key) }
}

/** A capability's native answer (device-ports.json `nativeOutputSchema`); no answer = it fails. */
class FakeNative(private val id: String, var answer: String?) : Capability {
    var calls = 0
    override fun `name`() = id
    override fun `toolsJson`() = "[]"
    override fun `call`(`tool`: String, `argumentsJson`: String): String {
        calls += 1
        val value = answer ?: throw EngineException.Failure("failed", "The disk is full")
        return """{"structuredContent":$value}"""
    }
}

/** What the painter was asked to do, in order. */
class FakePainter : RunnerPainter {
    val ops = ArrayList<String>()
    val surfaces = HashMap<String, Pair<JsonValue, JsonValue?>>()
    var installed: JsonValue? = null

    override fun install(packageJson: String) {
        installed = JsonValue.parse(packageJson)
        ops.add("install")
    }

    override fun open(packageId: String, screen: String, params: Map<String, String>) {
        ops.add("open $screen ${params.toSortedMap()}")
    }

    override fun paint(surface: String, componentsJson: String, dataJson: String?) {
        surfaces[surface] = JsonValue.parse(componentsJson) to dataJson?.let(JsonValue::parse)
        ops.add("paint $surface")
    }

    override fun close(surface: String) {
        surfaces.remove(surface)
        ops.add("close $surface")
    }
}

/** A controller over the real Engine (the host dylib through JNA), painting into [painter]; main = inline. */
class Harness {
    val painter = FakePainter()
    val vault = MemoryVault()
    val photos = FakeNative("photos", """{"photos":[]}""")
    val files = FakeNative("files", """{"saved":true}""")
    /** VAPP-271: the app files the Engine writes and genUI's `app-file:` images read. */
    val blobs = RunnerBlobs(null)
    private val worker = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    val scope = CoroutineScope(SupervisorJob() + worker)
    private var ids = 0
    val controller = RunnerController(painter, { it.run() }, worker, scope) { "id-${++ids}" }

    fun engine(config: RunnerConfig): Engine = Engine(
        EngineHost("exported", "android", "phone", "en", null, config.network, null),
        EngineIdentity.Local(RunnerController.deviceId(vault)),
        EngineProviders(vault, controller.window, blobs = blobs, capabilities = listOf(photos, files, FakeNative("print", "{}"), FakeNative("share", "{}"))),
    )

    fun start(packageJson: String): Boolean {
        val config = RunnerConfig("at.acme.album", "Album", "1.0.0", at.exponential.engine.ffi.NetworkPolicy.OFF)
        return controller.start(BundleLoad.Ready(config, packageJson), blobs, ::engine)
    }
}

val ALBUM = """
{"formatVersion":6,"id":"acme.album","name":"Album","version":"1.0.0","catalogId":"https://ui.exponential.at/catalogs/core/v1",
 "functions":["records_*","app_navigate","photos_pick"],"sources":["records:*"],
 "records":{"note":{"title":"Note","schema":{"type":"object","properties":{"text":{"type":"string"}}}}},
 "capabilities":[{"id":"photos.read","why":"Pick the photos for an album."}],
 "screens":[{"template":"albums","title":"Albums"},{"template":"pages","title":"Pages"},{"template":"page","title":"Page","nav":false}],
 "templates":{"albums":{"components":[{"id":"root","component":"Text","text":"Albums"}]},"pages":{"components":[{"id":"root","component":"Text","text":"Pages"}]},
   "page":{"components":[{"id":"root","component":"Text","text":"Page"}]}}}
"""

/** A package without screens: the shell derives one, a plain launch opens it. */
val BARE = """
{"formatVersion":6,"id":"acme.bare","name":"Bare","version":"1.0.0","catalogId":"https://ui.exponential.at/catalogs/core/v1",
 "templates":{"main":{"components":[{"id":"root","component":"Text","text":"Hi"}]}}}
"""
