package com.yezi.mobile

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import org.json.JSONArray
import org.json.JSONObject

private val packagePattern = Regex("[a-zA-Z][a-zA-Z0-9_]*(\\.[a-zA-Z][a-zA-Z0-9_]*)+")
private val declared = BuildConfig.YEZI_QUERIES.split(',').toSet()

internal fun validTarget(name: String) = name.length <= 255 && packagePattern.matches(name) &&
    name != BuildConfig.APPLICATION_ID && name != "com.yezi.mobile" && name != "com.yezi.mobile.debug"

internal data class PackageIdentity(val version: Long, val signers: List<String>) {
    init {
        require(version > 0 && signers.isNotEmpty() && signers.distinct().size == signers.size)
        require(signers.all { it.matches(Regex("[a-f0-9]{64}")) })
    }

    fun toJson() = JSONObject().apply {
        put("versionCode", version.toString())
        put("signerSha256", JSONArray(signers))
    }
}

private fun JSONArray.fingerprints() =
    List(length()) { getString(it).lowercase() }.sorted()

internal fun JSONObject.expectedIdentity() =
    PackageIdentity(getString("versionCode").toLong(), getJSONArray("signerSha256").fingerprints())

internal data class PackageObservation(
    val status: String,
    val identity: PackageIdentity? = null,
    val facts: JSONObject? = null
) {
    fun matches(expected: PackageIdentity?) = if (expected == null) status == "absent"
        else status == "visible" && identity == expected

    fun toJson() = JSONObject().put("status", status).put("installed", facts)
}

internal fun missingPackage(sdk: Int, explicitlyDeclared: Boolean) =
    PackageObservation(if (sdk < 30 || explicitlyDeclared) "absent" else "unknown")

// A newly synced catalog entry may not be visible to this APK. A positive
// observation is still usable, but a filtered miss must preserve the old row.
@Suppress("DEPRECATION")
internal fun Context.observePackage(name: String): PackageObservation {
    check(BuildConfig.YEZI_INSTALL && validTarget(name))
    val unknown = PackageObservation("unknown")
    val info = try {
        packageManager.getPackageInfo(name, signerFlags())
    } catch (_: PackageManager.NameNotFoundException) {
        return missingPackage(Build.VERSION.SDK_INT, name in declared)
    } catch (_: Exception) {
        return unknown
    }
    if (info.packageName != name) return unknown
    return try {
        val facts = packageFacts(info)
        val identity = PackageIdentity(facts.getLong("version_code"), facts.getJSONArray("signer_sha256").fingerprints())
        PackageObservation("visible", identity, facts)
    } catch (_: Exception) {
        unknown
    }
}

// An explicitly linked app can have a different installer of record.
// Let the system show its own uninstall confirmation for either origin.
@Suppress("DEPRECATION")
internal fun MainActivity.startPackage(name: String, expected: PackageIdentity, uninstall: Boolean) {
    check(observePackage(name).matches(expected))
    if (uninstall) {
        val uri = Uri.fromParts("package", name, null)
        uninstaller.launch(Intent(Intent.ACTION_UNINSTALL_PACKAGE, uri).putExtra(Intent.EXTRA_RETURN_RESULT, true))
    } else {
        val launch = checkNotNull(packageManager.getLaunchIntentForPackage(name))
        check(launch.component?.packageName == name)
        startActivity(launch)
    }
}
