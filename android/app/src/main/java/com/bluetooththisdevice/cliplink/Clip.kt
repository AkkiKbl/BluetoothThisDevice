package com.bluetooththisdevice.cliplink

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context

/** Clipboard helpers. Reading only works while one of our activities is in the foreground. */
object Clip {
    fun readText(context: Context): String? {
        val cm = context.getSystemService(ClipboardManager::class.java)
        return cm.primaryClip?.takeIf { it.itemCount > 0 }
            ?.getItemAt(0)?.coerceToText(context)?.toString()
    }

    fun writeText(context: Context, text: String) {
        val cm = context.getSystemService(ClipboardManager::class.java)
        cm.setPrimaryClip(ClipData.newPlainText("From PC", text))
    }
}
