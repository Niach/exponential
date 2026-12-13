package com.exponential.app.data.electric

import java.io.ByteArrayInputStream
import java.io.Closeable
import java.io.File
import java.io.InputStream

/** A shape response read in this many bytes or less stays in memory. */
internal const val SPOOL_IN_MEMORY_BYTES = 256 * 1024

/**
 * #ERR-54: one shape response, read off the network before it is applied.
 * A live poll's small body stays in memory; a snapshot chunk (Electric's are
 * up to ~10.5 MB) goes to a temp file, so a shape waiting for Room's single
 * writer holds a file instead of its decoded rows. The file is deleted on
 * [close]. `java.io.tmpdir` is the app's cache dir on Android.
 */
internal class SpooledBody private constructor(
    private val bytes: ByteArray?,
    private val bytesLength: Int,
    private val file: File?,
) : Closeable {

    /** A fresh stream over the whole body; the caller closes it. */
    fun open(): InputStream =
        file?.inputStream()?.buffered(64 * 1024) ?: ByteArrayInputStream(bytes!!, 0, bytesLength)

    override fun close() {
        file?.delete()
    }

    companion object {
        /**
         * Deletes the spool files a killed process left behind in [dir]
         * (default: java.io.tmpdir): those last written before [before], so a
         * poll spooling right now keeps its file.
         */
        fun deleteLeftovers(before: Long, dir: File? = System.getProperty("java.io.tmpdir")?.let(::File)) {
            dir?.listFiles { f -> f.name.startsWith("shape-") && f.name.endsWith(".json") && f.lastModified() < before }
                ?.forEach { it.delete() }
        }

        /** Reads [input] to its end and closes it. Blocking: call on an IO dispatcher. */
        fun of(input: InputStream, label: String, dir: File? = null): SpooledBody = input.use { source ->
            val head = java.io.ByteArrayOutputStream()
            val buffer = ByteArray(16 * 1024)
            while (true) {
                val n = source.read(buffer)
                if (n < 0) return SpooledBody(head.toByteArray(), head.size(), null)
                head.write(buffer, 0, n)
                if (head.size() > SPOOL_IN_MEMORY_BYTES) break
            }
            val file = File.createTempFile("shape-${label.filter(Char::isLetterOrDigit)}-", ".json", dir)
            try {
                file.outputStream().buffered(64 * 1024).use { out ->
                    head.writeTo(out)
                    source.copyTo(out, 64 * 1024)
                }
            } catch (error: Throwable) {
                file.delete()
                throw error
            }
            SpooledBody(null, 0, file)
        }
    }
}
