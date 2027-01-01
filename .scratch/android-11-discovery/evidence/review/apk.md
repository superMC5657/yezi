# APK 构建与复核

产品 `a9b7d5af`，调试身份 `com.yezi.mobile.debug`，0.4.3 #4003，最低 API 24，目标及编译 API 36。两版都用本轮隔离环境的调试签名，v2 通过，证书 SHA-256 为 `c1f6eec6e716491f5fe9389a39fd5ce9117976ada1cd8cfba9dc1ac609997b07`。没有正式签名。两渠道包名相同，在模拟器上先后覆盖安装。

安装包留在仓库外的 `C:/Y11/`，每版包含 arm64-v8a 和 x86_64。

| 文件 | 字节 | SHA-256 | 类 |
| --- | ---: | --- | ---: |
| r2-install.apk | 385391972 | `6ac2f7d5a9c453411a9b4760474163c42953f2bc4c2f5f16b0464c188126037f` | 6447 |
| r2-browse.apk | 385391972 | `7effac732560b78f60c690aaf2d413667dfb2678f9ad2cb4500ce374e8145464` | 6446 |

[check_apk.py](../../../../apps/mobile/tests/check_apk.py) 两版均通过，核对包身份、权限、本地命令、安装器有无、原生库、DEX 类和图标。检查器自身的 9 项用例也通过。模拟器上 `base.apk` 的摘要与上表逐一一致。

arm64-v8a 只核对了原生库和核心的交叉链接，没有在 ARM64 真机上运行。开发期的安装包没有用于本次结论。

~~~powershell
pnpm --dir apps/mobile exec tauri android build --debug --apk --target x86_64 --target aarch64
~~~

浏览版另设 `ORG_GRADLE_PROJECT_yeziInstall=false`，检查时加 `--browse`。
