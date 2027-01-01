# Android 09-03 · 清单源编辑、同步与详情缓存

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [09-02](./02-network.md)

**后续回归**　[09A-03](../../android-09a-platform/issues/03-regression.md) 复核文档授权、坏源和离线恢复。

## 交付

保留官方源和内置种子。提供附加源增删、校验、风险确认、损坏恢复、手动同步和启动同步结果确认。支持远程清单和用户经系统文档选择器授权的本地清单。由壳传入受控读取结果，核心统一校验，不把 Android 文档 URI 当成本地文件路径。详情 TTL 取自核心配置。

桌面行为参照 `get_startup_catalog_sync_token`、`acknowledge_startup_catalog_sync`、`sync_catalog`、`consume_startup_catalog_synced`。

## 验收

- [x] 覆盖文档授权失效、重复源、无效地址、单源失败、304、坏清单及写库失败。保留最后一次有效目录及本地覆盖。
- [x] 同步期间切页和并发刷新不重复提交。旧令牌不能清除新通知，TTL 不改变资产页手动刷新策略。

## Comments

### 2027-01-01 · 开发验收

通过隔离验收。基线 6f2ce716，核心和系统文档桥 538bc337，最终应用 bd7b1f68。Windows x64、Rust 1.101.0、JDK 24、Kotlin 2.3.10、Chromium 141。见[命令与设备记录](../evidence/README.md)。

- Tauri sync_catalog 和 GPUI catalog_sources 复用 catalog 门面。移动授权标识与普通路径分开，文档受限读取后走同一套校验、合并及 SQLite 事务。`cargo test --locked --offline -p yezi-core --lib -- catalog_ttl_never services::catalog_sync` 33/33。覆盖 304、坏清单、损坏列表恢复、许可、单源失败、失效授权、写库异常保留目录与本地覆盖。详情 TTL 0 和 1440 下验证缓存与主动刷新区分。首次本地覆盖夹具缺主页，修复后复跑通过。
- `cargo test --locked --offline -p yezi-mobile --lib session::` 22/22，含合并并发、来源修订号、重载和旧令牌。[Rust 节选](../evidence/rust.txt)。`pnpm --dir apps/mobile check` 157/157，含启动及清单 19。重复源、无效地址、确认取消、导入前旧结果及同文档续权均有测试。浏览器固定慢同步期间切页，[返回后显示完成](../evidence/browser/mobile-network-en.png)。
- API 36 选择文档，[坏清单](../evidence/device/36-bad.png)后重选同一标识恢复。最终包[移走文档](../evidence/device/36-missing.png)保留旧目录，恢复文件后新标识须[再次确认](../evidence/device/36-risk.png)，同步成功后杀进程仍可[断网搜索](../evidence/device/36-search.png)。系统完全撤销持久授权、线上远程源未实测，使用固定响应。ARM64 真机受阻。

### 2027-01-01 · 两轮评审复验

基线 6f2ce716，开发交付 abf2e30b，修复 77a45c71、f5d4f6e1。Windows x64、Rust 1.101.0、pnpm 10.33.0、Tauri CLI 2.11.4、JDK 24.0.2、NDK 29、adb 37。详见[固定提交、两轴发现、命令和未跑项](../evidence/review/README.md)。

- 隔离验收通过。API 36 系统选择器混合新文档与无效地址，[拒绝保存](../evidence/review/device/36-b-error.png)后只删错行，无需重选，[离线同步 435 项](../evidence/review/device/36-b-saved.png)。移走文件后[部分失败](../evidence/review/device/36-final-missing.png)，回收重开[仍能断网搜索](../evidence/review/device/36-final-search.png)。第一轮另测坏 JSON 保留旧目录。
- `cargo test --locked --offline --workspace -- --skip test_proxy_ping` 2940 通过、0 失败。[定向回归](../evidence/review/rust.txt)覆盖清单修订号竞争、慢源、同日离线检查、重复源、304、写库失败、本地覆盖、独立通知、旧令牌及详情 TTL。`pnpm --dir apps/mobile check` 170/170，含清单 15、启动 13，覆盖重连再次断网及跨页刷新。原生 `./gradlew.bat --offline :app:testUniversalDebugUnitTest --rerun-tasks` 18/18。ARM64 真机受阻，系统直接撤权及真实第三方远程源未跑，使用固定响应和文件移走。
