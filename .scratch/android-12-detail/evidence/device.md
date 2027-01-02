# 设备记录

本页记录开发期产品 `6fa815a7`，最终产品的结果见[评审与复验](review/README.md)。

2027-01-02。Windows x64，专用 AVD Y11A36，AOSP API 36 x86_64，1080 × 2400，只监听 emulator-5594。包名 `com.yezi.mobile.debug`，0.4.3 #4003，含 arm64-v8a 与 x86_64。

| APK，来自 `6fa815a7` | 字节 | SHA-256 |
| --- | ---: | --- |
| install.apk | 397319325 | `2940b1369f64fba5f1ca7b1aa906567d8e0f66c4ae2005c3c19f2d1031e2c7f8` |
| browse.apk | 397319325 | `290b75098a265e60352534e2047651f646e9cf8b7f63677a383ba75b65b408fd` |

经主机代理匿名读取真实的 GitHub 项目，没有登录，没有写操作。界面由系统触控和返回键操作，状态从 WebView 调试接口读取，公共部分见 [d.py](device/d.py) 与 [h.py](device/h.py)。

「最终包」指开发期的最后两个包，即上表。其余步骤在开发中的包上完成，来自 `f1f575d4`、`8b0f0ab5` 或 `c1e414f9`，没有在这两个包上重复。评审后已在新的最终包上全部补齐。

## 结果

| 步骤 | 包 | 观测 | 记录 |
| --- | --- | --- | --- |
| 仅下载与导出 | 安装版，最终包 | LocalSend v1.19.1 的 macOS 压缩包 4149129 字节，SHA-256 与发布方一致。系统选择器返回后回到待保存，没有安装任务。保存到 Downloads 后，文件摘要相同，私有目录清空，安装列表为空 | [输出](device/install-export.txt) · [脚本](device/export.py) |
| 目标不可写 | 安装版，最终包 | 测试用文档提供者拒绝写入，提示「所选位置无法写入」，新建的空文档被删除，可重新选择 | 同上，[提供者](device/Refusing.java) |
| 下载中取消与重试 | 安装版 | 慢网下取消，私有目录为空，重试成功，丢弃后文件删除。代理不可达时 15 秒内以网络失败结束 | [脚本](device/export_cancel.py) |
| 双指缩放 | 安装版，最终包 | 内核多点触摸事件。放大到 2.75 和 7.56 倍，再收回 2.06 倍，页面本身没有缩放，返回关闭预览 | [输出](device/install-image.txt) · [脚本](device/pinch.py) |
| 图片预览其余操作 | 安装版 | 切换时复位，单指平移，双击放大和还原，复制图片成功，返回后滚动位置不变。代码复制成功，宽表格只在局部滚动，外链由系统浏览器打开 | [脚本](device/preview.py) |
| 横屏重建 | 安装版 | 预览打开时旋转两次，预览保留，返回后滚动位置不变 | [脚本](device/moved_rebuild.py) |
| 慢网往返 | 安装版，`c1e414f9` | Gopeed 的 README 切到 EN，滚动到 15253，点相似项目 Motrix 后立即返回，再进入、等待、返回。标题、仓库、README、语言、APK 选项和滚动位置都属于同一项目。另以 Persepolis 重复，每段上行延迟 2.5 秒，返回时对方仍在加载 | [输出](device/install-slow-return.txt) · [脚本](device/slow_return.py) · [代理](device/slowproxy.py) |
| 切换同版文件 | 安装版，`c1e414f9` | Gopeed 两个 APK 之间切换，已选状态和下载按钮随之改变 | [输出](device/install-asset-switch.txt) |
| 下载并核验 | 安装版 | LocalSend x64 APK 49180014 字节，摘要、包名和签名核对通过，出现安装按钮，没有继续安装 | [脚本](device/apk_verify.py) |
| 断网重开 | 安装版，`c1e414f9` | 结束进程后离线打开 Gopeed，详情、两种语言的正文、大图和相似项目可读，写明离线。动态徽章显示替代文字。恢复联网后提示消失 | [输出](device/install-offline.txt) · [脚本](device/offline.py) |
| 发布仓转移 | 安装版，`8b0f0ab5` | FlClash 写明已迁至 `concord-net/FlClash`，15 个文件可查看，仅下载按钮停用 | [脚本](device/moved_rebuild.py) |
| 图标来源 | 安装版，`8b0f0ab5` | 未收录的 `concord-net/flclash` 在文档 Logo 与首字母之间切换 | [脚本](device/icon_source.py) |
| 最近浏览 | 安装版 | 重启后按最近顺序列出，没有重复。清空后区块消失，重新打开的项目再次出现 | [输出](device/install-image.txt) |
| 深色与 1.5 倍字号 | 安装版 | 没有水平溢出 | [脚本](device/icon_source.py) |
| 浏览版 | 浏览版，最终包 | 详情、README 和 22 个文件可用，没有安装和关联操作，安装快照为停用，文件行写明此版本不能安装 | [输出](device/browse-detail.txt) · [脚本](device/browse.py) |
| 浏览版导出 | 浏览版，`c1e414f9` | 取消、不可写和保存成功均与安装版相同 | [输出](device/browse-export.txt) |

截图在 device/shots，留在本地，不入库。

## 过程中的问题

- FlClash 一直提示刷新，刷新无效。原因是仓库已转移，`8b0f0ab5` 改为说明去向。
- 没有其他图标时点「换一个」没有反应，`c1e414f9` 修复。
- 浏览版的文件行写着「可安装」，`6fa815a7` 修复，最终包已复核。
- 用脚本的 `click()` 打开第二个详情后，系统返回直接退出应用。Chromium 的返回键会跳过没有用户操作的历史项。改用系统触控后返回正常。

## 未执行

- 写出时空间不足。提供者指向 `/dev/full`，被 SELinux 拒绝，实际得到的是「无法写入」。
- ARM64 真机、API 24 设备、iOS 设备和 GitHub 登录状态。
