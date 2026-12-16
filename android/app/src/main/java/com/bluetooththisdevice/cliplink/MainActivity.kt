package com.bluetooththisdevice.cliplink

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.bluetooth.BluetoothManager
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/** Pick the PC, connect, and send the phone clipboard to it. */
class MainActivity : Activity() {
    private lateinit var pcView: TextView
    private lateinit var statusView: TextView
    private val statusListener: (String) -> Unit = { statusView.text = it }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(buildUi())
        requestMissingPermissions()
    }

    override fun onResume() {
        super.onResume()
        Link.addListener(statusListener)
        statusView.text = Link.status
        refreshPcLabel()
    }

    override fun onPause() {
        Link.removeListener(statusListener)
        super.onPause()
    }

    private fun buildUi(): LinearLayout {
        fun label(text: String, size: Float, bold: Boolean = false) = TextView(this).apply {
            this.text = text
            textSize = size
            if (bold) setTypeface(typeface, android.graphics.Typeface.BOLD)
            setPadding(0, 0, 0, 16)
        }

        pcView = label("", 16f, bold = true)
        statusView = label("Disconnected", 14f)

        return LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.TOP
            setPadding(48, 48, 48, 48)

            addView(label("ClipLink", 24f, bold = true))
            addView(label("Shares your clipboard with the PC running Bluetooth This Device.", 13f))
            addView(pcView)
            addView(statusView)
            addView(button("Choose PC") { choosePc() })
            addView(button("Connect") { connect() })
            addView(button("Disconnect") { ClipLinkService.stop(this@MainActivity) })
            addView(button("Send clipboard to PC") { sendClipboard() })
            addView(
                label(
                    "Text copied on the PC lands in this phone's clipboard automatically. " +
                        "Android does not let apps read the clipboard in the background, so to send " +
                        "phone text to the PC use the button above, the \"Send clipboard to PC\" " +
                        "Quick Settings tile, or Share > ClipLink.",
                    12f
                ).apply { setPadding(0, 32, 0, 0) }
            )
        }
    }

    private fun button(text: String, onClick: () -> Unit) = Button(this).apply {
        this.text = text
        setOnClickListener { onClick() }
    }

    private fun refreshPcLabel() {
        pcView.text = Prefs.name(this)?.let { "PC: $it" } ?: "No PC chosen yet"
    }

    private fun choosePc() {
        val adapter = getSystemService(BluetoothManager::class.java)?.adapter
        val devices = try {
            adapter?.bondedDevices?.toList().orEmpty()
        } catch (e: SecurityException) {
            requestMissingPermissions()
            emptyList()
        }
        if (devices.isEmpty()) {
            toast("No paired devices. Pair your PC in Bluetooth settings first.")
            return
        }
        val names = devices.map { d ->
            try { d.name ?: d.address } catch (e: SecurityException) { d.address }
        }
        AlertDialog.Builder(this)
            .setTitle("Choose your PC")
            .setItems(names.toTypedArray()) { _, i ->
                Prefs.save(this, devices[i].address, names[i])
                refreshPcLabel()
            }
            .show()
    }

    private fun connect() {
        val address = Prefs.address(this)
        if (address == null) {
            toast("Choose your PC first")
            return
        }
        ClipLinkService.start(this, address)
    }

    private fun sendClipboard() {
        val text = Clip.readText(this)
        when {
            text.isNullOrEmpty() -> toast("Clipboard is empty")
            !Link.connected -> toast("Not connected to the PC")
            else -> Link.send(text) { ok -> toast(if (ok) "Sent to PC" else "Could not send") }
        }
    }

    private fun requestMissingPermissions() {
        val wanted = buildList {
            if (Build.VERSION.SDK_INT >= 31) add(Manifest.permission.BLUETOOTH_CONNECT)
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
        }.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (wanted.isNotEmpty()) requestPermissions(wanted.toTypedArray(), 1)
    }

    private fun toast(msg: String) = Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()
}
