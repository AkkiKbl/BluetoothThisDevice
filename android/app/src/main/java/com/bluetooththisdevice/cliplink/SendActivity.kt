package com.bluetooththisdevice.cliplink

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.widget.Toast

/**
 * Invisible activity that sends text to the PC, then closes itself.
 *  - Quick Settings tile: reads the clipboard (allowed because this activity is in the foreground).
 *  - Share sheet (Share > ClipLink): sends the shared text.
 */
class SendActivity : Activity() {
    private var handled = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (intent?.action == Intent.ACTION_SEND) {
            handled = true
            deliver(intent.getStringExtra(Intent.EXTRA_TEXT))
        }
    }

    // Android only lets an app read the clipboard once its window has focus.
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && !handled) {
            handled = true
            deliver(Clip.readText(this))
        }
    }

    private fun deliver(text: String?) {
        when {
            text.isNullOrEmpty() -> toast("Nothing to send")
            !Link.connected -> {
                Prefs.address(this)?.let { ClipLinkService.start(this, it) }
                toast("Not connected yet. Connecting... try again in a moment.")
            }
            else -> {
                Link.send(text) { ok ->
                    toast(if (ok) "Sent to PC" else "Could not send")
                    finish()
                }
                return
            }
        }
        finish()
    }

    private fun toast(msg: String) = Toast.makeText(applicationContext, msg, Toast.LENGTH_SHORT).show()
}
