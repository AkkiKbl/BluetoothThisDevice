package com.bluetooththisdevice.cliplink

import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

/** Quick Settings tile: one tap sends the phone clipboard to the PC. */
class SendTileService : TileService() {

    override fun onStartListening() {
        qsTile?.apply {
            state = if (Link.connected) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
            label = "Send to PC"
            updateTile()
        }
    }

    override fun onClick() {
        val intent = Intent(this, SendActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(
                PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE)
            )
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(intent)
        }
    }
}
