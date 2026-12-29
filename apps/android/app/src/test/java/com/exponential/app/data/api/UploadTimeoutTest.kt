package com.exponential.app.data.api

import io.ktor.client.HttpClient
import io.ktor.client.engine.okhttp.OkHttp
import io.ktor.client.network.sockets.SocketTimeoutException
import io.ktor.client.plugins.HttpTimeout
import io.ktor.client.plugins.timeout
import io.ktor.client.request.HttpRequestBuilder
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #PERF-33: the file store can stay silent for longer than the client-wide
 * socket timeout. The shared client's shape in small: a 300 ms socket timeout
 * against a server that takes the upload and answers after 900 ms.
 */
class UploadTimeoutTest {

    private fun upload(budget: HttpRequestBuilder.() -> Unit): Result<String> {
        val server = ServerSocket(0, 5, InetAddress.getByName("127.0.0.1"))
        val serving = thread(isDaemon = true) {
            runCatching {
                while (true) {
                    val socket = server.accept()
                    thread(isDaemon = true) {
                        runCatching {
                            socket.use {
                                val input = it.getInputStream()
                                val head = StringBuilder()
                                while (!head.endsWith("\r\n\r\n")) head.append(input.read().toChar())
                                repeat(PAYLOAD.length) { input.read() }
                                Thread.sleep(900)
                                it.getOutputStream().write(
                                    "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nstored".toByteArray(),
                                )
                                it.getOutputStream().flush()
                            }
                        }
                    }
                }
            }
        }
        val client = HttpClient(OkHttp) {
            install(HttpTimeout) {
                requestTimeoutMillis = 300
                socketTimeoutMillis = 300
            }
        }
        return try {
            runBlocking {
                runCatching {
                    client.post("http://127.0.0.1:${server.localPort}/files") {
                        budget()
                        setBody(PAYLOAD)
                    }.bodyAsText()
                }
            }
        } finally {
            client.close()
            server.close()
            serving.join(1_000)
        }
    }

    @Test
    fun anUploadWaitsOutASlowAnswer() {
        assertEquals("stored", upload { uploadTimeout(10_000) }.getOrThrow())
    }

    @Test
    fun aLongerRequestTimeoutAloneStillFailsOnTheSilence() {
        val failure = upload { timeout { requestTimeoutMillis = 10_000 } }.exceptionOrNull()
        assertTrue("$failure", failure is SocketTimeoutException)
    }

    private companion object {
        const val PAYLOAD = "photo"
    }
}
