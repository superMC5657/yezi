package com.yezi.mobile

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import java.io.File

/** Only web pages leave the app. Other schemes could start an installer or another app's private entry. */
internal fun isWebLink(url: String): Boolean =
    url.matches(Regex("https?://[^\\s/@]+(?:[/?#]\\S*)?"))

internal fun isCopiedImage(name: String) = name.matches(Regex("[0-9]+\\.png"))

internal fun MainActivity.openLink(url: String) {
    require(isWebLink(url))
    startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE))
}

private fun MainActivity.copy(clip: ClipData) =
    checkNotNull(getSystemService(ClipboardManager::class.java)).setPrimaryClip(clip)

internal fun MainActivity.copyText(text: String) {
    require(text.isNotEmpty())
    copy(ClipData.newPlainText("YeZi", text))
}

/** Rust writes the picture into the folder the provider is limited to. The clipboard only gets a content URI. */
internal fun MainActivity.copyImage(name: String) {
    require(isCopiedImage(name))
    val file = File(cacheDir, "yezi/clipboard/$name")
    require(file.isFile)
    copy(ClipData.newUri(contentResolver, "YeZi", FileProvider.getUriForFile(this, "$packageName.clipboard", file)))
}
