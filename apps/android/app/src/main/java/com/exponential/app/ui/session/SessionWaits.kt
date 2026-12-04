package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.domain.Dock
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.Waits
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.components.DockSheetBody
import com.exponential.app.ui.components.DockSheetFooter
import com.exponential.app.ui.components.DockSheetScope
import com.exponential.app.ui.markdown.LocalAppLinks
import com.exponential.app.ui.markdown.openHref
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

// #EXP-2443 (waits.json): THE "Waiting on" view on Android. The rows are
// resolved LIVE from the synced sessions, PRs and issues ([Waits.waitsView]
// over [AgentSessionViewModel.waitsSubjects]); the sheet body + footer are
// ONE genUI surface ([Waits.waitsSurface]) painted by the core catalog like
// ×4, and its events land here.

/** The session's waits: the live view, the sheet's state and its event handler. */
@Stable
internal class SessionWaits(
    /** `sessions.watching` minus the optimistically stopped ones. */
    val watches: List<SessionTree.Watching>,
    val view: Waits.View?,
    val query: String,
    val nowMs: Long,
    /** waits_toggle: the folded Sections the viewer opened or closed. */
    val openKinds: Map<String, Boolean>,
    val onEvent: (name: String, context: JsonObject?, payload: JsonObject?, close: (() -> Unit)?) -> Unit,
)

private fun str(o: JsonObject?, key: String) = (o?.get(key) as? JsonPrimitive)?.contentOrNull

private fun bool(o: JsonObject?, key: String) = (o?.get(key) as? JsonPrimitive)?.booleanOrNull

/** `16:30` today, else `Dec 5, 09:00`, in the viewer's own time. */
internal fun waitTimeLabel(at: String, nowMs: Long, zone: ZoneId = ZoneId.systemDefault(), locale: Locale = Locale.getDefault()): String? {
    val epoch = Waits.ms(at) ?: return null
    val date = Instant.ofEpochMilli(epoch).atZone(zone)
    val time = date.format(DateTimeFormatter.ofPattern("HH:mm", locale))
    return if (date.toLocalDate() == Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()) {
        time
    } else {
        "${date.format(DateTimeFormatter.ofPattern("MMM d", locale))}, $time"
    }
}

/** waits_toggle: a folded Section the viewer opened or closed keeps that state across re-renders. */
internal fun withOpenKinds(body: JsonObject, openKinds: Map<String, Boolean>): JsonObject {
    if (openKinds.isEmpty()) return body
    val children = body["children"] as? JsonArray ?: return body
    val patched = children.map { child ->
        val node = child as? JsonObject ?: return@map child
        val kind = str(node, "id")?.removePrefix("waits_section_")?.takeIf { str(node, "component") == "Section" && it != str(node, "id") }
        val open = kind?.let { openKinds[it] }
        val props = node["props"] as? JsonObject
        if (open == null || props == null || props["collapsible"] == null) {
            child
        } else {
            JsonObject(node + ("props" to JsonObject(props + ("open" to JsonPrimitive(open)))))
        }
    }
    return JsonObject(body + ("children" to JsonArray(patched)))
}

