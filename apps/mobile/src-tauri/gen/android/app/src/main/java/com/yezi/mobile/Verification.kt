package com.yezi.mobile

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.PersistableBundle

internal fun runVerification(resumed: Boolean, action: () -> Unit): Boolean {
    if (!resumed) return false
    return try {
        action()
        true
    } catch (_: Exception) {
        false
    }
}

internal fun validUserCode(code: String) = code.matches(Regex("[A-Z0-9]{4}-[A-Z0-9]{4}"))

internal fun MainActivity.copyUserCode(code: String) {
    require(validUserCode(code))
    val clip = ClipData.newPlainText("GitHub", code)
    clip.description.extras = PersistableBundle().apply {
        putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true)
    }
    checkNotNull(getSystemService(ClipboardManager::class.java)).setPrimaryClip(clip)
}
