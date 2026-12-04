package com.exponential.app.ui.components

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.LocalReduceMotion
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis

// #EXP-1832 (fixtures/sidebar-folders.json): the member's folders, READ-ONLY on
// the phone (the board pickers, the board menu). A folder row
// is the list's own row with the folder glyph, its name, the count while
// folded and the fold chevron (web `sidebar-folders.tsx`, the IDE's sidebar,
// iOS); a press folds it, it never navigates. Its items sit one tree level in
// under the tree guides. #EXP-2109: the Teams tab draws the same folder row
// with its menu.

/** A folder row's leading glyph (muted, like web's `ui-folder`). */
@Composable
fun SidebarFolderGlyph(size: Dp = 18.dp, modifier: Modifier = Modifier) {
    Icon(
        ExpIcons.uiFolder,
        contentDescription = null,
        modifier = modifier.size(size),
        tint = Color.White.copy(alpha = TextEmphasis.Secondary),
    )
}

/** A folder row's trailing: the item count while folded, then the chevron
 *  (right = folded, down = open). */
@Composable
fun SidebarFolderTrailing(
    open: Boolean,
    count: Int,
    modifier: Modifier = Modifier,
    /** A team row wears the chevron alone. */
    showCount: Boolean = true,
) {
    val turn by animateFloatAsState(if (open) 90f else 0f, Motion.standard(LocalReduceMotion.current), label = "fold")
    Row(
        modifier = modifier.testTag(if (open) "sidebar-folder-open" else "sidebar-folder-closed"),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (!open && showCount) {
            Text(
                count.toString(),
                style = MaterialTheme.typography.bodySmall,
                color = Color.White.copy(alpha = TextEmphasis.Tertiary),
            )
        }
        Icon(
            ExpIcons.uiChevronRight,
            contentDescription = if (open) "Collapse" else "Expand",
            modifier = Modifier.size(16.dp).rotate(turn),
            tint = Color.White.copy(alpha = TextEmphasis.Tertiary),
        )
    }
}
