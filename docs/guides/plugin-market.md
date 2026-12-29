# 在本机审核和分发插件

本机测试市场只接受逐版人工审核的受信代码。插件共享 Bun，以当前用户的文件与网络权限执行。签名识别作者和字节，不能约束代码行为。市场地址、维护者公钥与官方作者公钥在[编译锁](../../config/yezi.toml)中均为空。只有隔离测试和审核工具可用临时公钥接入回环测试源。

## 交付与审核

1. 作者按 [SDK 指南](plugin-sdk.md)构建单入口 ESM ZIP，提供说明、许可、版本说明、可复现构建输入、身份和独立公钥。每个 ID 的同一 SemVer 优先级只接受一个包，不能靠构建标记重发。新包无需修改客户端、SDK 或官方索引。
2. 维护者通过独立渠道核对身份和公钥，核实 ID 归属，审阅源码、依赖和实际产物的文件、网络、转发、计费与保留行为。核对入口、实际读取的字段、结果、服务、选项及目标。拒绝安装钩子、原生扩展、额外入口和无法核实的声明。审核工具不执行插件，不能代替人工审查。
3. 作者签署完整 ZIP 的摘要。维护者在本地复核签名和解包结果，签署整个索引并交由第二人复核。正式发布前需单独核准密钥保管、撤销演练、服务地址、平台、审核流程和上线权限。测试密钥不得用于正式签署。

当前仅在 Windows x64 的 `shared-bun` 模式验证。第三方 v1 与 v2 可读取经授权的公开 README 或更新日志、返回文本或受限 Markdown。v2 也可以独立申请 2 至 4 个公开应用的单次选择，附加许可证、平台或已知版本，返回文本或表格。不混用两类输入。只准静态设置，禁止第三方服务、联网声明、转发、收费、个人清单、业务写入及后台订阅。v1 市场包须明示发布者、用途、转发和费用，实际能力从原始权限与结果契约推导。v2 必需能力与真实使用一致，禁止降回 v1。官方更新还需单独固定的作者密钥、客户端随附索引绑定的 ID、发布者与相同能力、服务、设置和风险范围。

## 离线签名演练

从仓库根运行。使用已人工审阅的本地 ZIP，示例目录必须不存在。命令不启动 HTTP 服务器。

```powershell
$directory = Join-Path $env:TEMP ([Guid]::NewGuid().ToString())
$keys = bun --no-install --no-env-file packages/plugin-sdk/test-market.ts $directory 39143 .\reviewed.zip | ConvertFrom-Json
cargo run --locked -p yezi-plugins --features test-isolated-config --example review_market -- $directory $keys.source $keys.root $keys.official
```

演练生成一次性维护者、作者和官方测试密钥，私钥不落盘。审核程序从命令行接收独立信任的公钥，最后可追加此前可信的 `index.json` 文件路径以检查跨版本约束。它验证资源、签名、版本、归属、历史、准入、ZIP 结构、原始清单和入口语法，输出获准的包及推导能力。仅用于联调的演练脚本会给输入标记已审核，务必先完成上述人工检查。

## 签名字节与索引

使用 Ed25519，十六进制均为小写。演练使用 [Node Crypto 接口](https://nodejs.org/api/crypto.html#cryptosignalgorithm-data-key-callback)，客户端用 [ring 签名库](https://docs.rs/ring/0.17.14/ring/signature/index.html)验证。

- 作者签名输入为 ASCII `yezi-package-v1`、单个零字节和 ZIP 的 SHA-256 原始 32 字节。文件名为小写 64 位摘要加 `.zip`，位置限定在索引同一来源的根目录。
- `index.json` 仅含字符串 `payload` 与签名 `signature`。维护者签名输入为 ASCII `yezi-index-v1`、单个零字节和解出字符串后原样编码的 UTF-8 载荷。验证前不解析重排，不增删空白。拒绝重复键。
- 载荷为 JSON 对象。`format` 为 1，`source` 精确匹配索引地址，`sequence` 递增，`issued` 和 `expires` 为 Unix 秒，时效上限由编译配置规定。`publishers` 固定发布者、持有的 `ids` 和按生效序号 `since` 排列的公钥 `public`。一个 ID 和一把密钥只能各属一个发布者。
- `packages` 中的 `record` 复用[随附格式](../../assets/plugins/index.json)，在线包的 `history` 为空，`requires` 为实际能力。每项还包括首次发布序号 `published`、`key`、`signature`、`app` 兼容范围、`target`、`mode`、`notes`、`listed` 和 `reviewed`。客户端解包后逐项核对真实清单。载荷结构可参看[演练程序](../../packages/plugin-sdk/test-market.ts)。

## 客户端与本机验收

市场只在用户点击刷新时读取索引。索引与 ZIP 均使用无 API 凭据的清单连接池，不跟随重定向。下载完成只产生短时预览。确认安装、启用和授权是不同操作。切换离线状态、索引过期或撤销时，窗口按 Core 最新状态收回失效入口。官方更新包单独下载失败时仍可选择未受限的随附版。手动刷新成功后再尝试获取更新。

带有效强 ETag 的缓存可在有效期内接受匹配原请求条件和原序号的 304。服务端没有返回 ETag 时仍可原样返回 200。客户端仅允许当前请求复验字节完全相同且未到期的签名文件，不延长签名时效。内容发生变化必须增加序号。低序号、同序不同内容、过期或迟到且条件已经失效的响应都不能替换当前记录。

Windows x64 使用 PowerShell 7.3 或更新版本、已固定的 Bun 程序和本机工具缓存。从[双端发行验收](plugin-sdk.md#随附包开发与发行校验)保留同一构建的 `plugins` 目录，其中应包含 `index.json`、`translate.zip`、`digest.zip`、`magpie.zip` 和 `openai.zip`，从[公开应用选择验收](../../.scratch/060-plugin-api/acceptance-catalog.md)保留含三份原始 ZIP 的目录。传入对应路径后运行[本机市场脚本](../../scripts/test-windows-plugin-market.ps1)。

```powershell
pwsh -NoProfile -File scripts/test-windows-plugin-market.ps1 -BunExe $bunExe -Bundled $officialDirectory -CatalogSamples $sampleDirectory
```

脚本检查锁定配置及样包摘要，构建两端并固定文件，再生成临时发布者、全新 ID 和 v1、v2 归档。它以本机随机端口按顺序返回签名索引，并核对两个客户端的请求清单。普通构建没有连接测试源的开关。验收数据目录包含公开测试材料，没有签名私钥。

## 下架、撤销和恢复

每次签发携带全部发布历史、归属和累计 `revocations`。同一版本的清单、文件位置、摘要、作者签名和首次发布序号不可替换。轮换作者密钥时追加新公钥及未来生效序号。退役密钥只能验证生效区间内已签发的记录。更换维护者信任根或官方作者固定公钥须通过已审核的客户端发行和可信历史迁移，市场自行声明无效。

普通下架设置 `listed=false`，停止新分发并保留已安装版本。只有固定官方作者、标识、版本和摘要都匹配时，才同时撤下对应的随附安装入口。单独下架新版不影响其他版本。已获准恢复分发时由维护者用更高序号重新列出。

撤销按 `scope` 指定 `publisher`、`key`、`id`、`version`（附 `id`）或 `digest`（附 `sha256`）。撤销优先于下架、过期、随附、本地导入与回退，不能删除或靠回放撤回。恢复必须更换受影响的密钥、版本或归属，重新审核并由用户重新确认。不能复用已撤销身份或自动恢复旧授权。离线期间无法获知新撤销。
