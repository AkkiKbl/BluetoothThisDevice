package com.bluetooththisdevice.cliplink

import android.bluetooth.BluetoothManager
import android.bluetooth.BluetoothSocket
import android.content.Context
import android.os.Handler
import android.os.Looper
import java.io.IOException
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors

/**
 * The Bluetooth data link to the PC (RFCOMM serial port).
 *
 * One background thread connects, reads messages from the PC into the phone clipboard,
 * and reconnects with a growing delay when the link drops. [send] writes a message
 * to the PC from any thread.
 */
object Link {
    private val SERIAL_PORT: UUID = UUID.fromString("00001101-0000-1000-8000-00805F9B34FB")
    private val RETRY_SECONDS = longArrayOf(2, 4, 8, 15, 30)

    private val main = Handler(Looper.getMainLooper())
    private val io = Executors.newSingleThreadExecutor()
    private val listeners = CopyOnWriteArrayList<(String) -> Unit>()
    private val writeLock = Any()

    @Volatile private var socket: BluetoothSocket? = null
    @Volatile private var generation = 0 // bumped by stop() so an old worker can never outlive it
    private var worker: Thread? = null

    @Volatile var status: String = "Disconnected"
        private set

    val connected: Boolean get() = socket?.isConnected == true

    fun addListener(l: (String) -> Unit) { listeners.add(l) }
    fun removeListener(l: (String) -> Unit) { listeners.remove(l) }

    private fun setStatus(s: String) {
        status = s
        main.post { listeners.forEach { it(s) } }
    }

    @Synchronized
    fun start(context: Context, address: String) {
        if (worker?.isAlive == true) return
        val app = context.applicationContext
        val gen = ++generation
        worker = Thread({ run(app, address, gen) }, "cliplink-bluetooth").also { it.start() }
    }

    @Synchronized
    fun stop() {
        generation++
        closeSocket()
        worker?.interrupt()
        worker = null
        setStatus("Disconnected")
    }

    /** Send text to the PC. [done] is called on the main thread with the result. */
    fun send(text: String, done: (Boolean) -> Unit) {
        io.execute {
            val ok = try {
                require(text.toByteArray().size <= Wire.MAX_CLIP_BYTES) { "too large" }
                val s = socket ?: error("not connected")
                synchronized(writeLock) {
                    s.outputStream.write((Wire.encode(text) + "\n").toByteArray(Charsets.UTF_8))
                    s.outputStream.flush()
                }
                true
            } catch (e: Exception) {
                false
            }
            main.post { done(ok) }
        }
    }

    private fun alive(gen: Int) = gen == generation

    private fun run(app: Context, address: String, gen: Int) {
        val adapter = app.getSystemService(BluetoothManager::class.java)?.adapter
        if (adapter == null) {
            setStatus("Bluetooth not available")
            return
        }
        var attempt = 0
        while (alive(gen)) {
            setStatus(if (attempt == 0) "Connecting..." else "Reconnecting...")
            try {
                val device = adapter.getRemoteDevice(address)
                adapter.cancelDiscovery()
                val s = device.createRfcommSocketToServiceRecord(SERIAL_PORT)
                socket = s
                s.connect()
                attempt = 0
                setStatus("Connected to PC")
                readLoop(app, s)
            } catch (e: SecurityException) {
                setStatus("Allow the Nearby devices permission, then tap Connect")
                return
            } catch (e: IOException) {
                // PC off, out of range, or the data link is switched off: retry below.
            } finally {
                closeSocket()
            }
            if (!alive(gen)) break
            setStatus("Waiting to reconnect...")
            try {
                Thread.sleep(RETRY_SECONDS[minOf(attempt, RETRY_SECONDS.size - 1)] * 1000)
            } catch (e: InterruptedException) {
                break
            }
            attempt++
        }
        if (alive(gen)) setStatus("Disconnected")
    }

    private fun readLoop(app: Context, s: BluetoothSocket) {
        val input = s.inputStream
        val buffer = ByteArray(4096)
        val lines = Wire.LineBuffer()
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            for (text in lines.push(buffer.copyOf(n))) {
                if (text.isNotEmpty() && text.toByteArray().size <= Wire.MAX_CLIP_BYTES) {
                    main.post { Clip.writeText(app, text) }
                }
            }
        }
    }

    private fun closeSocket() {
        val s = socket
        socket = null
        try { s?.close() } catch (_: IOException) {}
    }
}
