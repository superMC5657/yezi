# The Rust bridge instantiates this class by its fully qualified name.
-keep class com.yezi.mobile.DeviceInfo {
    public <init>(android.app.Activity);
    public void read(app.tauri.plugin.Invoke);
    public void inspect(app.tauri.plugin.Invoke);
}
