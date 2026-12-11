package com.exponential.app

import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag

/**
 * #EXP-2696: an app tab bar is THE genUI Tabs, whose tabs are `Role.Tab`
 * nodes named by their label (a count follows it) inside the row's test tag
 * [row]; the capture walks address one tab by row + label.
 */
fun genUiTab(row: String, label: String): SemanticsMatcher =
    hasAnyAncestor(hasTestTag(row)) and SemanticsMatcher("genUI tab \"$label\"") { node ->
        val role = node.config.getOrNull(SemanticsProperties.Role)
        val name = node.config.getOrNull(SemanticsProperties.ContentDescription)?.firstOrNull()
        role == Role.Tab && name != null && (name == label || name.startsWith("$label ") || name.startsWith("$label,"))
    }
