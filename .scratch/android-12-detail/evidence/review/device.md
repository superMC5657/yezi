# 设备复验

2027-01-02，产品 `f471c2a7`，专用模拟器 Y11A36，API 36 x86_64，1080 × 2400。使用[本次构建的两版安装包](apk.md)，匿名读取真实项目。用系统触控和返回键操作，状态从 WebView 调试接口读取，公共部分见 [d.py](device/d.py) 与 [h.py](device/h.py)，每步由 [flow.sh](device/flow.sh) 启动。截图留在本地 `device/` 的各子目录，摘要见 [sha256.txt](sha256.txt)。

下列步骤都在最终包上执行，开发期在较早包上做过的步骤已全部补齐。

## 安装版

| 步骤 | 观测 | 记录 |
| --- | --- | --- |
| 慢网往返，跨端验收 | Gopeed 的 README 切到 EN，滚动到 15306。每段上行延迟 2.5 秒，点 Motrix 后在加载中返回，再进入、等待、返回。两次返回后标题、仓库、README、语言、APK 选项和滚动位置都属于 Gopeed。先前以 Persepolis 走过一遍，结果相同 | [输出](device/install-slow-return.txt) · [脚本](device/slow_return.py) |
| 切换同版文件 | Gopeed 两个 APK 之间切换，已选状态随之改变 | [输出](device/install-asset-switch.txt) |
| 仅下载与导出 | LocalSend v1.19.1 的 macOS 压缩包 4149129 字节，SHA-256 与发布方一致。取消选择器后回到待保存。保存到 Downloads 后文件摘要相同，私有目录清空，没有安装和 APK 下载任务 | [输出](device/install-export.txt) · [脚本](device/export.py) |
| 目标不可写 | 测试用提供者拒绝写入，提示「所选位置无法写入」，新建的空文档被删除，可重新选择 | 同上，[提供者](../device/Refusing.java) |
| 选中已有文件 | 在 Downloads 放一个 18 字节的文件，在系统选择器中选它并确认覆盖。叶子提示「所选位置已有同名文件，没有改动它」，原文件的大小和摘要不变 | [输出](device/install-export-occupied.txt) · [脚本](device/export_occupied.py) |
| 选择器打开时停止保存 | 停止后再选位置，文件回到待保存，Downloads 没有多出文件 | 同上 |
| 下载中取消、重试、丢弃 | 取消后私有目录为空，重试成功，丢弃后文件删除 | [输出](device/install-export-cancel.txt) · [脚本](device/export_cancel.py) |
| 双指缩放 | 内核多点触摸事件。放大到 2.75 和 7.56 倍，再收回 2.06 倍，页面没有缩放 | [输出](device/install-image.txt) · [脚本](device/pinch.py) |
| 预览其他操作 | 双击放大、单指平移，切换时复位，图片和代码复制成功，返回后滚动位置不变。宽表格只在局部滚动，页面没有溢出。外链由系统浏览器打开 | [预览](device/install-preview.txt) · [平移](device/install-pan.txt) |
| 横屏重建 | 预览打开时旋转两次，预览保留，返回后滚动位置不变 | [输出](device/install-moved.txt) |
| 发布仓转移 | FlClash 写明已迁至 `concord-net/FlClash`，15 个文件可查看，「仅下载」全部停用 | 同上 |
| 下载并核验 | LocalSend x64 APK 49180014 字节，摘要、包名和签名核对通过，出现「安装」，没有继续安装 | [输出](device/install-apk-verify.txt) |
| 断网重开 | 结束进程后离线打开 Gopeed，详情、两种语言的正文、大图、相似项目和图标可读，写明离线。恢复联网后提示消失 | [输出](device/install-offline.txt) · [图标](device/install-offline-icons.txt) |
| 图标来源 | 未收录的 `concord-net/flclash` 在文档 Logo 与首字母之间切换。深色与 1.5 倍字号没有水平溢出 | [输出](device/install-icon.txt) |
| 最近浏览 | 按最近顺序列出，没有重复。清空后区块消失，重新打开的项目再次出现 | [输出](device/install-recent.txt) |

## 修复项

| 步骤 | 观测 |
| --- | --- |
| 「我的」里的 README 重试 | 断网刷新后写明「网络不可用」和旧正文的保存时间。恢复网络后点「重试」，正文更新，提示消失 |
| 问题反馈 | 系统浏览器打开 `localsend/localsend/issues/new`，标题和环境信息已填写。没有提交 |
| 其他托管源 | `codeberg:forgejo/forgejo` 的 README 返回 `unsupported`，3 个文件都可导出，详情与列表的动作同为 `export` |
| 限流 | 匿名配额实际用尽。Joplin 与 KOReader 的详情和 README 都写明「请求过于频繁，请稍后重试」，并可重试 |

[前三项输出](device/install-fixes.txt) · [Joplin](device/install-limited-Joplin.txt) · [KOReader](device/install-limited-KOReader.txt)

## 浏览版

- 详情、README 和 22 个文件可用，没有安装和关联操作，安装快照为停用。[输出](device/browse-detail.txt)
- 取消、不可写、保存成功、选中已有文件和停止保存均与安装版相同。[导出](device/browse-export.txt) · [已有文件](device/browse-export-occupied.txt)
- 清除数据后断网首次启动，种子目录可用，Android 53 个、全部平台 433 个，趋势显示「当前离线」。[输出](device/browse-first-offline.txt)

## 抽查 11 的主路径

在安装版上执行，脚本来自 [11 的复验](../../../android-11-discovery/evidence/review/device.md)。

- 发现两页 40 项。搜索 yt-dlp 本地 2 项，在线 19 项，加载更多后 39 项。未收录详情返回后仍为 39 项，位置 899.8 不变。关闭搜索回到 40 项，位置 1499.8 和筛选不变。[输出](device/discover-online.txt)
- 六榜依次有 14、15、25、20、15、15 项，没有溢出。配额用尽时榜单照常显示，逐行写明「GitHub 限流」。[输出](device/discover-boards.txt)

## 恢复速度对照

复验中途，从慢网返回后恢复正文需要 2 到 3 秒，比开发期记录慢。同一条件下分别安装开发期包和最终包，[开发期包](device/back-dev.txt)为 2.4 到 2.6 秒，[最终包](device/back-final.txt)为 2.2 到 3.2 秒，两者相当。模拟器连续运行数小时后变慢，重启后返回即可看到正文。上表的慢网往返在重启后录制。

Gopeed 的 README 以动画 SVG 开头，它可见时模拟器用软件渲染持续重绘，滚出视口后恢复正常。

## 边界

- 选中的 APK 在离开详情后恢复为推荐项，README 语言和滚动位置会保留。
- 系统选择器只允许覆盖与导出类型相同的文件，其余文件不可选。
- 写出时空间不足仍未在设备上复现，由 Kotlin 和核心用例覆盖。
- 没有 ARM64 真机、API 24 设备、iOS 设备和 GitHub 登录。退出或换号后的清理由核心与前端用例覆盖。
