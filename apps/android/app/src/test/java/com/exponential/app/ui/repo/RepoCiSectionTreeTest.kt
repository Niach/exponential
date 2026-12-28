package com.exponential.app.ui.repo

import com.exponential.app.data.api.RepoCiSecret
import com.exponential.app.domain.RepoCi
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** #EXP-2532: [repoCiSectionTree] builds web's `repoCiSectionTree` (CI, then
 *  Secrets as its own Section of Rows, Add secret = the Section's action). */
class RepoCiSectionTreeTest {

    private fun JsonObject.id(): String? = (this["id"] as? JsonPrimitive)?.contentOrNull
    private fun JsonObject.component(): String? = (this["component"] as? JsonPrimitive)?.contentOrNull
    private fun JsonObject.kids(): List<JsonObject> = this["children"]?.jsonArray?.map { it.jsonObject } ?: emptyList()
    private fun JsonObject.props(): JsonObject = this["props"]?.jsonObject ?: JsonObject(emptyMap())
    private fun JsonObject.str(key: String): String? = (props()[key] as? JsonPrimitive)?.contentOrNull

    private val secrets = listOf(RepoCiSecret("NPM_TOKEN", "2026-11-12T10:00:00.000Z"), RepoCiSecret("SENTRY_AUTH", "2026-11-13T08:15:00.000Z"))

    @Test
    fun managerGetsTwoSectionsWithRowsAndAnAction() {
        val tree = repoCiSectionTree("github", emptyList(), emptyList(), secrets, githubStatuses = true, actionsRunners = false, manager = true)
        assertEquals("Stack", tree.component())
        assertEquals(listOf(RepoCi.TestIds.CI, RepoCi.TestIds.SECRETS), tree.kids().map { it.id() })
        val ci = tree.kids()[0]
        assertEquals(
            listOf("repo-ci-pipelines", "repo-ci-required-row", "repo-ci-github-statuses-row", "repo-ci-actions-runners-row", "repo-ci-pull-request-secrets-row"),
            ci.kids().map { it.id() },
        )
        val section = tree.kids()[1]
        assertEquals("Section", section.component())
        assertEquals(RepoCi.Copy.Secrets.TITLE, section.str("title"))
        assertEquals(2, section.props().getValue("count").jsonPrimitive.int)
        assertEquals(RepoCi.Copy.Secrets.ADD, section.str("actionLabel"))
        assertEquals("repo-ci-add-secret", section["on"]!!.jsonObject["action"]!!.jsonObject["event"]!!.jsonObject.getValue("name").jsonPrimitive.content)
        assertEquals(listOf("Row", "Row"), section.kids().map { it.component() })
        val delete = section.kids()[0]["slots"]!!.jsonObject["trailing"]!!.jsonObject
        assertEquals(listOf("Delete", "ghost", "sm"), listOf(delete.str("label"), delete.str("variant"), delete.str("size")))
    }

    @Test
    fun memberWithoutSecretsAndLoading() {
        val tree = repoCiSectionTree("ecode", emptyList(), emptyList(), emptyList(), githubStatuses = false, actionsRunners = false, manager = false)
        val section = tree.kids()[1]
        assertEquals(setOf("title"), section.props().keys)
        assertNull(section["on"])
        assertEquals(listOf("repo-ci-secrets-empty"), section.kids().map { it.id() })
        val loading = repoCiSectionTree("ecode", emptyList(), emptyList(), null, githubStatuses = false, actionsRunners = false, manager = true)
        assertEquals(listOf(RepoCi.TestIds.CI), loading.kids().map { it.id() })
    }

    /** #EXP-2861: pull request secrets go on only in the web app; here the switch is disabled while off. */
    @Test
    fun pullRequestSecretsOnlyGoOffHere() {
        fun disabled(on: Boolean): Boolean {
            val tree = repoCiSectionTree("github", emptyList(), emptyList(), secrets, githubStatuses = false, actionsRunners = false, manager = true, pullRequestSecrets = on)
            val row = tree.kids()[0].kids().first { it.id() == "repo-ci-pull-request-secrets-row" }
            return row.kids()[0].props().getValue("disabled").jsonPrimitive.content.toBoolean()
        }
        assertEquals(true, disabled(false))
        assertEquals(false, disabled(true))
        val tree = repoCiSectionTree("github", emptyList(), emptyList(), secrets, githubStatuses = false, actionsRunners = false, manager = true)
        val statuses = tree.kids()[0].kids().first { it.id() == "repo-ci-github-statuses-row" }
        assertEquals("false", statuses.kids()[0].props().getValue("disabled").jsonPrimitive.content)
    }
}
