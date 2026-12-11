package com.exponential.app.data.db

import android.app.Application
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * #EXP-2710: the holder touches only its own `exponential-<account>-v2.db`.
 * The pre-v2 `exponential-<account>.db` purge ran on every open through the
 * floor (android-v0.14.173), so it is gone: neither an open nor a delete
 * reaches for any other file.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class DatabaseHolderFilesTest {
    @Test
    fun `opening and deleting an account's database leave other files alone`() {
        val context = RuntimeEnvironment.getApplication()
        val other = context.getDatabasePath("exponential-acct.db").apply {
            parentFile?.mkdirs()
            writeText("not ours")
        }
        val holder = DatabaseHolder(context)
        holder.database(forAccountId = "acct")
        assertTrue("an open leaves it", other.isFile)
        holder.deleteFiles("acct")
        assertTrue("a delete leaves it", other.isFile)
        other.delete()
    }
}
