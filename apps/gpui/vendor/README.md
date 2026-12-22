# 带本地补丁的 GPUI 源码

`gpui_platform_windows/` 是 crates.io 上 `gpui_platform_windows 0.3.0` 的源码（提交 `531fd5df`，Zed Industries，Apache-2.0，许可全文见其中的 `LICENSE-APACHE`），由根目录 `Cargo.toml` 的 `[patch.crates-io]` 启用。其余 GPUI crate 直接使用 crates.io 版本。

补丁处都带有 `YeZi:` 注释，清单如下：

（暂无）

## 升级 GPUI

1. 用新版本的 `src/`、`Cargo.toml`、`LICENSE-APACHE` 覆盖本目录，单独提交。
2. 按补丁清单逐项确认上游是否已修复；未修复的重新打上，每项一个提交。
3. 补丁清单清空时，删除本目录和 `[patch.crates-io]`。
