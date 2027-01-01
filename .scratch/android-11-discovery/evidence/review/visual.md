# 固定响应回放

产品 `a9b7d5af`，Chromium 141.0.7390.37。[render.py](../../../../apps/mobile/tests/render.py) 用固定响应替代核心，场景和视口见[开发期清单](../visual.md)。发现页 43 张移动图和 2 张桌面演示图已重拍并逐张看过，没有遮挡、重叠或截断。脚本同时断言没有水平溢出、控件不小于 44 像素、页面没有未处理异常。

图片留在本地 `visual/discovery/`，不入库，摘要见 [sha256.txt](sha256.txt)。

与评审修复有关的场景：

| 场景 | 截图 |
| --- | --- |
| 列表深处打开搜索后，按钮仍在标题栏 | [catalog-deep](visual/discovery/mobile-catalog-deep.png) |
| 本地条目平台未确认，可重试 | [catalog-unconfirmed](visual/discovery/mobile-catalog-unconfirmed.png) |
| 未收录行显示仓库坐标和来源 | [online-light](visual/discovery/mobile-online-light.png) |
| 过期在线结果带时间和原因 | [online-stale](visual/discovery/mobile-online-stale.png) |
| 在线结果都已在本地列出 | [online-listed](visual/discovery/mobile-online-listed.png) |
| 追加失败保留列表 | [online-page-failed](visual/discovery/mobile-online-page-failed.png) |
| 榜单正常、仓库信息逐行失败并写明原因 | [trends-cards-failed](visual/discovery/mobile-trends-cards-failed.png) |
| 旧仓库信息保留并标为未更新 | [trends-cards-old](visual/discovery/mobile-trends-cards-old.png) |
| 旧榜、超时、空榜 | [stale](visual/discovery/mobile-trends-stale.png) · [timeout](visual/discovery/mobile-trends-timeout.png) · [empty](visual/discovery/mobile-trends-empty.png) |
| 空时间档 | [latest-empty](visual/discovery/mobile-latest-empty.png) |
| 320 像素宽、150% 缩放的英文界面 | [trending](visual/discovery/mobile-trending-en-max.png) · [latest](visual/discovery/mobile-latest-en-max.png) · [categories](visual/discovery/mobile-categories-en-max.png) |

同一构建重跑已有页面，全部退出 0：基础 15 张、设置 19 张、APK 选择 9 张、下载 13 张、安装 14 张、更新 11 张、账号 56 张。
