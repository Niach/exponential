package com.exponential.app.ui.components

import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldColors
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.isSpecified
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import at.exponential.ui.primitives.fieldChrome
import com.exponential.app.ui.theme.AppPrimitiveTokens
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

/**
 * The ONE text input (EXP-576) — a 1:1 port of the iOS glass fields
 * (`LoginView.glassTextField` / `GlassSheetSearchField`): a plain field on a
 * faint white fill with a hairline stroke and 12dp corners, no Material
 * outline, underline or floating label. iOS describes every field with a
 * placeholder, so this takes a plain [placeholder] string instead of a `label`
 * slot. [containerColor] lets a caller tint the fill (an amber note field, say);
 * the stroke stays the glass hairline and brightens on focus.
 *
 * EXP-694: [bordered] = false drops the fill AND the hairline for a field that
 * lives INSIDE a grouped card (`OptionGroup`) — the description / prompt
 * editors, which used to float outside the card stack as their own chromed
 * boxes. The group owns the chrome then, and the field is just its text.
 */
@Composable
fun GlassTextField(
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    leadingIcon: @Composable (() -> Unit)? = null,
    trailingIcon: @Composable (() -> Unit)? = null,
    enabled: Boolean = true,
    singleLine: Boolean = false,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    textStyle: TextStyle = LocalTextStyle.current,
    containerColor: Color = GlassTokens.CardFill,
    bordered: Boolean = true,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val focused by interactionSource.collectIsFocusedAsState()
    if (!bordered) {
        TextField(
            value = value,
            onValueChange = onValueChange,
            modifier = modifier,
            enabled = enabled,
            textStyle = textStyle,
            placeholder = placeholder?.let { { GlassPlaceholder(it, textStyle) } },
            leadingIcon = leadingIcon,
            trailingIcon = trailingIcon,
            visualTransformation = visualTransformation,
            keyboardOptions = keyboardOptions,
            keyboardActions = keyboardActions,
            singleLine = singleLine,
            minLines = minLines,
            maxLines = maxLines,
            interactionSource = interactionSource,
            shape = GlassFieldShape,
            colors = glassTextFieldColors(Color.Transparent),
        )
        return
    }
    val style = glassFieldTextStyle(textStyle, enabled)
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier.glassFieldBorder(focused, containerColor),
        enabled = enabled,
        textStyle = style,
        visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        singleLine = singleLine,
        minLines = minLines,
        maxLines = maxLines,
        interactionSource = interactionSource,
        cursorBrush = SolidColor(MaterialTheme.colorScheme.onSurface),
        decorationBox = { inner ->
            GlassFieldDecoration(
                inner = inner,
                showPlaceholder = value.isEmpty(),
                placeholder = placeholder,
                textStyle = textStyle,
                leadingIcon = leadingIcon,
                trailingIcon = trailingIcon,
                oneLine = singleLine || maxLines == 1,
            )
        },
    )
}

/** [TextFieldValue] twin for callers that track selection (the instance URL
 *  field; the steer composer, which inserts `[Image #N]` at the caret). */
@Composable
fun GlassTextField(
    value: TextFieldValue,
    onValueChange: (TextFieldValue) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    leadingIcon: @Composable (() -> Unit)? = null,
    trailingIcon: @Composable (() -> Unit)? = null,
    enabled: Boolean = true,
    singleLine: Boolean = false,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    textStyle: TextStyle = LocalTextStyle.current,
    containerColor: Color = GlassTokens.CardFill,
    bordered: Boolean = true,
) {
    val interactionSource = remember { MutableInteractionSource() }
    val focused by interactionSource.collectIsFocusedAsState()
    if (!bordered) {
        TextField(
            value = value,
            onValueChange = onValueChange,
            modifier = modifier,
            enabled = enabled,
            textStyle = textStyle,
            placeholder = placeholder?.let { { GlassPlaceholder(it, textStyle) } },
            leadingIcon = leadingIcon,
            trailingIcon = trailingIcon,
            visualTransformation = visualTransformation,
            keyboardOptions = keyboardOptions,
            keyboardActions = keyboardActions,
            singleLine = singleLine,
            minLines = minLines,
            maxLines = maxLines,
            interactionSource = interactionSource,
            shape = GlassFieldShape,
            colors = glassTextFieldColors(Color.Transparent),
        )
        return
    }
    val style = glassFieldTextStyle(textStyle, enabled)
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier.glassFieldBorder(focused, containerColor),
        enabled = enabled,
        textStyle = style,
        visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        singleLine = singleLine,
        minLines = minLines,
        maxLines = maxLines,
        interactionSource = interactionSource,
        cursorBrush = SolidColor(MaterialTheme.colorScheme.onSurface),
        decorationBox = { inner ->
            GlassFieldDecoration(
                inner = inner,
                showPlaceholder = value.text.isEmpty(),
                placeholder = placeholder,
                textStyle = textStyle,
                leadingIcon = leadingIcon,
                trailingIcon = trailingIcon,
                oneLine = singleLine || maxLines == 1,
            )
        },
    )
}

