# ADR-0032：新芽品牌图标的渠道配色与尺寸适配

- 状态：Accepted
- 日期：2026-11-30
- 取代：ADR-0005（跨平台多模式应用图标）
- 实现：`scripts/gen-app-icon.mjs`、`assets/brand/`、`xtask/src/icons.rs`、`xtask/src/bundle.rs`、`apps/gpui/build.rs`、`apps/gpui/src/assets.rs`、`apps/tauri/src/components/BrandLogo.tsx`、`apps/tauri/index.html`

## 1. 背景

品牌图标是一个马克笔一笔画成的新芽（茎、右叶、左叶），放在白色圆角底板上。落笔重、墨色深，越往收笔越细、越淡，拐弯处笔速放慢，墨色略深、笔画略粗。

Stable 与 Preview 可以同时安装。图标颜色帮助用户在任务栏和应用窗口里区分两个渠道。白底卡片在浅色和深色背景上都有足够对比度，图标不跟随明暗主题切换。

## 2. 决策

### 2.1 渠道配色

两种配色都使用白底（`#FFFFFF`）。表中的深浅色是渐淡曲线的插值端点，小尺寸版限制渐淡幅度，以保留收笔处的对比度。

| 使用范围 | 笔画深色 → 浅色 | 描边 | SVG 目录 | 生成图标目录 |
|---|---|---|---|---|
| Tauri、GPUI Stable、文档和网站 | `#146E37` → `#96E2AA` | `#DDE7E0` | `assets/brand/` | `assets/brand/icons/` |
| GPUI Preview | `#0C0C0C` → `#BCBCBC` | `#E3E3E3` | `assets/brand/preview/` | `assets/brand/icons/preview/` |

### 2.2 母版由脚本生成

脚本 `scripts/gen-app-icon.mjs` 用互相重叠的圆形笔印模拟变宽笔画和沿路径渐淡的墨色。两种配色共用中心线、压力曲线和渐淡曲线。同一尺寸的笔印位置和半径完全一致。每个 SVG 目录都包含以下两份文件，由脚本生成，不手工编辑。

| 文件 | 用途 | 和母版的差异 |
|---|---|---|
| `app-icon.svg` | ICO 的 64/96/256 档，以及 ICO 以外大于 32 px 的桌面图标 | 标准版 |
| `app-icon-small.svg` | 网页标签图标、应用内 Logo、`32x32.png`、`Square30x30Logo.png`、ICO 的 16/20/24/32/40/48 档和 xtask 生成的 ICNS 的 16/32 px 档 | 底板边距更小、笔画更粗、收尾不那么尖、颜色不会淡到最浅，保证缩小后仍认得出 |

### 2.3 烘焙流程

```bash
pnpm icons                          # 生成两种配色的 SVG 和平台图标
pnpm icons --svg-only               # 只生成两种配色的四份 SVG
cargo xtask icons --channel preview # 从现有 Preview SVG 生成桌面图标
```

脚本使用 `tauri icon` 生成绿色平台图标，按尺寸重组 ICO 并替换小尺寸 PNG，再调用 `cargo xtask icons --channel preview` 生成黑灰色 PNG、ICO 和 ICNS。单独调用 `cargo xtask icons` 时默认使用 Stable，`--output-dir` 可覆盖所选渠道的输出目录。

ICO 的第一个条目固定为 48 px：Tauri 把 ICO 的第一个条目嵌进程序当作运行时窗口图标，窗口无边框，任务栏只拿到这一张位图并自行缩放。48 px 正好是 150% 缩放下的任务栏尺寸，更低缩放下只会缩小；如果第一个条目是 16 px，任务栏会把它放大 3 倍，图标发糊。

### 2.4 应用内 Logo

Tauri 的 `BrandLogo` 直接引用 `assets/brand/app-icon-small.svg`。GPUI 在编译时按 `YEZI_GPUI_CHANNEL`（默认 `preview`）嵌入对应的 `app-icon-small.svg`，由 `YeziIcon::BrandSprout` 通过逻辑路径 `icons/brand/yezi-sprout.svg` 加载。

## 3. 后果

- 只需维护一份笔画定义，改图标就是改脚本参数再跑一遍。
- 不提供 iOS 的 Dark / Tinted 外观和 Android 主题图标的单色蒙版。Android 启动器沿用绿色标准版和白底，应用内使用小尺寸版，见 [ADR-0044](0044-android-shell.md)。
