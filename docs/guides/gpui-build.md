# GPUI 的 Windows 构建

`cargo build --release -p yezi-gpui` 和 `cargo xtask bundle` 默认只对 `yezi-gpui` 应用包使用 `opt-level = "s"`。GPUI 框架和共享后端沿用发布配置的优化级别。

需要更小的下载包时，`--profile gpui-compact` 会对 `gpui`、`gpui-base`、`gpui-component` 和 `gpui_platform_windows` 也使用体积优化。该配置保留相同的功能和离线数据，部分界面交互需要更多 CPU 时间。

## 构建预览版

在仓库根目录打开 PowerShell。设置本地输出目录，避免同机其他工作树的同名程序影响结果。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
$env:YEZI_GPUI_CHANNEL = 'preview'
$buildProfile = 'release'
cargo build --locked --profile $buildProfile -p yezi-gpui
if ($LASTEXITCODE) { throw 'GPUI build failed' }
$binary = (Resolve-Path "target/$buildProfile/yezi-gpui.exe").Path
python .github/scripts/check_catalog.py $binary
if ($LASTEXITCODE) { throw 'Catalog check failed' }
```

要构建小体积版，将 `$buildProfile` 设置为 `'gpui-compact'`。脚本在未压缩的 EXE 中搜索当前检出的完整 `assets/data/catalog.json`，只允许一份。比较版本体积时，分别记录 EXE 与安装包的字节数。NSIS 会压缩重复数据，两者的变化比例可能相差很大。

## 打包预览版

安装 NSIS 后，在同一窗口执行以下命令。`--binary` 让 xtask 使用指定的程序并检查通道。这里生成本地未签名安装包。

```powershell
cargo xtask bundle --channel preview --binary $binary
```

安装包位于 `target/release/bundle-gpui/preview/nsis/`。相同版本和通道使用相同文件名，做对照时请在下一次打包前另存安装包。

## 比较应用层优化

需要比较应用层的速度优化和体积优化时，以下命令只在这次构建中将应用包的优化级别设为 3，并将产物写入独立目录。

```powershell
cargo build --locked --release -p yezi-gpui --config profile.release.package.yezi-gpui.opt-level=3 --target-dir target/speed
```
