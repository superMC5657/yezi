# Android 07-01 · 建立我的应用与有限查询

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [06-03](../../android-06-install/issues/03-reconcile.md)

## 交付

只保存由叶子安装或用户明确关联的包。查询可见包，记录版本、签名与来源，区分已确认、不可见和已移除。

## 验收

- [x] 新目录条目、包名冲突、多渠道和手动关联均不可误接管。
- [x] 查询受限不清空记录。检查最终权限和网络请求，无全量包清单读取或上传。

## Comments

### 2027-01-01 · 有限查询和本机关联通过

固定基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`。被测实现 `0a4b7c917e2b3181ff64707bb79b42d5c9f82e47`。Rust 1.101.0、Tauri CLI 2.11.4、OpenJDK 24.0.2、Kotlin 2.3.10、adb 37、Android 16 API 36 x86_64、WebView 133。[入口、工具链与命令](../evidence/README.md)。

- `cargo test --locked --offline --workspace --no-fail-fast` 通过。目录冲突、额外来源、多渠道、未确认关联、预览后换包、迟到与重复查询见[核心与壳用例](../evidence/host.txt)。`./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` 13 项通过。
- 安装版 `python tests/check_apk.py <apk> arm64-v8a` 与 x86_64 均为 43 个具名查询，浏览版 x86_64 追加 `--browse` 为 0。均无全量查询权限。[最终清单和 ABI](../evidence/build.txt)。核心与 Kotlin 按项目和受管包查询，未使用设备应用清单枚举。[回放请求](../evidence/emulator/network.txt)仅含测试仓和用户选定的文件，账号场景用隔离 GraphQL 固定响应校验请求字段。
- `adb -s emulator-5578 install -r` 切换原样和回放壳，实测[受限](../evidence/emulator/07-restricted.png)仍保留 #26，恢复可见后重新确认。手动关联需[确认项目、包名和签名](../evidence/emulator/07-link.png)。异签同名包[保留旧记录](../evidence/emulator/07-conflict.png)。[外部变更和卸载实测](../evidence/emulator/package.txt)。浏览器固定响应另见[目视对照](../evidence/browser/README.md)。
- 未跑物理设备和 API 24–25，当前仅有专用 API 36 模拟器。未连接真实账号或上传用户数据。
