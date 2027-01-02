# APK 构建与复核

产品 `f471c2a7`，调试身份 `com.yezi.mobile.debug`，0.4.3 #4003，最低 API 24，目标及编译 API 36。两版都用隔离环境的调试签名，v2 通过，证书 SHA-256 为 `c1f6eec6e716491f5fe9389a39fd5ce9117976ada1cd8cfba9dc1ac609997b07`。没有正式签名。两渠道包名相同，在模拟器上先后覆盖安装。

安装包留在仓库外的 `C:/Y12R/`，每版包含 arm64-v8a 和 x86_64。

| 文件 | 字节 | SHA-256 | 类 |
| --- | ---: | --- | ---: |
| r2-install.apk | 398146269 | `2d803155e9c6a6b5de753e0acbee4b7fef3808eade5c9f054ad4117241a95e89` | 6464 |
| r2-browse.apk | 398146269 | `1ccf27b1db5848be856a88daaf42f0ba6533d35ff01b9b2c8e0aa5cc43a6c199` | 6463 |

[check_apk.py](../../../../apps/mobile/tests/check_apk.py) 两版均通过，核对包身份、权限、本地命令、安装器有无、原生库、DEX 类和图标。检查器自身的 9 项用例也通过。模拟器上 `base.apk` 的摘要与上表逐一一致。

arm64-v8a 只核对了原生库和核心的交叉链接，没有在 ARM64 真机上运行。开发期的安装包没有用于本次结论，只在一次恢复速度对照中安装过，见[设备记录](device.md#恢复速度对照)。

~~~powershell
pnpm --dir apps/mobile exec tauri android build --debug --apk --target x86_64 --target aarch64
~~~

浏览版另设 `ORG_GRADLE_PROJECT_yeziInstall=false`，检查时加 `--browse`。
