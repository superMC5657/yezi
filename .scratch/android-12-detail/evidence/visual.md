# 移动界面固定响应回放

本页记录开发期产品 `6fa815a7`，最终产品的结果见[评审与复验](review/README.md)。

2027-01-02，产品 `6fa815a7`，Chromium 141.0.7390.37，触控视口。[render.py](../../../apps/mobile/tests/render.py) 以固定响应替代核心，浏览器只加载构建产物，其他地址一律拒绝。34 张移动图和 2 张桌面演示图留在本地，不入库。

逐张检查了遮挡、挤压和截断。脚本另外断言没有水平溢出、控件不小于 44 像素、页面没有未处理异常。

| 场景 | 视口与显示 | 截图 |
| --- | --- | --- |
| 首屏、项目信息、相似项目 | 390 × 844 浅色 | [首屏](visual/mobile-detail-light.png) · [信息](visual/mobile-detail-facts-light.png) · [相似](visual/mobile-detail-similar-light.png) · [发布说明](visual/mobile-detail-release-light.png) |
| 同上 | 390 × 844 深色 | [首屏](visual/mobile-detail-dark.png) · [信息](visual/mobile-detail-facts-dark.png) · [相似](visual/mobile-detail-similar-dark.png) · [发布说明](visual/mobile-detail-release-dark.png) |
| 长仓库名、本地收录、限流 | 320 × 568，大字号 | [首屏](visual/mobile-detail-large.png) · [信息](visual/mobile-detail-facts-large.png) · [相似](visual/mobile-detail-similar-large.png) · [发布说明](visual/mobile-detail-release-large.png) |
| README 正文 | 浅色、深色、大字号 | [浅色](visual/mobile-detail-readme-light.png) · [深色](visual/mobile-detail-readme-dark.png) · [大字号](visual/mobile-detail-readme-large.png) · [英文](visual/mobile-readme-en.png) · [章节](visual/mobile-outline.png) |
| 代码与表格 | 浅色、深色、大字号 | [浅色](visual/mobile-detail-code-light.png) · [深色](visual/mobile-detail-code-dark.png) · [大字号](visual/mobile-detail-code-large.png) |
| 图片预览 | 浅色、放大、大字号深色、横屏、复制失败 | [打开](visual/mobile-image-light.png) · [放大](visual/mobile-image-zoomed.png) · [大字号](visual/mobile-image-large-dark.png) · [横屏](visual/mobile-image-landscape.png) · [复制失败](visual/mobile-image-copy-failed.png) |
| 构建文件 | 浅色、深色、大字号、折叠 | [浅色](visual/mobile-files-light.png) · [深色](visual/mobile-files-dark.png) · [大字号](visual/mobile-files-large.png) · [折叠](visual/mobile-files-folded.png) |
| 导出状态 | 下载中、不可写、摘要不符 | [下载中](visual/mobile-files-downloading.png) · [不可写](visual/mobile-files-unwritable.png) · [摘要不符](visual/mobile-files-mismatch.png) |
| 外链被拒、继续查看 | 390 × 844 | [外链](visual/mobile-link-refused.png) · [首页](visual/mobile-recent.png) |
| 桌面演示参照 | 1280 × 860 | [浅色](visual/tauri-light.png) · [深色](visual/tauri-dark.png) |

相似项目的简介只占一行，完整内容在对方详情页。

## 已有页面回归

`c1e414f9` 的构建重跑旧场景，退出码均为 0：基础 15 张、设置 19 张、APK 选择 9 张、下载 13 张、安装 14 张、更新 11 张、发现 45 张，[账号脚本](../../../apps/mobile/tests/account_render.py) 56 张。之后只改了构建文件行的说明文字，详情场景已在 `6fa815a7` 上重跑。

## 复现

~~~powershell
$env:MOBILE_OUT_DIR = "C:/Y12/mobile-dist"
pnpm --dir apps/tauri build:demo --outDir C:/Y12/demo0
pnpm --dir apps/mobile build --outDir C:/Y12/mobile-dist
python -B apps/mobile/tests/render.py C:/Y12/demo0 .scratch/android-12-detail/evidence/visual --detail
~~~
