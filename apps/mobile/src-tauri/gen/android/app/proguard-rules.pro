# The Rust bridge instantiates this class by its fully qualified name.
-keep class com.yezi.mobile.DeviceInfo {
    public <init>(android.app.Activity);
    public void *(app.tauri.plugin.Invoke);
}

# Rust calls this method through JNI even when the CLI-generated rules are absent.
-keep class com.yezi.mobile.TauriActivity {
    public app.tauri.plugin.PluginManager getPluginManager();
}
