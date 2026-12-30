package com.exponential.app.ui.components

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.FeedbackStates
import com.exponential.app.ui.theme.DesignTokens

/**
 * EXP-846: the Exponential mark, for the surfaces that have to say "this was
 * US" — the transcript rows of our own MCP tool calls, which wear the product's
 * mark the way a file edit wears the wrench — and (EXP-1253) the Agent home's
 * headline.
 *
 * EXP-1275: painted from the logo's own edges ([com.exponential.app.domain.LogoMark],
 * the ones the animated [FeedbackMark] sweeps). [size] is the square it sits in.
 */
@Composable
fun ExponentialMark(
    size: Dp = 12.dp,
    modifier: Modifier = Modifier,
    /**
     * Paint the mark in ONE colour (the foreground for the home headline);
     * null = the logo's own light ink.
     */
    tint: Color? = null,
) {
    MarkCanvas(
        spans = FeedbackStates.STATIC_SPANS,
        color = tint ?: DesignTokens.Palette.Foreground,
        modifier = modifier.size(size),
    )
}
