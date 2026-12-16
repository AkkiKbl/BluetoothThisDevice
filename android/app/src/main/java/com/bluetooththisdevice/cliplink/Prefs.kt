package com.bluetooththisdevice.cliplink

import android.content.Context

/** Remembers which paired PC to connect to. */
object Prefs {
    private fun sp(c: Context) = c.getSharedPreferences("cliplink", Context.MODE_PRIVATE)

    fun address(c: Context): String? = sp(c).getString("address", null)
    fun name(c: Context): String? = sp(c).getString("name", null)

    fun save(c: Context, address: String, name: String) {
        sp(c).edit().putString("address", address).putString("name", name).apply()
    }
}
