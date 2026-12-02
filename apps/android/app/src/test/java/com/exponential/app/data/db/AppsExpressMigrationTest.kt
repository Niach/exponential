package com.exponential.app.data.db

import androidx.sqlite.db.SupportSQLiteDatabase
import java.lang.reflect.Proxy
import org.junit.Assert.assertEquals
import org.junit.Test

/** #VAPP-324: v141 adds the format 7 columns of `apps`, refetching ONLY the apps shape. */
class AppsExpressMigrationTest {
    @Test
    fun `v141 adds express, express_draft, express_hash and refetches only apps`() {
        assertEquals(140, MIGRATION_140_141.startVersion)
        assertEquals(141, MIGRATION_140_141.endVersion)
        val statements = mutableListOf<String>()
        val db = Proxy.newProxyInstance(SupportSQLiteDatabase::class.java.classLoader, arrayOf(SupportSQLiteDatabase::class.java)) { _, method, args ->
            if (method.name == "execSQL") {
                statements += args!![0] as String
                null
            } else {
                error("unexpected ${method.name}")
            }
        } as SupportSQLiteDatabase
        MIGRATION_140_141.migrate(db)
        assertEquals(
            listOf(
                "ALTER TABLE `apps` ADD COLUMN `express` TEXT",
                "ALTER TABLE `apps` ADD COLUMN `express_draft` TEXT",
                "ALTER TABLE `apps` ADD COLUMN `express_hash` TEXT",
                "UPDATE `electric_offsets` SET `handle` = '', `offset` = '-1', `is_live` = 0, " +
                    "`needs_refetch` = 1 WHERE `shape` = 'apps'",
            ),
            statements,
        )
    }
}
