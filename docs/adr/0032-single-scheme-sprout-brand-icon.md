# ADR-0032：单一配色的新芽品牌图标

- 状态：Accepted
- 日期：2026-11-30
- 取代：ADR-0005（跨平台多模式应用图标）
- 实现：`scripts/gen-app-icon.mjs`、`assets/brand/app-icon.svg`、`assets/brand/app-icon-small.svg`、`assets/brand/icons/*`、`apps/tauri/src/components/BrandLogo.tsx`、`apps/tauri/index.html`

## 1. 背景

品牌图标是一个马克笔一笔画成的新芽（茎、右叶、左叶），放在白色圆角底板上。笔画模拟手写：落笔重、颜色深绿，越往收笔越细、越淡，拐弯处笔速放慢，墨色略深、笔画略粗。

明暗两套图标需要同时维护两份母版和两套应用内实现，而大多数桌面外壳（Windows `.ico`、macOS 14 及以前的 `.icns`）本来就只读一份静态图标。白底卡片放在浅色和深色背景上都有足够对比度，因此只保留一套配色。

## 2. 决策

### 2.1 只有一套配色

白底（`#FFFFFF`）、浅灰绿描边（`#DDE7E0`），笔画从 `#146E37` 渐变到 `#96E2AA`。应用内、系统外壳、文档和网站都用这一套，不跟随明暗主题切换。

### 2.2 母版由脚本生成

SVG 原生不支持沿路径的渐变，也不支持变宽描边，所以笔画输出为一串互相重叠的圆形笔印，每个笔印有各自的半径和颜色。笔画中心线、压力曲线和配色都写在 `scripts/gen-app-icon.mjs` 里，两份 SVG 母版不手工编辑。

| 文件 | 用途 | 和母版的差异 |
|---|---|---|
| `assets/brand/app-icon.svg` | ICO 的 64/96/256 档，以及 ICO 以外 32 px 以上的所有尺寸 | — |
| `assets/brand/app-icon-small.svg` | 网页标签图标、应用内 Logo、`32x32.png`、`Square30x30Logo.png`，以及 ICO 的 16/20/24/32/40/48 档（标题栏和任务栏在 100%–150% 缩放下取用的尺寸） | 底板边距更小、笔画更粗、收尾不那么尖、颜色不会淡到最浅，保证缩小后仍认得出 |

### 2.3 烘焙流程

```bash
pnpm icons            # 重新生成两份 SVG，并烘焙 assets/brand/icons/*
pnpm icons --svg-only # 只重新生成两份 SVG
```

脚本先用母版跑 `tauri icon` 生成全部平台图标，再按尺寸分别渲染两份母版，重新拼出 `icon.ico`（16/20/24/32/40/48 用小尺寸版，64/96/256 用母版），并替换对应的小 PNG。

ICO 的第一个条目固定为 48 px：Tauri 把 ICO 的第一个条目嵌进程序当作运行时窗口图标，窗口无边框，任务栏只拿到这一张位图并自行缩放。48 px 正好是 150% 缩放下的任务栏尺寸，更低缩放下只会缩小；如果第一个条目是 16 px，任务栏会把它放大 3 倍，图标发糊。

### 2.4 应用内 Logo

Tauri 的 `BrandLogo` 直接引用 `assets/brand/app-icon-small.svg`。GPUI 的 `YeziIcon::BrandSprout` 在编译时嵌入同一份 SVG，通过逻辑路径 `icons/brand/yezi-sprout.svg` 加载。两端均使用同一配色，与当前明暗主题无关。

## 3. 后果

- 只需维护一份笔画定义，改图标就是改脚本参数再跑一遍。
- 不再提供 iOS 的 Dark / Tinted 外观和 Android 主题图标的单色蒙版。将来要接入移动端时，需要另写 ADR 补充。
