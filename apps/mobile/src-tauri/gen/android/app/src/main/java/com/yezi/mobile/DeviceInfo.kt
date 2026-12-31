package com.yezi.mobile

import android.app.Activity
import android.os.Build
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.concurrent.Executors

private val archiveReader = Executors.newSingleThreadExecutor()

@TauriPlugin
class DeviceInfo(activity: Activity) : Plugin(activity) {
    private val context = activity.applicationContext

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
