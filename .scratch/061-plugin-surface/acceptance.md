# 061 · 双端验收

基线为 `2bc82195` 加本期改动，Windows 10 x64。随附索引只改了两个 AI 服务的图标，插件 ZIP 逐字节不变，编译锁更新为 `737df6453935abe5095a683669f5e59ba8e1132fd918da19c53d143682d39f28`。

原包测试使用固定的 Bun 1.5.0、每轮新建的数据目录和本机回环服务。Tauri 经 IPC 测试程序调用，GPUI 经窗口测试程序调用，都没有启动安装包，也没有连接线上服务。

## 场景

| 场景 | 结果 | 依据 |
| --- | --- | --- |
| 全新目录：内置插件关闭，无进程、无请求 | 通过 | [`plugin_distribution`](../../crates/yezi-core/tests/plugin_distribution.rs) 与两端页面用例 |
| 启用翻译，接入 AI 服务，运行命令 | 通过，AI 服务为回环模拟 | `plugins/acceptance.ts`，两端各走 Magpie 与直连两条路径，每条 4 次 POST |
| 在 README 中确认、看结果、切回原文 | 通过 | 两端界面用例，含恶意输入、迟到结果、切换语言与应用 |
| 更新、回退、停用、清除数据 | 通过 | [运行时脚本](../../scripts/test-windows-plugin-runtime.ps1)与[市场脚本](../../scripts/test-windows-plugin-market.ps1) |
| 第三方 ZIP 安装、管理与卸载 | 通过 | 同上，两端各用 v1、v2 原包 |
| 本机签名市场安装、下架与撤销 | 通过 | 市场联调，两端各 8 次匿名 GET |
| 旧版数据目录升级 | 部分 | 登记格式没有变化。重启后的归类、设置、密钥与旧包升级由 `yezi-plugins` 用例覆盖，没有用旧版程序生成的数据目录实测 |

## 联调中修正的问题

- GPUI 安装无需配置的插件后，确认框停在「正在安装」且不能关闭。核心此时返回 `Done`，页面原先只处理了 `Setup`。已补常规回归用例。
- GPUI 从正文打开设置再关闭时，焦点没有回到命令按钮。
- 缺少 AI 服务的提示不再要求用户去「插件」页，因为弹窗中就能开启。

## 自动检查

- `yezi-plugins` 118 项，含默认忽略的 25 项。架构守卫 27 项。`plugin_distribution` 3 项。
- GPUI 704 项，Tauri Rust 34 项，另有默认忽略的专项用例由上面的脚本启用。
- Tauri `pnpm check`：198 个文件、2,580 项通过。
- `cargo fmt --check` 通过。Clippy 只剩 `window/linux.rs` 原有的 `chunks_exact_to_as_chunks` 提示。
- `yezi-core` 的 4 个安装器端到端用例失败，原因是文件被占用或暂存目录未清空。在未改动的 `2bc82195` 上结果相同，与本期无关：
  - `e2e_external_dedicated_dir_overlay_preserves_user_data`
  - `e2e_shared_install_uses_the_configured_directory_and_keeps_existing_files`
  - `e2e_yezi_portable_dir_install_upgrade_preserves_user_data_and_uninstalls`
  - `e2e_yezi_portable_dir_updates_and_uninstalls_after_the_app_rewrites_its_own_files`

## 画面

- Tauri 用 Demo 截图核对中文深色 1120 与英文浅色 747 两种宽度。
- GPUI 用真实窗口和 D3D11 核对插件页、确认条、详情、缺少服务、服务设置与结果，含中文浅色和英文深色。截图代码未保留。

## 未执行

- 真实 AI 推理。翻译质量、实际转发和计费没有验证，以上请求都由模拟服务应答。
- 用鼠标在两个正式程序中从头走完全部场景。
- [安装包资源脚本](../../scripts/test-windows-text-plugins.ps1)。它需要两份 NSIS 安装包，本期没有构建。
- 100% 至 150% 缩放和读屏软件只有自动化用例，没有人工核对。
- Linux 与 macOS。
