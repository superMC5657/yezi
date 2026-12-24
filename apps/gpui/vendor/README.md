# 带本地补丁的 GPUI 源码

`gpui_platform_windows/` 是 crates.io 上 `gpui_platform_windows 0.3.0` 的源码（提交 `531fd5df`，Zed Industries，Apache-2.0，许可全文见其中的 `LICENSE-APACHE`），由根目录 `Cargo.toml` 的 `[patch.crates-io]` 启用。其余 GPUI crate 直接使用 crates.io 版本。

补丁处都带有 `YeZi:` 注释，清单如下：

| 补丁 | 文件 | 作用 |
|---|---|---|
| Win10 无边框窗口 | `events.rs`、`window.rs` | Win10 只在左、右、下三边画 1px 系统边框，浅色界面上是三条深色线。改为内容区覆盖整个窗口，阴影由 DWM 保留，缩放边缘在窗口内侧判定；边缘盖在内容上，按下时交给系统缩放，内容收不到。来自 quiet-md 的补丁 0092（MIT，见根目录 `NOTICE`）；上游问题 zed#63812 |
| 滚轮平滑 | `wheel_glide.rs`、`events.rs`、`window.rs` | 滚轮每拨一格在 140 ms 内减速滑完，不再一帧跳过几行。触控板、高分辨率滚轮、按住 Ctrl / Alt / Win，以及系统关闭动画时保持原样。计算部分的测试由 `apps/gpui/tests/wheel_glide.rs` 运行 |
| 窗口深浅跟随应用主题 | `platform.rs`、`window.rs`、`events.rs` | 补上 Windows 端缺少的 `set_window_appearance`。系统按窗口的深浅标志给 Mica 和边框上色，该标志原本只跟随系统，应用选了相反的主题时会出现深色界面配浅色材质 |

## 升级 GPUI

1. 用新版本的 `src/`、`Cargo.toml`、`LICENSE-APACHE` 覆盖本目录，单独提交。
2. 按补丁清单逐项确认上游是否已修复；未修复的重新打上，每项一个提交。
3. 补丁清单清空时，删除本目录和 `[patch.crates-io]`。
