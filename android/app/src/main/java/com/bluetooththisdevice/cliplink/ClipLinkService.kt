package com.bluetooththisdevice.cliplink

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder
import androidx.core.app.ServiceCompat

/**
 * Keeps the data link alive in the background so text from the PC lands in the phone
 * clipboard even when the app is closed. Shows a persistent notification with Disconnect.
 */
class ClipLinkService : Service() {

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            Link.stop()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }

        val address = intent?.getStringExtra(EXTRA_ADDRESS) ?: Prefs.address(this)
        if (address == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        startInForeground()
        Link.start(this, address)
        return START_STICKY
    }

    private fun startInForeground() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, "Connection to PC", NotificationManager.IMPORTANCE_LOW)
        )
        val stop = PendingIntent.getService(
            this, 0,
            Intent(this, ClipLinkService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_tile)
            .setContentTitle("ClipLink")
            .setContentText("Syncing clipboard with ${Prefs.name(this) ?: "your PC"}")
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(
                Notification.Action.Builder(
                    Icon.createWithResource(this, R.drawable.ic_tile), "Disconnect", stop
                ).build()
            )
            .build()
        val type =
            if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0
        ServiceCompat.startForeground(this, NOTIFICATION_ID, notification, type)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        const val EXTRA_ADDRESS = "address"
        const val ACTION_STOP = "com.bluetooththisdevice.cliplink.STOP"
        private const val CHANNEL = "link"
        private const val NOTIFICATION_ID = 1

        fun start(context: Context, address: String? = null) {
            // A connectedDevice foreground service throws on Android 14 without this
            // permission, so never start it until the user has granted it.
            if (!Perms.hasBluetooth(context)) return
            val i = Intent(context, ClipLinkService::class.java)
            address?.let { i.putExtra(EXTRA_ADDRESS, it) }
            context.startForegroundService(i)
        }

        fun stop(context: Context) {
            context.startService(
                Intent(context, ClipLinkService::class.java).setAction(ACTION_STOP)
            )
        }
    }
}