@Composable
internal fun rememberSessionWaits(
    viewModel: AgentSessionViewModel,
    session: SessionEntity?,
    sessionEnded: Boolean,
    nowMs: Long,
): SessionWaits {
    val subjects by viewModel.waitsSubjects.collectAsStateWithLifecycle()
    val stopped by viewModel.stoppedWatches.collectAsStateWithLifecycle()
    val sessionId = session?.id.orEmpty()
    var query by rememberSaveable(sessionId) { mutableStateOf("") }
    var expanded by rememberSaveable(sessionId) { mutableStateOf(listOf<String>()) }
    var openKinds by remember(sessionId) { mutableStateOf(mapOf<String, Boolean>()) }
    val watches = remember(session?.watching, sessionEnded, stopped) {
        if (sessionEnded) emptyList() else SessionTree.parseWatching(session?.watching).filter { it.id !in stopped }
    }
    val view = remember(watches, subjects, query, expanded, nowMs) {
        Waits.waitsView(
            Waits.Input(
                watches = watches.map { Waits.Watch(it.id, it.kind, it.subjectId, it.label, it.status, it.at, it.createdAt) },
                sessions = subjects.sessions,
                pullRequests = subjects.pullRequests,
                issues = subjects.issues,
                query = query,
                expanded = expanded,
                now = nowMs,
            ),
        )
    }
    val links = LocalAppLinks.current
    val uriHandler = LocalUriHandler.current
    val latestView by rememberUpdatedState(view)
    val latestSubjects by rememberUpdatedState(subjects)
    val latestLinks by rememberUpdatedState(links)
    val onEvent = remember(viewModel, uriHandler) {
        { name: String, context: JsonObject?, payload: JsonObject?, close: (() -> Unit)? ->
            // The renderer may carry a control's own value in the payload or merge it over the context.
            val value = str(payload, "value") ?: str(context, "value")
            val current = latestView
            fun open(id: String?) {
                val row = current?.sections?.flatMap { it.rows }?.firstOrNull { it.id == id } ?: return
                val target = row.target ?: return
                when (target.kind) {
                    "pr" -> {
                        val url = latestSubjects.prUrls[target.id]?.takeIf { it.isNotBlank() } ?: return
                        val handler = latestLinks
                        if (handler != null) handler.openHref(url) else runCatching { uriHandler.openUri(url) }
                    }
                    "session" -> {
                        close?.invoke()
                        latestLinks?.openHref("~/sessions/${target.id}")
                    }
                    else -> {
                        close?.invoke()
                        latestLinks?.openHref("~/issues/${row.identifier ?: target.id}")
                    }
                }
            }
            when (name) {
                Waits.Events.OPEN -> open(str(context, "id"))
                Waits.Events.MENU -> when (value) {
                    "open" -> open(str(context, "id"))
                    "stop" -> str(context, "id")?.let { viewModel.unwatch(listOf(it)) }
                }
                Waits.Events.SEARCH -> query = value.orEmpty()
                Waits.Events.MORE -> str(context, "kind")?.let { kind -> if (kind !in expanded) expanded = expanded + kind }
                Waits.Events.TOGGLE -> {
                    val kind = str(context, "kind")
                    val open = bool(payload, "open") ?: bool(context, "open")
                    if (kind != null && open != null) openKinds = openKinds + (kind to open)
                }
                Waits.Events.BULK -> {
                    val bulk = current?.bulk ?: current?.sections?.firstNotNullOfOrNull { it.bulk }
                    if (bulk != null) viewModel.unwatch(bulk.ids)
                }
            }
            Unit
        }
    }
    return SessionWaits(watches, view, query, nowMs, openKinds, onEvent)
}

/**
 * #EXP-2443 (waits.json THE SHEET): the `watches` card's sheet = THE waits
 * surface (Sections by kind, live rows, a ⋯ Menu per row) in the Dock
 * sheet's body, its bulk stop in the pinned footer; header meta = the total.
 */
@Composable
internal fun ColumnScope.WaitsSheet(waits: SessionWaits, scope: DockSheetScope, surfaceId: String) {
    val view = waits.view ?: return
    SideEffect { scope.meta = view.total.toString() }
    val surface = remember(view, waits.query, waits.nowMs, waits.openKinds) {
        val times = view.sections.flatMap { it.rows }.mapNotNull { row -> row.at?.let { at -> waitTimeLabel(at, waits.nowMs)?.let { row.id to it } } }.toMap()
        val built = Waits.waitsSurface(view, compact = false, times = times, query = waits.query)
        built.copy(body = withOpenKinds(built.body, waits.openKinds))
    }
    val close = scope.close
    DockSheetBody {
        Box(Modifier.fillMaxWidth().testTag(Dock.TestIds.WATCHES)) {
            CiSurface(
                surfaceId = surfaceId,
                tree = surface.body,
                modifier = Modifier.fillMaxWidth(),
                data = mapOf("waits_search" to JsonPrimitive(waits.query)),
            ) { name, context, payload -> waits.onEvent(name, context, payload, close) }
        }
    }
    surface.footer?.let { footer ->
        DockSheetFooter {
            CiSurface(
                surfaceId = "$surfaceId-footer",
                tree = footer,
                modifier = Modifier.fillMaxWidth(),
            ) { name, context, payload -> waits.onEvent(name, context, payload, close) }
        }
    }
}
