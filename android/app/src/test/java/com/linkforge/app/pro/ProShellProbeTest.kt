package com.linkforge.app.pro

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.concurrent.thread

class ProShellProbeTest {

    private val token = "a".repeat(64)

    @Test
    fun anAcknowledgedTokenIsAlive() {
        // ShellMessage { hello_ack = 2 { ok = 1 } }
        assertEquals(ProShell.Probe.Alive, probeAnsweredWith(message(0x12, 2, 0x08, 1)))
    }

    @Test
    fun onlyARejectedTokenIsDead() {
        assertEquals(ProShell.Probe.Rejected, probeAnsweredWith(error(2)))
        assertTrue(ProShell.Probe.Rejected.tokenIsDead)
        assertTrue(ProShell.Probe.NotListening.tokenIsDead)
        assertFalse(ProShell.Probe.Unclear.tokenIsDead)
        assertFalse(ProShell.Probe.Alive.tokenIsDead)
    }

    @Test
    fun aFullServerIsStillAlive() {
        assertEquals(ProShell.Probe.Alive, probeAnsweredWith(error(10)))
    }

    @Test
    fun aClosedConnectionOrAnOddAnswerProvesNothing() {
        assertEquals(ProShell.Probe.Unclear, probeAnsweredWith(ByteArray(0)))
        assertEquals(ProShell.Probe.Unclear, probeAnsweredWith(error(16)))
        assertEquals(ProShell.Probe.Unclear, probeAnsweredWith("HTTP/1.1 400".toByteArray()))
    }

    @Test
    fun aFreePortMeansNoServer() {
        val port = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { it.localPort }
        assertEquals(ProShell.Probe.NotListening, ProShell.probe(token, port))
    }

    /** ShellMessage { error = 10 { status = 1 { code = 1 } } } */
    private fun error(code: Int): ByteArray = message(0x52, 4, 0x0A, 2, 0x08, code)

    private fun message(vararg body: Int): ByteArray =
        byteArrayOf((body.size + 1).toByte(), 0, 0, 0, 1) +
            ByteArray(body.size) { body[it].toByte() }

    private fun probeAnsweredWith(answer: ByteArray): ProShell.Probe =
        ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
            val worker = thread {
                server.accept().use { client ->
                    val input = client.getInputStream()
                    // The hello is one frame with a one-byte length below 128.
                    val length = input.read()
                    input.readNBytes(3 + length)
                    client.getOutputStream().write(answer)
                }
            }
            ProShell.probe(token, server.localPort).also { worker.join() }
        }
}
