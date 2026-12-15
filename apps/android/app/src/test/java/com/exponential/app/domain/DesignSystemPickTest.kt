package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2772: design-systems.json `composerPick.pickCases` against [DesignSystemPick]. */
class DesignSystemPickTest {
    private val block: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("design-systems.json")).jsonObject.getValue("composerPick").jsonObject
    }

    private fun JsonObject.str(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    @Test
    fun `copy and none value are the fixture's`() {
        assertEquals(block.str("noneValue"), DesignSystemPick.NONE)
        val copy = block.getValue("copy").jsonObject
        assertEquals(copy.str("title"), DesignSystemPick.TITLE)
        assertEquals(copy.str("none"), DesignSystemPick.NONE_LABEL)
    }

    @Test
    fun `pickCases replay`() {
        val cases = block.getValue("pickCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val name = case.str("name")
            val systems = case.getValue("systems").jsonArray.map {
                val o = it.jsonObject
                DesignSystemPick.System(o.str("id")!!, o.str("name")!!, o.getValue("publishedVersion").jsonPrimitive.int)
            }
            val repository = (case["repository"] as? JsonObject)?.let { r ->
                when (r.str("state")) {
                    "none" -> DesignSystemPick.RepositoryOverride.None
                    "pinned" -> DesignSystemPick.RepositoryOverride.Pinned(r.str("designSystemId")!!, r.getValue("version").jsonPrimitive.int)
                    else -> DesignSystemPick.RepositoryOverride.Inherit
                }
            }
            val got = DesignSystemPick.composerPick(systems, case.str("teamDefault"), repository, case.str("picked"))
            val want = case.getValue("expected").jsonObject
            assertEquals(name, want.getValue("visible").jsonPrimitive.content.toBoolean(), got.visible)
            assertEquals(
                name,
                want.getValue("options").jsonArray.map { it.jsonObject.let { o -> DesignSystemPick.Option(o.str("value")!!, o.str("label")!!) } },
                got.options,
            )
            assertEquals(name, want.str("default"), got.default)
            assertEquals(name, want.str("value"), got.value)
            assertEquals(name, want.str("label"), got.label)
            assertEquals(name, want.str("send"), got.send)
        }
    }
}
