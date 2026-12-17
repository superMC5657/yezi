# Issue 35 · 使用实际发行包验收 deb 完整生命周期

Status: ready-for-human
Blocked by: 04, 05, 12, 14, 18, 34

[S10 · 分平台原生验收](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本工单核实候选产物，不承担其他工单的实现。直接前置为 [04](../../01-deb-install/issues/04-deb-process.md)、[05](../../01-deb-install/issues/05-install-capability.md)、[12](../../03-deb-inventory/issues/12-orca-import.md)、[14](../../04-downloads/issues/14-http-idle.md)、[18](../../05-selection-results/issues/18-download-only-formats.md)、[34](../../09-feedback/issues/34-locale-accessibility.md)。

## 验收目的

检验普通用户下载的 Tauri Stable 与 GPUI Preview 是否能完成全流程，覆盖非特权替代实现无法证明的部分。

## 生产入口

- `apps/tauri/src-tauri/tauri.linux.conf.json:3`
- `xtask/src/bundle.rs:512`
- `installer/{deb.rs:143,deb/guard.rs,deb/transaction.rs}`
- `.github/workflows/{release-tauri.yml,release-gpui.yml}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 验收环境与操作

1. 在至少两个项目支持的 Ubuntu 可丢弃桌面镜像中使用候选提交构建的真实 deb。核实 helper 的路径、属主、权限、非 setuid 和稳定/预览通道隔离。另测没有 helper 的独立 AppImage。
2. 普通用户从界面完成真实系统授权，人工仅在镜像的系统窗口输入密码。测试数据用无害合成包、可控 HTTP、隔离软件源和已知测试账号。核实 memfd 跨 UID 重开、锁、模拟计划与最后写盘。
3. 两壳分别执行完整路径及异常路径，保存脱敏状态、版本、启动观测和撤销结果。标出核心、UI 和当前提交指纹。

## 验收清单

- [ ] 在最终候选上逐项完成[双壳共用验收矩阵 C1–C6](../spec.md#common-tests)，分别记录 Tauri 与 GPUI 的实测结果。
- [ ] 按照 [D1–D7](../spec.md#deb-tests) 逐项记录结果。真实登录会话中的安装、再次更新、启动、remove 和 purge 都有成功正例。
- [ ] 验证代理缺失、授权取消、授权拒绝、锁冲突、维护脚本失败、授权期间变化、连续更新、旧确认失效和重启后的恢复。对两个系统保存真实脱敏 APT 输出。
- [ ] 独立 AppImage 缺少 helper 时准确说明限制，仍能执行支持的安装。测试全程无密码日志，卸载不影响邻居包。
- [ ] 复测 17、18 的默认构建、跨平台仅下载和不支持安装的压缩格式，核对实际请求文件、定位和无部署副作用。
- [ ] 交付实际包构建指纹与验收表。环境缺失的项写待验证，禁止以非特权 runner 的通过结果补齐。

## 边界与交付

01–12 通过后可先执行 [deb 专项](../spec.md#deb)。在全部前置通过后按[复测规则](../spec.md#retest)核对最终候选，再关闭本单。

仅在隔离的可丢弃目标环境执行。记录候选提交、产物、平台、真实系统交接与未验证项。任何密码只由用户在系统授权界面输入。完成后在下方追加证据。

## Comments

当前为一个 Debian 云端开发环境，无两套授权的可丢弃 Ubuntu 桌面、真实用户的系统授权会话和双通道候选包。脚本 test-deb-isolated.sh 使用隔离目录、普通用户及真实 APT/dpkg；它不是跨 UID、桌面授权或两个 Ubuntu 镜像的结果。须在最终候选提供的两套 Ubuntu 镜像分别执行 C1–C6、D1–D7。
