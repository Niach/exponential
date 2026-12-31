package com.exponential.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.DevicesList
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

// #EXP-2873 (devices-list.json `signedOut`): a signed-out device's status
// line and the alert that leads the viewer's own device.

/** The status line ([DevicesList.signedOutLine]), in place of Online / Last seen / a cloud state. */
@Composable
fun DeviceSignedOutLine(line: String, modifier: Modifier = Modifier) {
    Text(
        line,
        style = MaterialTheme.typography.bodySmall,
        color = NeedsInputAmber,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier.testTag("device-signed-out"),
    )
}

/** The alert by [kind], in the warning look of the limit Alert: the command to
 *  run ([origin] = the device's server) or the cloud device's Reset ([action]). */
@Composable
fun DeviceSignedOutAlert(
    kind: String,
    origin: String,
    modifier: Modifier = Modifier,
    action: (@Composable () -> Unit)? = null,
) {
    val alert = DevicesList.signedOutAlert(kind, origin)
    val shape = RoundedCornerShape(12.dp)
    Row(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceContainer, shape)
            .border(GlassTokens.Hairline, NeedsInputAmber.copy(alpha = 0.6f), shape)
            .padding(12.dp)
            .testTag("device-signed-out-alert"),
    ) {
        Icon(
            ExpIcons.uiWarning,
            contentDescription = null,
            tint = NeedsInputAmber,
            modifier = Modifier.padding(top = 2.dp).size(16.dp),
        )
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                alert.title,
                style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.Medium),
                color = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                alert.body,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
            alert.command?.let { CommandLine(it) }
            action?.invoke()
        }
    }
}
