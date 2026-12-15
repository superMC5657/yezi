# Issue 03 · 统一预览、确认、撤销、并发与中断恢复

Status: claimed
Blocked by: 02

[规格](../spec.md) · [执行计划与追踪表](../execution-plan.md)

本工单负责 P1-06、P1-08、P2-07、P2-08、P2-09、P2-10、P2-18、P3-01。

## 目标

让所有破坏性调用都受同一套安装实例、确认与执行状态约束。消除其他入口直接按 `app_id` 提交卸载的路径。

## 入口与实施

- 追踪 `crates/yezi-core/src/services/{facades,installer_uninstall,installer_install,installer_query,scanner}.rs`、`crates/yezi-desktop/src/installer/{engine,approval,managed,uninstall,mod,deb,leftovers}.rs` 与两个壳的调用点。保留原下载校验批准语义，卸载与下载批准不能互用。
- 实现规格 2.2 的预览、确认、撤销和类型化结果。预览在展示确认前绑定实例。旧 `uninstall_app`、`InstallEngine::uninstall`、无 token 的 `uninstall_reviewed`、按备份 ID 直接恢复等入口不得旁路。同步迁移调用方和测试。首次请求不得运行卸载器。已有执行失败时不能回退到另一个目标。
- 每次预览与重扫均推进对应持久化世代，不能只更新内存 pending。并发确认采用原子条件更新，拒绝跨实例、跨操作、过期、伪造候选、悬空视图和重放。清理批次绑定可选集合，去重后每项至多一次。显式取消、窗口关闭和重启撤销未执行凭据。过期对象有界回收，日志中无令牌。
- 在活动应用锁之外按实际资源协调多个进程。覆盖路径祖先与后代、卷和文件身份、同一注册表子树、同一软件包。处理别名和大小写。固定取锁顺序，冲突清晰返回忙碌。不同通道不共享个人历史或令牌，相同系统资源仍互斥。对跨库已发生的变更，使用可验证的资源版本或持久撤销标记防止旧操作重新生效。锁不足以独立证明身份。
- 锁持有到实际外部进程、阻塞任务及状态登记结束。上层 Future 被丢弃时保留核心任务或持久恢复凭据。预览不长期占锁。确认重新取得执行权，复查后才提交。纳管先捕获预期版本，锁内复验后批量提交。盘点、路径回填和版本写入对活动实例跳过或重试。
- 在副作用前记录意图。完成卸载后用一个 DB 事务归档证据、建立待扫描历史、条件移除正确实例和旧更新结果。扫描失败保留重试入口。事后登记失败保留待核对意图，不抛弃已完成项目。提供启动只读核对、清晰的部分成功状态和按操作关联的脱敏终态日志。

## 验收

- [ ] ID、版本和时间都相同的重装、更新、重新纳管、探测、迁移、取消、过期、重复点击及错误模式均有测试，旧请求零系统副作用。重启后 token 均失效。
- [ ] A 预览，B 重扫，A 执行失败。覆盖单 Runtime、同库双 Runtime、双进程和不同通道相同资源。不同资源确实可并行。恢复后旧凭据不可用。
- [ ] 分别暂停扫描、慢导入、启动自愈、授权和子进程，再执行冲突操作。旧写回不能复活记录、清空新历史或覆盖新安装。任务取消后锁随真实工作结束释放。
- [ ] 注入卸载后扫描失败、DB 满、提交失败和重启。真实结果与登记结果分别可查，无静默重放。成功、取消、拒绝、待核对各有脱敏日志。

## Comments

- P1-08：回归 `preview_cannot_delete_and_reinstall_invalidates_confirmation` 基线在首次预览后读取临时程序得到 NotFound；绑定实例/代次后该测试通过。P2-07：先独立持久意图，再原子移除活动凭据和登记历史；P3-01：分开记录预览/取消/失败/完成。
- Dot Linux：`cargo test --locked --offline -p yezi-desktop --lib installer::coordination` 2 项通过（含实际子进程与取消等待），`inventory_skips_an_active_install` 1 项通过，`cargo test --offline --locked -p yezi-core --lib import_matched_apps_tests` 5 项通过。覆盖 P2-08/09/10。跨 Runtime Windows 重扫和系统授权留给 09–11，未实测原生 Windows 句柄与断电恢复。
