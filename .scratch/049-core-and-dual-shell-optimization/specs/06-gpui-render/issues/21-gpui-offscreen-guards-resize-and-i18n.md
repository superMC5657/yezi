# Issue 21 · 离屏视图路由守卫、Resize/主题防抖与零拷贝 `i18n::t_static`

Status: resolved
Blocked by: 19

[S06 · GPUI 目录索引、图像与离屏视图](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [19](19-gpui-catalog-zero-clone-and-indexes.md)。直接后续为 [26](../../08-shared-models/issues/26-unified-locales-and-design-tokens.md)（S08）。

## 目标与复现输入

1. 常驻 `ViewRouter` 的 4 个视图（`InstalledView`、`FavoritesView`、`PendingView`、`SettingsView`）在离屏时仍响应每次 `AppStore` notify 清空自身缓存并 `cx.notify()`。
2. `SettingsView`（`views/settings/mod.rs:299-304`）对其 6 个本身已是独立 `Entity` 的子分组又挂了 6 个 `cx.observe`，任一子输入变化引发整页设置重绘。
3. `FeaturedCardGrid`（`components/app_card.rs:1619-1639`）在 `(prev.width_px - width_px).abs() > 0.5` 时即 `cx.notify()`，即便列数 `cols` 未变且 `render()` 不读 `width_px`，导致每次 1px 拖动触发 6–7 次级联重绘。
4. `sync_library_settings`（`stores/app_store/settings.rs:47-65`）在每次任意设置保存时无条件重置 `Locale` 与 `YeziTheme` Global，触发 `MainShellView` 双次 `window.refresh()` 与 `gpui_component::Theme` 重建。
5. `MainShellView` 依赖 `ViewShell`/`Sidebar` 间接刷新挂载 `modal_host`；`AppIcon` 每帧解析被丢弃的 `icon_bg` 且有图时仍分配 `get_initials`；`i18n::t` 返回生命周期绑定 `&str` 导致视图大量 `t(...).to_string()` 分配。

## 生产入口

- `apps/gpui/src/views/{installed/mod.rs:130-145,favorites/mod.rs:228-242,pending/mod.rs:80-92,settings/mod.rs:288-310}`
- `apps/gpui/src/components/{app_card.rs:1615-1645,app_icon.rs:275-305,380-400}`
- `apps/gpui/src/stores/app_store/settings.rs:45-70`
- `apps/gpui/src/shell/{main_shell.rs:70-75,130-210,sidebar.rs:70-80}`
- `apps/gpui/src/i18n.rs:10-20, 115-180, 285-305`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **离屏视图路由守卫**：为 `InstalledView`、`FavoritesView`、`PendingView`、`SettingsView` 的 `app_store` observer 增加活跃路由检查（离屏仅标脏位、不调 `cx.notify()`，重新切回路由时若脏则重建缓存）。
2. **消除冗余刷新与 Resize 风暴**：
   - 移除 `SettingsView` 对 6 个子分组 `Entity` 的多余父级 `cx.observe`；
   - `FeaturedCardGrid` 仅当计算出的 `cols` 实际改变时才调用 `cx.notify()`；
   - `sync_library_settings` 对比当前 `Locale` 与 `theme`/`ui_scale`/`font_size`，仅当值真正变化时才更新对应 Global；
   - `MainShellView` 常驻挂载 `self.modal_host`（空栈时内部短返 `div()`）或显式监听 `modal_stack.is_empty()` 跳变，消除隐式刷新耦合。
3. **单帧微分配清理**：
   - 清理 `AppIcon` 中被丢弃的 `icon_bg` 解析，并将 `get_initials(&self.name)` 延后到 `decoded.is_none()` 占位分支；
   - 在 `i18n.rs` 新增零拷贝 `pub fn t_static(locale: Locale, key: &'static str) -> SharedString`，替换 `Sidebar`、`LatestView`、`CategoriesView`、`SearchResultsView`、`SettingsView`、`StarredFeed` 等渲染热路径中的 `t(...).to_string()`。

## 实施验收清单

- [x] 单测验证当当前路由为 `Featured` 时，变更 `AppStore` 触发 `InstalledView`/`FavoritesView`/`PendingView`/`SettingsView` 离屏计数为 0，切回目标路由后数据立即可见且最新。
- [x] 单测验证 `FeaturedCardGrid` 在同列宽范围内连续变化宽度不触发 `cx.notify()`，跨列宽断点时触发 1 次。
- [x] 单测验证保存与主题/语言无关的设置（如 `auto_check_updates`）时不触发 `YeziTheme` / `Locale` 变更通知；保存主题或语言时正常刷新。
- [x] 单测验证 `MainShellView` 在任意路由打开/关闭弹窗正常挂载与销毁；`cargo test --locked -p yezi-gpui` 全绿，并用 `YEZI_FRAME_TRACE=1` 记录帧耗时对比。

## 边界与交付

不改变视觉布局、快捷键与弹窗层级语义。

## Comments

- 精确前件 `e9a6f5f2f81ff34b9174857f52983b1ef4b73fb2`；仅用同一份 GPUI TestPlatform 夹具验证。由真实 ViewRouter、AppStore 通知、应用的可视行及 Settings 的现用控件验证四视图；在精选页连续交替提交 24 次，再逐页返回，只显示最后提交的数据。不是仅检查 Store 或扫描代码。
- 同列区间 811–834 px 保留测量回调且实际仍是 4 列，内部状态通知 24→0；跨到 799 px 实际改成 2 列，两版都仅发 1 次。24 次精选页数据变化对四个离屏实体均由 24→0，空闲对照始终 0、活跃对照确实触发。真实 Settings 的目录展开操作由 1→0 次冗余父实体通知，仍显示/收起编辑区；GPUI 内部按脏节点合成时可以重画祖先，不等同于父渲染完全消失。
- 原实现中，真实 SQLite 保存与确认回执使无关、变更、重复值均发布 2 次 Locale + 2 次主题。候选无关 `update_frequency` 和同值重复回执均为 0；主题、语言、UI 缩放与字号各只通知对应全局 1 次，数据库保存值逐次复核。保留已有系统外观响应与类型归一语义。
- 精选、已安装、收藏、收录池、设置 5 个路由的弹窗都实际挂载、Tab 焦点不漏到后台、Escape 卸载并恢复原焦点；原版这些行为本来就正常，最终用常驻的缓存 ModalHost 解除间接刷新依赖；栈为空时不截获鼠标。直接脏置空栈 Host 即可渲染，不广播 AppStore、不刷新窗口、不额外通知 MainShell。未把原版可用的键盘行为妄报为故障。长翻译值克隆共享内存；中、英、英文回退、静态缺失原键和动态缺失原键均保持，真实本地 SVG 六次热态绘制，首字母构造与无效渐变解析各 6→0；缺图仍实际构造首字母，回退尺寸和位置不变。
- Linux 最终候选：锁定构建生成的真实 GPUI 测试 ELF 全量执行 472 通过、0 失败，仓库 3 条手动 trace 负载 ignored，仅 Dot 云端规则三条单实例 socket 用例 filtered；退出 0。代码格式检查与 GPUI all-target 严格 Clippy 退出 0。初轮主题字面量保护正确拦住了测试源码中的渐变值；把相同值移到独立测试数据、保持原保护不变后复跑全绿。
- 性能复测：同一 Linux TestPlatform、锁定 debug/test 构建、同一输入，前后各 7 次独立进程，交替执行顺序。最终 ELF SHA-256：前 `84b2a7dcbd17bbdf37e77e81f3e044124dbfb394c9b6ad4f2219ebf77801af33`；后 `adad1feb86df9bfc4bf0dd2baa5e27376af927b3873aa6cbb9073ccb098870b1`。每轮 24 次离屏更新、25 次 resize、5 个路由各一次打开／Tab／Escape。逐轮报 nearest-rank p50/p95；下表是两端各自的轮次中位数，配对列另算每轮候选减基线的中位数，未排除离群样本。

  | 场景（毫秒） | p50 前→后 | p95 前→后 | p50 / p95 配对差 | ≤16.7 ms 前→后 |
  | --- | ---: | ---: | ---: | ---: |
  | 离屏：主壳 paint 入口间隔（每轮 47 样本） | 4.49→4.50 | 9.77→8.07 | −0.66 / −1.22 | 100%→100% |
  | Resize：一次更新、窗口 resize 和 Draw（25 样本） | 4.47→3.24 | 6.96→6.87 | −1.20 / −0.23 | 100%→100% |
  | 弹窗：主壳 paint 入口间隔（40 样本） | 10.17→9.08 | 30.65→31.18 | +0.31 / +2.06 | 77.5%→75% |
  | 弹窗：打开＋Tab＋关闭完整回合（5 样本） | 68.33→72.09 | 136.48→138.77 | +3.51 / +16.08 | 0%→0% |

- 离散性：离屏 paint p95 轮次范围 6.08–12.39→5.52–8.55 ms，5/7 对缩短；resize p50 3.70–6.33→2.78–9.23 ms，6/7 对缩短。首次“另发 Shell 通知”的候选完整弹窗 p50 49.30→71.28 ms，取消该实现并保留负控记录。常驻版本未重现这一级退化，但最终弹窗完整回合的 p95 本质为各轮最慢回合，前后 14/14 都在设置页；6/7 对较慢，前后的范围 95.53–176.33→111.61–198.64 ms。实际 paint p95 的范围 26.92–41.49→27.24–44.31 ms；不把边际中位数接近或结果存在噪声解释为已证实零回退，模态时延风险待验收判断。
- 这些是同机真实 GPUI TestPlatform 的绘制路径与墙钟/paint 入口间隔，不是屏幕呈现、原生刷新率、GPU 提交、真实设备列表滚动或输入到屏幕延迟。云环境没有可用原生显示端；未运行 Windows/macOS/Linux 原生桌面。

### 设置页模态尾部诊断（同 ELF 的 A/A 与 A/B）

- 在相同 Linux TestPlatform 的真实设置页里，按 **打开→draw / Tab→draw / Escape→draw** 分段。5 模式×3 独立进程；每进程预热 4 次、取 8 个完整回合。首先验证每次焦点进入、Tab 不出栈、关闭后焦点恢复且已关闭子树不可见；也验证栈空时可自主渲染的常驻宿主、旧槽未挂载对照，以及与打开弹窗同批的真实设置投影变化不丢。15 次均通过。诊断 ELF `e11e4ee8641134c9cacc8b712c2e49e3484af4371a3b73784d44a0cfbd6094ed` 的开关只在独立测试归档内，未加入产品。
- A/A 两边是同一 ELF 的常驻槽；A/B 只切回旧的条件挂载槽，其余 #21 逻辑固定。按打开、Tab、Escape 顺序，A/A 每块进程中位数之差的绝对最大值为 **8.91 / 6.18 / 4.72 ms**，旧槽相对常驻为 **4.45 / 3.15 / 3.91 ms**，均在 A/A 范围内，方向不稳定。常驻同一配置两组的分段 p95（24 样本）分别是 **73.37 / 49.34 / 40.11** 与 **44.15 / 48.97 / 50.68 ms**。此前七对里设置页完整回合的尾部差仍如实保留；这次没有把它定位为常驻槽导致的确定性退化，不能称零回退。
- 正常打开、关闭各走一次 Settings 观察、Settings notify、ViewShell 观察；压掉 Settings notify 后无绘制变化，仅通知 ModalHost 后三项均为 0，打开、Tab、Escape 仍是每段 Settings/内容各 Render 1 次、paint 2 次。Tab 本来没有 Store 通知，仍同样重画；同版 GPUI 的焦点切换会 `Window::refresh`，刷新帧不复用视图缓存。窄通知和旧槽都没有显示可重复的分段收益，因此不把诊断分支或改变事件语义的改动带进生产；保留原有功能与经验证的四路离屏、resize、设置全局和图标改善。以上仍不是原生显示帧测量。

- 可复测夹具：[单 ELF 诊断](../benchmarks/21-modal/README.md)。它只给一次性 Git 归档加测试，不编入产品，也不随交付附带任何 ELF。
- 实现与关联验证提交：`1ef6c691`。
