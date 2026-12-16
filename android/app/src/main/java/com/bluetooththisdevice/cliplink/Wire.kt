package com.bluetooththisdevice.cliplink

import java.io.ByteArrayOutputStream

/**
 * Wire format shared with the PC app: one message per UTF-8 line ending in `\n`.
 * Inside a message a backslash is `\\` and a newline is `\n` (backslash + n).
 */
object Wire {
    const val MAX_CLIP_BYTES = 64 * 1024

    fun encode(text: String): String =
        text.replace("\\", "\\\\")
            .replace("\r\n", "\n")
            .replace("\r", "\n")
            .replace("\n", "\\n")

    fun decode(line: String): String {
        val out = StringBuilder(line.length)
        var i = 0
        while (i < line.length) {
            val c = line[i]
            if (c != '\\') {
                out.append(c)
                i++
                continue
            }
            val next = line.getOrNull(i + 1)
            when (next) {
                'n' -> out.append('\n')
                '\\' -> out.append('\\')
                null -> out.append('\\')
                else -> out.append('\\').append(next)
            }
            i += if (next == null) 1 else 2
        }
        return out.toString()
    }

    /** Reassembles messages from byte chunks that may split a line anywhere. */
    class LineBuffer {
        private val pending = ByteArrayOutputStream()

        fun push(chunk: ByteArray): List<String> {
            val messages = ArrayList<String>()
            var start = 0
            for (i in chunk.indices) {
                if (chunk[i] == '\n'.code.toByte()) {
                    pending.write(chunk, start, i - start)
                    messages.add(decode(pending.toString("UTF-8").trimEnd('\r')))
                    pending.reset()
                    start = i + 1
                }
            }
            pending.write(chunk, start, chunk.size - start)
            if (pending.size() > MAX_CLIP_BYTES * 4) pending.reset() // runaway line
            return messages
        }
    }
}
