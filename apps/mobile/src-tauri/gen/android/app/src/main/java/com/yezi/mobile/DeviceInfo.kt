package com.yezi.mobile

import android.app.Activity
import android.os.Build
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@TauriPlugin
class DeviceInfo(activity: Activity) : Plugin(activity) {
    @Command
    fun read(invoke: Invoke) {
        invoke.resolve(JSObject().apply {
            put("system_version", Build.VERSION.RELEASE)
            put("abis", JSArray(Build.SUPPORTED_ABIS))
        })
    }
}
