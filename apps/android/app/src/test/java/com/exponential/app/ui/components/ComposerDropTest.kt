package com.exponential.app.ui.components

import android.app.Application
import android.net.Uri
import com.exponential.app.domain.ComposerAddFileChoice
import com.exponential.app.ui.agent.ComposerAttachPicker
import com.exponential.app.ui.theme.DesignTokens
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * #EXP-2253 (composer-attachments.json DROP STATE): which drags the composer
 * card takes, the dropped URIs in drop order, and the drop staging through
 * the SAME path as a pick (the picker's reader, so its caps + toasts apply).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class ComposerDropTest {
    @Test
    fun aDragOfTextIsTheFieldsOwn() {
        assertFalse(ComposerDrop.carriesFiles(listOf("text/plain")))
        assertFalse(ComposerDrop.carriesFiles(listOf("text/plain", "text/html")))
        assertFalse(ComposerDrop.carriesFiles(listOf("text/vnd.android.intent")))
        assertFalse(ComposerDrop.carriesFiles(emptyList()))
    }

    @Test
    fun aDragOfFilesLightsTheCard() {
        assertTrue(ComposerDrop.carriesFiles(listOf("image/png")))
        assertTrue(ComposerDrop.carriesFiles(listOf("application/pdf", "image/jpeg")))
        assertTrue(ComposerDrop.carriesFiles(listOf("text/plain", "video/quicktime")))
        assertTrue(ComposerDrop.carriesFiles(listOf("text/uri-list")))
        assertTrue(ComposerDrop.carriesFiles(listOf("IMAGE/PNG")))
    }

    @Test
    fun theDropKeepsEveryFileInDropOrder() {
        val a = Uri.parse("content://files/shot.png")
        val b = Uri.parse("content://files/spec.pdf")
        val c = Uri.parse("content://files/photo.jpg")
        assertEquals(listOf(a, b, c), ComposerDrop.uris(listOf(a, null, b, c)))
        assertEquals(emptyList<Uri>(), ComposerDrop.uris(listOf(null)))
    }

    @Test
    fun aDropStagesThroughThePickersReader() {
        val read = ArrayList<List<Uri>>()
        val picker = ComposerAttachPicker(ComposerAddFileChoice.visible(true), readUris = { read += it }) {}
        val uris = listOf(Uri.parse("content://files/shot.png"), Uri.parse("content://files/spec.pdf"))
        picker.drop(uris)
        assertEquals(listOf(uris), read)
    }

    @Test
    fun theDropLookIsRingOverAccent() {
        assertEquals(DesignTokens.Palette.Ring, GlassComposerDefaults.DropStroke)
        assertEquals(DesignTokens.Palette.Accent, GlassComposerDefaults.DropFill)
    }
}
