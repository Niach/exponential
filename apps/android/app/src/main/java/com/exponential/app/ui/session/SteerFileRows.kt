package com.exponential.app.ui.session

import android.content.Context
import android.webkit.MimeTypeMap
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.api.AttachmentsApi
import com.exponential.app.data.api.TrpcException
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.domain.SteerFile
import com.exponential.app.domain.markdownPreviewHttpError
import com.exponential.app.domain.sanitizeFilename
import com.exponential.app.ui.components.FileTile
import com.exponential.app.ui.components.LocalToaster
import com.exponential.app.ui.components.failedAction
import com.exponential.app.ui.issue.openFile
import dagger.hilt.EntryPoint
import dagger.hilt.InstallIn
import dagger.hilt.android.EntryPointAccessors
import dagger.hilt.components.SingletonComponent
import io.ktor.http.HttpStatusCode
import java.io.File
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@EntryPoint
@InstallIn(SingletonComponent::class)
interface SteerFileEntryPoint {
    fun attachmentsApi(): AttachmentsApi
    fun authRepository(): AuthRepository
}

/**
 * Wave D ×4: a user message's FILE lines (`[name](/api/attachments/<id>)`),
 * drawn as the file tile the comment list uses for a non-image attachment
 * (glyph + name). A tap downloads the bytes into the per-id attachment cache
 * and hands them to whatever app opens the type, like a comment's file —
 * never a broken image.
 */
@Composable
internal fun SteerFileRows(
    files: List<SteerFile>,
    modifier: Modifier = Modifier,
    /** #EXP-2324: tiles drawn before the files in the same scrolling row
     *  (an answered card's picture thumbnails). */
    leading: (@Composable () -> Unit)? = null,
) {
    if (files.isEmpty() && leading == null) return
    val context = LocalContext.current
    val toaster = LocalToaster.current
    val scope = rememberCoroutineScope()
    // #EXP-2782: the file lives on the screen's server (null = the default).
    val screenAccount = com.exponential.app.data.auth.LocalScreenAccount.current
    Row(
        modifier = modifier
            .horizontalScroll(rememberScrollState())
            .padding(top = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        leading?.invoke()
        files.forEach { file ->
            FileTile(
                filename = file.name,
                subtitle = null,
                modifier = Modifier
                    .testTag("steer-file-${file.id}")
                    .clickable {
                        scope.launch {
                            // A failed download (401, offline) says so
                            // instead of a silent no-op tap; a file that is
                            // gone (404) says that.
                            val local = try {
                                downloadSteerFile(context, file, screenAccount)
                            } catch (cancel: CancellationException) {
                                throw cancel
                            } catch (t: Throwable) {
                                if ((t as? TrpcException)?.status == HttpStatusCode.NotFound) {
                                    toaster.error(markdownPreviewHttpError(404))
                                    return@launch
                                }
                                null
                            }
                            if (local == null) {
                                toaster.failedAction("download", "the file")
                                return@launch
                            }
                            openFile(context, local, steerFileContentType(file.name))
                        }
                    },
            )
        }
    }
}

/** The MIME type a file line's extension names, else the generic octet one. */
internal fun steerFileContentType(name: String): String {
    val ext = name.substringAfterLast('.', "").lowercase()
    if (ext.isEmpty()) return "application/octet-stream"
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: "application/octet-stream"
}

/** The file in the attachment cache; null = signed out, a failed download throws. */
private suspend fun downloadSteerFile(context: Context, file: SteerFile, screenAccount: String?): File? {
    val points = EntryPointAccessors.fromApplication(context.applicationContext, SteerFileEntryPoint::class.java)
    val accountId = screenAccount ?: points.authRepository().defaultAccountId.value ?: return null
    val target = File(File(File(context.cacheDir, "attachments"), file.id), sanitizeFilename(file.name))
    if (withContext(Dispatchers.IO) { target.isFile && target.length() > 0 }) return target
    val bytes = points.attachmentsApi().download(accountId, "/api/attachments/${file.id}")
    withContext(Dispatchers.IO) {
        target.parentFile?.mkdirs()
        target.writeBytes(bytes)
    }
    return target
}
