package com.bluetooththisdevice.cliplink

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build

/** Runtime permission checks shared by every entry point that starts the Bluetooth link. */
object Perms {
    /**
     * Android 12+ shows this as "Nearby devices". Below Android 12 the legacy BLUETOOTH
     * permission is granted at install time, so there is nothing to ask for.
     */
    fun hasBluetooth(context: Context): Boolean =
        Build.VERSION.SDK_INT < 31 ||
            context.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT) ==
            PackageManager.PERMISSION_GRANTED
}
