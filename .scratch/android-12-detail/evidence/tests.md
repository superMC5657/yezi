# 测试记录

本页记录开发期产品 `6fa815a7`，最终产品的结果见[评审与复验](review/README.md)。表中「此后没有改动」只适用于开发期。

2027-01-02，Rust 1.101.0 MSVC、Node 24.14.0、pnpm 10.33.0、Python 3.13.0。独立的 APPDATA、LOCALAPPDATA、TEMP 和 Cargo 输出目录，Cargo 离线。

## 命令与结果

| 命令 | 结果 | 提交 |
| --- | --- | --- |
| `cargo test --workspace --no-fail-fast` | 3010 通过，0 失败，59 忽略。基线 2996 | `8b0f0ab5`，此后没有改动 Rust |
| `cargo clippy --workspace --all-targets -- -D warnings`、`cargo fmt --all --check` | 通过 | 同上 |
| `python -B scripts/check-android-core.py` | AArch64 链接通过，仅依赖 libc、libdl、libm | 同上 |
| `cargo build --locked -p yezi-tauri -p yezi-gpui` | 通过 | 同上 |
| `pnpm --dir apps/mobile check` | 类型检查通过，14 文件 295 项通过。基线 269 | `6fa815a7` |
| `pnpm --dir apps/tauri check` | 198 文件 2593 通过，1 跳过。与基线相同 | `c1e414f9` |
| `pnpm --dir apps/tauri build` | 通过 | `c1e414f9` |
| `pnpm --dir apps/tauri build:demo` | 通过 | `334ab436`，此后没有改动 apps/tauri |
| Gradle `testUniversalDebugUnitTest`，安装与浏览两种配置 | 各 27 项通过 | `c1e414f9`，Kotlin 之后未改 |
| `tauri android build` 两种配置与 `check_apk.py` | 通过，v2 签名通过 | `6fa815a7` |
| `python -B apps/mobile/tests/test_check_apk.py` | 9 通过 | `c1e414f9` |

被忽略的 59 项需要真实安装包、外部程序或联网，没有单独运行。

## 验收对应的用例

前端用例在 [detail.test.tsx](../../../apps/mobile/tests/detail.test.tsx)，图标用例在 [icons.test.tsx](../../../apps/mobile/tests/icons.test.tsx)。三组能力指 Android 安装、Android 浏览和宿主模拟 iOS。

| 验收 | 用例 |
| --- | --- |
| 01 ① 图标回填与对齐、标记优先级 | 前端 `shows the project facts, puts the verified mark first…`，回放 [320 像素大字号](visual/mobile-detail-large.png) |
| 01 ② 无设备信息 | 宿主 `reads_without_a_device` 在三组场景内调用，前端 `offers only what $platform $install can do with each file` |
| 01 ③ 离线缓存与无证据 | 图标批量回填用例，[设备离线记录](device/install-offline.txt)。没有推荐时不显示该区块 |
| 01 ④ 不重复记录、快速跳转 | 前端 `counts a view once, survives a rebuild and clears the list`、`goes through a related project and back on a slow network…`，核心 `cleared_views_stay_hidden_until_the_app_is_opened_again` |
| 01 图标轮换 | 前端 `cycles the icon only outside the catalog and keeps the old one when that fails` |
| 02 ① 局部滚动、阅读位置 | 前端 `returns to the reading position and the chosen language…`，回放断言没有水平溢出 |
| 02 ② 外链和复制不可用 | 前端 `reports a refused copy or link and leaves the text in place`，宿主 `handoffs_need_the_capability_a_safe_payload_and_a_native_receipt` |
| 02 ③ 缺图、超时、旧正文 | 前端 `keeps saved text readable and names a %s failure` 四种原因、`separates an unread README from a missing one…`、`marks missing pictures and fetches them again on request`，核心 `readme_reads_the_local_copy_first_and_explains_why_it_was_not_updated` |
| 02 ④ 预览 | 前端 `previews pictures with pinch, pan, reset, switching and Back`、`leaves a preview entry behind when the page was rebuilt…` |
| 02 ⑤ 不执行脚本 | 前端 `renders repository text without running it or letting it reach a command`、`jumps to chapters from links and the outline` |
| 03 ① 文件名、架构、大小、依据 | 核心 `files_list_every_format_without_a_device_and_never_expose_addresses`，回放含长文件名 |
| 03 ② 三种能力 | 前端 `offers only what $platform $install can do with each file` |
| 03 ③ 切换、刷新后重新确认 | 前端 `never offers a mismatched file and asks again after the release changed`，核心 `requests_need_a_current_listed_file_and_are_separate_from_apk_selections`、`files_of_a_transferred_repository_name_its_new_home_and_stay_locked` |
| 03 ④ 取消、摘要错误、不可写 | 核心 `saving_survives_cancel_and_unwritable_targets_and_only_trusts_written_bytes`、`unproven_files_stay_unverified_and_contradicted_ones_are_never_offered`、`cancel_retry_and_late_results_never_touch_the_newer_attempt`、`a_replaced_or_tampered_file_is_not_written_and_restart_keeps_nothing`，Kotlin `FileExportsTest`，前端 `exports a file through the picker without any APK download or install`、`names a rejected export request…` |
| 跨端路径 | 前端 `goes through a related project and back on a slow network without mixing the two`，[设备慢网记录](device/install-slow-return.txt) |