/**
 * #EXP-2428: the bordered field's box, the iOS `GlassTextField` (12 pt of
 * padding around one 16 pt line ≈ 44 pt) — never Material's 56 dp
 * `TextFieldDefaults.MinHeight`. One 16/24 line plus [GlassFieldPaddingV]
 * twice is exactly this; the touch target stays 48 dp because Compose grows
 * the hit area of a pointer target under `minimumTouchTargetSize` around the
 * painted box (the EXP-2303 rule: the look never grows for a tap).
 */
internal val GlassFieldMinHeight = 44.dp
private val GlassFieldPaddingH = DesignTokens.Spacing.Md
private val GlassFieldPaddingV = 10.dp
/** The gap between a leading/trailing glyph and the text (iOS HStack 8). */
private val GlassFieldGap = DesignTokens.Spacing.Sm

/** iOS field corner (GlassSheetSearchField / SearchView: 12). */
private val GlassFieldRadius = 12.dp

/** iOS field corner, as a shape. */
val GlassFieldShape = RoundedCornerShape(GlassFieldRadius)

/**
 * The placeholder draws in the field's OWN type (web's input inherits its
 * font: EXP-1676, a mono field has a mono placeholder); a trailing-aligned
 * field (the [TextFieldRow] value) also puts it at the same edge, one line,
 * like web's `text-right` input and iOS `.multilineTextAlignment(.trailing)`.
 */
@Composable
private fun GlassPlaceholder(text: String, fieldStyle: TextStyle) {
    val color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    if (fieldStyle.textAlign == TextAlign.End) {
        Text(
            text,
            style = fieldStyle.copy(color = color),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.fillMaxWidth(),
        )
    } else {
        Text(text, style = fieldStyle.copy(color = color))
    }
}

/** The field's text colour, the M3 field's: onSurface, 38 % when disabled;
 *  a caller's own colour wins. */
@Composable
private fun glassFieldTextStyle(textStyle: TextStyle, enabled: Boolean): TextStyle {
    val onSurface = MaterialTheme.colorScheme.onSurface
    val color = if (textStyle.color.isSpecified) textStyle.color else onSurface
    return textStyle.copy(color = if (enabled) color else color.copy(alpha = 0.38f))
}

/** iOS `GlassTextField`'s HStack: leading glyph, the text (placeholder
 *  under it), trailing glyph, 8 apart, inside the 12/10 padding. */
@Composable
private fun GlassFieldDecoration(
    inner: @Composable () -> Unit,
    showPlaceholder: Boolean,
    placeholder: String?,
    textStyle: TextStyle,
    leadingIcon: @Composable (() -> Unit)?,
    trailingIcon: @Composable (() -> Unit)?,
    oneLine: Boolean,
) {
    Row(
        verticalAlignment = if (oneLine) Alignment.CenterVertically else Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(GlassFieldGap),
        modifier = Modifier
            .defaultMinSize(minHeight = GlassFieldMinHeight)
            .padding(horizontal = GlassFieldPaddingH, vertical = GlassFieldPaddingV),
    ) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant) {
            leadingIcon?.invoke()
        }
        Box(
            contentAlignment = if (oneLine) Alignment.CenterStart else Alignment.TopStart,
            modifier = Modifier.weight(1f),
        ) {
            if (showPlaceholder && placeholder != null) GlassPlaceholder(placeholder, textStyle)
            inner()
        }
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant) {
            trailingIcon?.invoke()
        }
    }
}

/**
 * The field chrome is the SDK's `fieldChrome` (SLOP-18 / VAPP-89): the
 * [fill] (so [GlassTextField]'s `containerColor` keeps tinting it) and the
 * glass hairline brightening on focus, at the 12dp field corner.
 */
private fun Modifier.glassFieldBorder(focused: Boolean, fill: Color): Modifier = this.fieldChrome(
    AppPrimitiveTokens,
    focused = focused,
    radius = GlassFieldRadius,
    fill = fill,
    stroke = GlassTokens.StrokeCard,
    focusedStroke = GlassTokens.StrokeActive,
    strokeWidth = GlassTokens.Hairline,
)

/**
 * Glass fill with every Material indicator line switched off — also used by
 * the fields that live INSIDE a glass group (search rows of grouped option
 * cards, the composer pill), which pass [Color.Transparent] and take the
 * container's chrome instead of their own.
 */
@Composable
fun glassTextFieldColors(containerColor: Color = GlassTokens.CardFill): TextFieldColors =
    TextFieldDefaults.colors(
        focusedContainerColor = containerColor,
        unfocusedContainerColor = containerColor,
        disabledContainerColor = containerColor,
        focusedIndicatorColor = Color.Transparent,
        unfocusedIndicatorColor = Color.Transparent,
        disabledIndicatorColor = Color.Transparent,
        errorIndicatorColor = Color.Transparent,
        cursorColor = MaterialTheme.colorScheme.onSurface,
    )
