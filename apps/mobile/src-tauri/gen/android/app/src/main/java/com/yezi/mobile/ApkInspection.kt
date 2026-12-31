package com.yezi.mobile

import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject
import org.xmlpull.v1.XmlPullParser
import java.io.DataInputStream
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

private const val ANDROID = "http://schemas.android.com/apk/res/android"
private const val MANIFEST = "AndroidManifest.xml"
private val attemptId = Regex("[0-9a-f]{32}")

private data class Manifest(val name: String, val split: Boolean, val minSdk: Int)

// PackageManager may return null for an isolated split or a newer minimum SDK.
// Read the compiled manifest through the framework, without loading package code.
private fun manifest(pm: PackageManager, file: File): Manifest {
    // WebView adds its own AndroidManifest.xml to the application's asset search
    // path. Give only this candidate's compiled XML a unique resource name.
    val copy = File(file.parentFile, "manifest.zip")
    val resource = "manifest-${file.parentFile!!.name}.xml"
    require(copy.createNewFile())
    try {
        ZipFile(file).use { zip ->
            val entry = requireNotNull(zip.getEntry(MANIFEST))
            require(entry.size in 1..8_388_608L)
            ZipOutputStream(copy.outputStream()).use { out ->
                out.putNextEntry(ZipEntry(resource))
                zip.getInputStream(entry).use { input ->
                    val buffer = ByteArray(8192)
                    var left = entry.size
                    while (left > 0) {
                        val n = input.read(buffer)
                        require(n > 0 && n <= left)
                        out.write(buffer, 0, n)
                        left -= n
                    }
                    require(input.read() == -1)
                }
            }
        }
        return parseManifest(pm, copy.path, resource)
    } finally {
        copy.delete()
    }
}

private fun parseManifest(pm: PackageManager, path: String, resource: String): Manifest {
    val archive = ApplicationInfo().apply {
        packageName = "com.yezi.archive"
        sourceDir = path
        publicSourceDir = path
    }
    val assets = pm.getResourcesForApplication(archive).assets
    assets.openXmlResourceParser(resource).use { xml ->
        while (xml.next() != XmlPullParser.START_TAG) {
            require(xml.eventType != XmlPullParser.END_DOCUMENT)
        }
        require(xml.name == "manifest")
        val name = requireNotNull(xml.getAttributeValue(null, "package"))
        var split = !xml.getAttributeValue(null, "split").isNullOrEmpty() ||
            xml.getAttributeValue(null, "configForSplit") != null ||
            xml.getAttributeBooleanValue(ANDROID, "isFeatureSplit", false) ||
            xml.getAttributeBooleanValue(ANDROID, "isSplitRequired", false) ||
            !xml.getAttributeValue(ANDROID, "requiredSplitTypes").isNullOrBlank()
        var minSdk = 1
        while (xml.next() != XmlPullParser.END_DOCUMENT) {
            if (xml.eventType != XmlPullParser.START_TAG || xml.depth != 2) continue
            when (xml.name) {
                "uses-sdk" -> minSdk = xml.getAttributeIntValue(ANDROID, "minSdkVersion", 1)
                "uses-split" -> split = true
            }
        }
        return Manifest(name, split, minSdk)
    }
}

// Only read the ELF header. An ABI directory alone cannot identify a library.
private fun verifyLibraryHeader(zip: ZipFile, entry: ZipEntry, abi: String) {
    val header = ByteArray(64)
    zip.getInputStream(entry).use { input ->
        val data = DataInputStream(input)
        data.readFully(header, 0, 52)
        if (header[4].toInt() == 2) data.readFully(header, 52, 12)
    }
    val elf = ByteBuffer.wrap(header).order(ByteOrder.LITTLE_ENDIAN)
    require(elf.getInt(0) == 0x464c457f && header[5].toInt() == 1 && header[6].toInt() == 1)
    val width = header[4].toInt()
    require(elf.getShort(16).toInt() == 3) // ET_DYN
    val machine = elf.getShort(18).toInt()
    require(when (abi) {
        "armeabi", "armeabi-v7a" -> width == 1 && machine == 40
        "arm64-v8a" -> width == 2 && machine == 183
        "x86" -> width == 1 && machine == 3
        "x86_64" -> width == 2 && machine == 62
        "riscv64" -> width == 2 && machine == 243
        "mips", "mips64" -> machine == 8 && width == (if (abi == "mips") 1 else 2)
        else -> false
    })
}

private fun nativeAbis(file: File): Set<String> = ZipFile(file).use { zip ->
    val abis = sortedSetOf<String>()
    var manifests = 0
    for (entry in zip.entries()) {
        val path = entry.name
        if (path == MANIFEST) manifests++
        if (!path.startsWith("lib/") || !path.endsWith(".so")) continue
        val parts = path.split('/')
        require(parts.size == 3 && parts[1].isNotBlank() && entry.size > 0)
        verifyLibraryHeader(zip, entry, parts[1])
        abis.add(parts[1])
    }
    require(manifests == 1)
    abis
}

@Suppress("DEPRECATION")
internal fun signerFlags(): Int = if (Build.VERSION.SDK_INT >= 28)
    PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES

@Suppress("DEPRECATION")
internal fun packageFacts(info: PackageInfo?): JSONObject {
    val modern = Build.VERSION.SDK_INT >= 28
    val signers = if (modern) info?.signingInfo?.apkContentsSigners else info?.signatures
    val sha256 = MessageDigest.getInstance("SHA-256")
    val fingerprints = signers.orEmpty().map {
        sha256.digest(it.toByteArray()).joinToString("") { b -> "%02x".format(b) }
    }.sorted()
    val version = if (modern) info?.longVersionCode else info?.versionCode?.toLong()
    return JSONObject().apply {
        put("package_name", info?.packageName)
        put("version_code", version ?: 0L)
        put("version_name", info?.versionName)
        put("signer_sha256", JSONArray(fingerprints))
    }
}

@Suppress("DEPRECATION")
internal fun inspectApk(context: Context, attempt: String): JSONObject {
    require(attemptId.matches(attempt))
    val file = File(context.filesDir.canonicalFile, "yezi/apk-downloads/$attempt/candidate.apk")
    require(file == file.canonicalFile && file.isFile)
    val abis = nativeAbis(file)
    val path = file.path
    val pm = context.packageManager
    val manifest = manifest(pm, file)
    val info = pm.getPackageArchiveInfo(path, signerFlags() or PackageManager.GET_META_DATA)
    if (info == null) {
        require(manifest.split || manifest.minSdk > Build.VERSION.SDK_INT)
    } else {
        require(info.packageName == manifest.name)
    }
    val app = info?.applicationInfo
    val split = manifest.split || !info?.splitNames.isNullOrEmpty() ||
        app?.metaData?.getBoolean("com.android.vending.splits.required") == true
    return packageFacts(info).apply {
        put("package_name", manifest.name)
        put("min_sdk", app?.minSdkVersion ?: manifest.minSdk)
        put("split", split)
        put("native_abis", JSONArray(abis))
        put("device_sdk", Build.VERSION.SDK_INT)
        put("device_abis", JSONArray(Build.SUPPORTED_ABIS))
        put("system_version", Build.VERSION.RELEASE)
    }
}
