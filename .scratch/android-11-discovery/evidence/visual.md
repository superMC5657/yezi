# Android 11 · 移动界面固定响应回放

2027-01-01，Chromium 141.0.7390.37，触控视口。[render.py](../../../apps/mobile/tests/render.py) 以固定的接口响应替代核心，平台、分类和本地条目取自内置种子，在线与趋势仓库为虚构。浏览器只加载构建产物，其他地址一律拒绝。38 张移动图和 2 张桌面演示图留在本地，不入库。

逐张检查了遮挡、挤压和截断。脚本另外断言没有水平溢出，控件不小于 44 像素，视图标签文字不超出所在格，页面没有未处理异常。

| 场景 | 视口与显示 | 截图 |
| --- | --- | --- |
| 平台 · 目录、平台面板、全部、空选择 | 390 × 844 浅色 | [catalog-light](visual/mobile-catalog-light.png) · [platforms-light](visual/mobile-platforms-light.png) · [platforms-all](visual/mobile-platforms-all.png) · [platforms-none](visual/mobile-platforms-none.png) |
| 分类 · 总览、分类详情 | 390 × 844 浅色 | [categories-light](visual/mobile-categories-light.png) · [category-rows](visual/mobile-category-rows.png) |
| 最新 · 30 天、时间档、空时间档 | 390 × 844 浅色 | [latest-light](visual/mobile-latest-light.png) · [periods-light](visual/mobile-periods-light.png) · [latest-empty](visual/mobile-latest-empty.png) |
| 最新 · 90 天与排序 | 390 × 844 深色 | [latest-dark](visual/mobile-latest-dark.png) · [sort-dark](visual/mobile-sort-dark.png) |
| 搜索 · 平替说明、历史、在线结果 | 390 × 844 浅色 | [alternatives-light](visual/mobile-alternatives-light.png) · [history-light](visual/mobile-history-light.png) · [online-light](visual/mobile-online-light.png) |
| 搜索 · 追加失败、限流、过期缓存 | 390 × 844 | [online-page-failed](visual/mobile-online-page-failed.png) · [online-limited](visual/mobile-online-limited.png) · [online-stale](visual/mobile-online-stale.png) |
| 搜索 · 两页结果 | 390 × 844 深色 | [online-dark](visual/mobile-online-dark.png) |
| 搜索 · 键盘占用后的视口 | 390 × 430 深色 | [online-keyboard](visual/mobile-online-keyboard.png) |
| 趋势 · 富卡、榜单选项 | 390 × 844 深色 | [trends-dark](visual/mobile-trends-dark.png) · [boards-dark](visual/mobile-boards-dark.png) |
| 趋势 · 过期榜单、超时、空榜、分类 | 390 × 844 浅色 | [trends-stale](visual/mobile-trends-stale.png) · [trends-timeout](visual/mobile-trends-timeout.png) · [trends-empty](visual/mobile-trends-empty.png) · [trend-categories](visual/mobile-trend-categories.png) |
| 中文大字号 | 320 × 568，字号 1.4 倍 | [trends-large](visual/mobile-trends-large.png) · [boards-large](visual/mobile-boards-large.png) · [search-large](visual/mobile-search-large.png) · [online-large](visual/mobile-online-large.png) |
| 英文大字号 | 320 × 568，字号 1.4 倍，深色 | [catalog-en-large](visual/mobile-catalog-en-large.png) · [trends-en-large](visual/mobile-trends-en-large.png) · [boards-en-large](visual/mobile-boards-en-large.png) |
| 英文最大字号 | 320 × 582，字号 16，缩放 150% | [trending-en-max](visual/mobile-trending-en-max.png) · [latest-en-max](visual/mobile-latest-en-max.png) · [categories-en-max](visual/mobile-categories-en-max.png) |
| 英文与横屏 | 390 × 844，844 × 390 | [trends-en](visual/mobile-trends-en.png) · [platforms-en](visual/mobile-platforms-en.png) · [trends-landscape](visual/mobile-trends-landscape.png) |
| 桌面演示参照，最新页 | 1280 × 860 | [浅色](visual/tauri-light.png) · [深色](visual/tauri-dark.png) |

项目简介在列表中只占一行，超出部分省略，与桌面列表和 03 的移动列表一致，完整内容在详情页。项目名最多两行。

## 检查中发现并修复

- 长仓库名在窄屏只露出前几个字，无法区分项目。名称改为最多两行。
- 320 像素宽、字号 16、缩放 150% 的英文界面里，三个视图标签互相重叠，标题操作超出屏幕，「未收录」标签把正文挤成逐字换行。现在标签和操作换行，来源标签移到正文下方。问题先在模拟器截图中发现，随后把这组尺寸加入脚本。

## 已有页面回归

同一构建重跑旧场景，退出码均为 0：基础 15 张、设置 19 张、APK 选择 9 张、下载 13 张、安装 14 张、更新 11 张，[账号脚本](../../../apps/mobile/tests/account_render.py) 56 张。

## 复现

~~~powershell
$env:MOBILE_OUT_DIR = "C:/Y11/dist"
pnpm --dir apps/tauri build:demo --outDir C:/Y11/demo
pnpm --dir apps/mobile build --outDir C:/Y11/dist
python -B apps/mobile/tests/render.py C:/Y11/demo .scratch/android-11-discovery/evidence/visual --discovery
~~~
