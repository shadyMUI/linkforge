package com.linkforge.app.pro

import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.ConnectException
import java.net.InetSocketAddress
import java.net.Socket
import java.security.SecureRandom

/** Helpers for the loopback TCP shell server used by Pro Mode. */
object ProShell {
    const val PORT = 27183

    private const val CONNECT_TIMEOUT_MS = 1_500
    private const val MAX_BODY = 4 * 1024 * 1024
    private const val TYPE_MESSAGE = 0x01
    private const val FIELD_HELLO = 1
    private const val FIELD_HELLO_ACK = 2
    private const val FIELD_ERROR = 10
    private const val ERROR_AUTH = 2L
    private const val ERROR_BUSY = 10L

    fun isValidToken(token: String?): Boolean =
        token != null &&
            token.length == 64 &&
            token.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }

    /** 256-bit token, 64 lowercase hex characters. */
    fun freshToken(): String {
        val bytes = ByteArray(32)
        SecureRandom().nextBytes(bytes)
        return bytes.joinToString("") { "%02x".format(it.toInt() and 0xFF) }
    }

    /** What a shell server on loopback TCP says to a token. */
    enum class Probe {
        /** The server accepts the token; it may have too many open windows. */
        Alive,

        /** The server runs with another token. */
        Rejected,

        /** No server listens on the port. */
        NotListening,

        /** The connection closed or took too long: this proves nothing. */
        Unclear,
        ;

        /** True when the token can never work again. */
        val tokenIsDead: Boolean
            get() = this == Rejected || this == NotListening
    }

    /** Ask the shell server on loopback TCP about this token. */
    fun probe(token: String, port: Int = PORT): Probe {
        if (!isValidToken(token)) {
            return Probe.Rejected
        }
        return try {
            Socket().use { socket ->
                socket.connect(InetSocketAddress("127.0.0.1", port), CONNECT_TIMEOUT_MS)
                socket.soTimeout = CONNECT_TIMEOUT_MS
                val out = DataOutputStream(socket.getOutputStream())
                val input = DataInputStream(socket.getInputStream())
                val body = bytesField(FIELD_HELLO, helloBody(token))
                val length = body.size + 1
                out.writeByte(length and 0xFF)
                out.writeByte((length ushr 8) and 0xFF)
                out.writeByte((length ushr 16) and 0xFF)
                out.writeByte((length ushr 24) and 0xFF)
                out.writeByte(TYPE_MESSAGE)
                out.write(body)
                out.flush()

                val replyLength = readIntLe(input)
                if (replyLength < 1 || replyLength > MAX_BODY) {
                    return Probe.Unclear
                }
                val type = input.readUnsignedByte()
                val reply = ByteArray(replyLength - 1)
                input.readFully(reply)
                if (type != TYPE_MESSAGE) {
                    return Probe.Unclear
                }
                parseReply(reply)
            }
        } catch (_: ConnectException) {
            Probe.NotListening
        } catch (_: Exception) {
            Probe.Unclear
        }
    }

    /** Read the `ShellMessage` that answers a hello. */
    private fun parseReply(reply: ByteArray): Probe {
        val outer = Reader(reply)
        while (outer.hasMore()) {
            when (outer.nextTag()) {
                FIELD_HELLO_ACK ->
                    return if (varintIn(outer.readBytes(), 1) != 0L) Probe.Alive else Probe.Rejected
                FIELD_ERROR -> {
                    val status = Reader(outer.readBytes())
                    while (status.hasMore()) {
                        if (status.nextTag() == 1) {
                            return when (varintIn(status.readBytes(), 1)) {
                                ERROR_AUTH -> Probe.Rejected
                                // The server checks the token before the limit.
                                ERROR_BUSY -> Probe.Alive
                                else -> Probe.Unclear
                            }
                        }
                        status.skip()
                    }
                    return Probe.Unclear
                }
                else -> outer.skip()
            }
        }
        return Probe.Unclear
    }

    /** The number in one field of a message, or 0 when it is missing. */
    private fun varintIn(message: ByteArray, field: Int): Long {
        val reader = Reader(message)
        while (reader.hasMore()) {
            if (reader.nextTag() == field) {
                return reader.readVarint()
            }
            reader.skip()
        }
        return 0L
    }

    private fun helloBody(token: String): ByteArray = ByteArrayOutputStream().apply {
        write(stringField(1, token))
        write(stringField(2, ""))
        write(stringField(3, "tcp"))
        write(varintField(4, 1))
    }.toByteArray()

    private fun bytesField(field: Int, value: ByteArray): ByteArray =
        ByteArrayOutputStream().apply {
            writeVarint(((field shl 3) or 2).toLong())
            writeVarint(value.size.toLong())
            write(value)
        }.toByteArray()

    private fun stringField(field: Int, value: String): ByteArray =
        bytesField(field, value.toByteArray(Charsets.UTF_8))

    private fun varintField(field: Int, value: Long): ByteArray =
        ByteArrayOutputStream().apply {
            writeVarint(((field shl 3) or 0).toLong())
            writeVarint(value)
        }.toByteArray()

    private fun ByteArrayOutputStream.writeVarint(value: Long) {
        var remaining = value
        while ((remaining and 0x7FL.inv()) != 0L) {
            write(((remaining and 0x7F) or 0x80).toInt())
            remaining = remaining ushr 7
        }
        write(remaining.toInt())
    }

    private fun readIntLe(input: DataInputStream): Int {
        val b0 = input.readUnsignedByte()
        val b1 = input.readUnsignedByte()
        val b2 = input.readUnsignedByte()
        val b3 = input.readUnsignedByte()
        return b0 or (b1 shl 8) or (b2 shl 16) or (b3 shl 24)
    }

    private class Reader(private val data: ByteArray) {
        private var offset = 0
        private var wire = 0

        fun hasMore(): Boolean = offset < data.size

        fun nextTag(): Int {
            val tag = readVarint()
            if (tag == 0L) {
                return 0
            }
            wire = (tag and 7L).toInt()
            return (tag ushr 3).toInt()
        }

        fun skip() {
            when (wire) {
                0 -> readVarint()
                1 -> offset += 8
                5 -> offset += 4
                2 -> {
                    val length = readVarint().toInt()
                    offset = if (length < 0) data.size else minOf(data.size, offset + length)
                }
                else -> offset = data.size
            }
        }

        fun readVarint(): Long {
            var result = 0L
            var shift = 0
            while (offset < data.size && shift < 64) {
                val byte = data[offset++].toInt() and 0xFF
                result = result or ((byte and 0x7F).toLong() shl shift)
                if (byte and 0x80 == 0) {
                    return result
                }
                shift += 7
            }
            return result
        }

        fun readBytes(): ByteArray {
            val length = readVarint().toInt()
            if (length <= 0 || offset + length > data.size) {
                offset = data.size
                return ByteArray(0)
            }
            val value = data.copyOfRange(offset, offset + length)
            offset += length
            return value
        }
    }
}
