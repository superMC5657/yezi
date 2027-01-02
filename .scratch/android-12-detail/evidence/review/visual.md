# 固定响应回放

产品 `f471c2a7`，Chromium 141.0.7390.37。[render.py](../../../../apps/mobile/tests/render.py) 用固定响应替代核心，场景和视口见[开发期清单](../visual.md)。详情场景 37 张移动图和 2 张桌面演示图已重拍并看过，没有遮挡、重叠或截断。脚本同时断言没有水平溢出、控件不小于 44 像素、页面没有未处理异常。

图片留在本地 `visual/detail/`，不入库，摘要见 [sha256.txt](sha256.txt)。

与评审修复有关的场景：

| 场景 | 截图 |
| --- | --- |
| 项目信息增加「问题反馈」，浅色、深色、大字号 | [浅色](visual/detail/mobile-detail-facts-light.png) · [深色](visual/detail/mobile-detail-facts-dark.png) · [大字号](visual/detail/mobile-detail-facts-large.png) |
| 列表和相似项目的动作标签 | [相似](visual/detail/mobile-detail-similar-light.png) · [继续查看](visual/detail/mobile-recent.png) · [大字号](visual/detail/mobile-recent-large.png) |
| 所选位置已有同名文件 | [已有文件](visual/detail/mobile-files-occupied.png) |
| 目标不可写、摘要不符 | [不可写](visual/detail/mobile-files-unwritable.png) · [不符](visual/detail/mobile-files-mismatch.png) |
| 限流时说明原因，沿用旧正文并写明保存时间 | [README](visual/detail/mobile-detail-readme-large.png) |
| 已确认私有的仓库不提供导出 | [大字号](visual/detail/mobile-files-large.png) |
| 托管源的 README 不读取，给出源码仓链接 | [其他托管源](visual/detail/mobile-readme-unsupported.png) |

同一构建重跑已有页面，全部退出 0：基础 15 张、设置 19 张、APK 选择 9 张、下载 13 张、安装 14 张、更新 11 张、发现 45 张、账号 56 张。这些页面没有改动布局，抽看了基础和发现两组。
