package com.yezi.mobile

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.util.concurrent.Executors

private val archiveReader = Executors.newSingleThreadExecutor()
private val installWorker = Executors.newSingleThreadExecutor()

@TauriPlugin
class DeviceInfo(activity: Activity) : Plugin(activity) {
    private val context = activity.applicationContext

    private val window = activity as MainActivity
    private val network = NetworkStatus(context)

    @Command
    fun networkStatus(invoke: Invoke) = window.runOnUiThread { network.start(invoke) }

    private fun verify(invoke: Invoke, action: MainActivity.() -> Unit) = window.runOnUiThread {
        val done = runVerification(window === MainActivity.resumed) { window.action() }
        invoke.resolve(JSObject().apply { put("done", done) })
    }

    @Command
    fun openVerification(invoke: Invoke) = verify(invoke) {
        val uri = Uri.parse("https://github.com/login/device")
        startActivity(Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE))
    }

    @Command
    fun copyVerification(invoke: Invoke) = verify(invoke) {
        copyUserCode(invoke.getArgs().getString("userCode"))
    }

    @Command
    fun openLink(invoke: Invoke) = verify(invoke) { openLink(invoke.getArgs().getString("url")) }

    @Command
    fun copyText(invoke: Invoke) = verify(invoke) { copyText(invoke.getArgs().getString("text")) }

    @Command
    fun copyImage(invoke: Invoke) = verify(invoke) { copyImage(invoke.getArgs().getString("name")) }

    @Command
    fun saveExport(invoke: Invoke) = window.fileExports.save(invoke)

    @Command
    fun cancelExport(invoke: Invoke) = window.fileExports.cancel(invoke)

    override fun onDestroy(activity: androidx.appcompat.app.AppCompatActivity) {
        network.stop()
        window.fileExports.abandon()
        super.onDestroy(activity)
    }

    @Command
    fun pickCatalogDocument(invoke: Invoke) = window.catalogDocuments.pick(invoke)

    @Command
    fun retainCatalogDocument(invoke: Invoke) = window.catalogDocuments.retain(invoke)

    @Command
    fun readCatalogDocument(invoke: Invoke) = window.catalogDocuments.read(invoke)

    @Command
    fun rollbackCatalogDocument(invoke: Invoke) = window.catalogDocuments.release(invoke, rollback = true)

    @Command
    fun releaseCatalogDocument(invoke: Invoke) = window.catalogDocuments.release(invoke, rollback = false)

    @Command
    fun applyTheme(invoke: Invoke) {
        val args = invoke.getArgs()
        val dark = if (args.optBoolean("followSystem")) null else args.getBoolean("dark")
        window.runOnUiThread {
            val applied = window.applyTheme(dark)
            invoke.resolve(JSObject().apply { put("dark", applied) })
        }
    }

    @Command
    fun installEnabled(invoke: Invoke) {
        invoke.resolve(JSObject().apply {
            put("query", BuildConfig.YEZI_INSTALL)
            put("uninstall", BuildConfig.YEZI_INSTALL)
            put("install", installScope(BuildConfig.YEZI_INSTALL, Build.VERSION.SDK_INT))
        })
    }

    @Command
    fun installPermission(invoke: Invoke) {
        try {
            invoke.resolve(JSObject().apply { put("allowed", context.installAllowed()) })
        } catch (_: Exception) {
            invoke.reject("permission_unavailable")
        }
    }

    @Command
    fun installSettings(invoke: Invoke) {
        try {
            check(BuildConfig.YEZI_INSTALL)
            val settings = if (Build.VERSION.SDK_INT >= PER_SOURCE_INSTALL_API) {
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", context.packageName, null))
            } else {
                Intent(Settings.ACTION_SECURITY_SETTINGS)
            }
            checkNotNull(MainActivity.resumed).startActivity(settings)
            invoke.resolve(JSObject())
        } catch (_: Exception) {
            invoke.reject("settings_unavailable")
        }
    }

    private fun install(invoke: Invoke, operation: InstallSessions.(InstallTarget) -> JSONObject) {
        installWorker.execute {
            try {
                check(BuildConfig.YEZI_INSTALL)
                val response = InstallSessions(context).operation(invoke.getArgs().installTarget())
                invoke.resolve(JSObject(response.toString()))
            } catch (_: Exception) {
                invoke.reject("install_unavailable")
            }
        }
    }

    @Command
    fun createInstall(invoke: Invoke) = install(invoke, InstallSessions::create)

    @Command
    fun stageInstall(invoke: Invoke) = install(invoke, InstallSessions::stage)

    @Command
    fun commitInstall(invoke: Invoke) = install(invoke, InstallSessions::commit)

    @Command
    fun queryInstall(invoke: Invoke) = install(invoke, InstallSessions::query)

    @Command
    fun abandonInstall(invoke: Invoke) = install(invoke, InstallSessions::abandon)

    @Command
    fun queryPackage(invoke: Invoke) {
        installWorker.execute {
            try {
                val observation = context.observePackage(invoke.getArgs().getString("packageName"))
                invoke.resolve(JSObject(observation.toJson().toString()))
            } catch (_: Exception) {
                invoke.reject("package_unavailable")
            }
        }
    }

    private fun start(invoke: Invoke, uninstall: Boolean) {
        val started = try {
            val args = invoke.getArgs()
            checkNotNull(MainActivity.resumed).startPackage(args.getString("packageName"), args.expectedIdentity(), uninstall)
            true
        } catch (_: Exception) {
            false
        }
        invoke.resolve(JSObject().apply { put("started", started) })
    }

    @Command
    fun openPackage(invoke: Invoke) = start(invoke, false)

    @Command
    fun uninstallPackage(invoke: Invoke) = start(invoke, true)

    @Command
    fun inspect(invoke: Invoke) {
        val attempt = invoke.getArgs().getString("attemptId")
        archiveReader.execute {
            val result = try {
                JSObject(inspectApk(context, attempt).toString())
            } catch (_: Exception) {
                invoke.reject("invalid_apk")
                return@execute
            }
            invoke.resolve(result)
        }
    }

    @Command
    fun read(invoke: Invoke) {
        invoke.resolve(JSObject().apply {
            put("system_version", Build.VERSION.RELEASE)
            put("abis", JSArray(Build.SUPPORTED_ABIS))
        })
    }
}
