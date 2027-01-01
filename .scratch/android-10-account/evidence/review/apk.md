# APK 构建与复核

产品 `23c6bc98a5183b3420099bb78311909f7886095c`，调试身份 `com.yezi.mobile.debug`，0.4.3 #4003，最低 API 24，目标及编译 API 36。共用本轮隔离调试签名，v2 通过。唯一签名证书 SHA-256 为 `b969347ce3d83d130f49b2e1e8296e1eef0d70df16e63bb57c3c3a5647c4fc8c`。没有正式签名。两渠道使用相同调试包名，模拟器分别安装核验，不能并排安装。

## 双 ABI 原样包

稳定路径 `C:/YeziAndroidArtifacts/23c6bc98/`，同目录保留每版对应的 `-acl` 目录。原始构建目录 `C:/Y10R/`。两处 APK 逐一重新计算摘要，结果一致。每版包含 arm64-v8a 和 x86_64。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| product-install.apk | 190291777 | `88958a89afdf5dc6dd61b0175b0c5d2ac81f7488bf78bb57448dc3da8f7f3440` |
| product-browse.apk | 190290533 | `a6300cf7b6ca62b031676cffa387ce5193ee8a242853a0cb44ad6f252ea0ba58` |

[校验输出](apk.txt)包含本地 Android main 窗口的 32 个命令、清单、权限、系统组件和原生库。前端表、Rust 注册与构建时权限一致。两版均禁用备份，并检查云备份和设备迁移排除项。安装版 5 项权限、43 个种子具名包和 1 个私有回执接收器。浏览版 3 项权限，无安装卸载请求权限、具名查询或接收器。Android 命令集相同，受限动作在执行前按构建和设备能力拒绝。各 ABI 的原生库跨渠道摘要相同。打包不等于设备安装，见[设备实测](device.md)。

## 仅用于本地模拟的派生包

文件位于 `C:/Y10R/`，只含 x86_64。在另一个导出目录由 `C:/Y10RD/patch.py` 为测试 HTTP 客户端绑定回环地址及临时根证书，并在测试种子加入 `yezi/fixture`。未改原始种子或系统证书。回放安装版有 44 个具名包，浏览版仍为零。两包分别通过同次 ACL、签名、对齐、清单、备份、资源和图标检查。作为反例，两包均被原样包检查器以 `Unexpected isolated replay fixture in packaged library` 拒绝。临时根 PEM/DER 字节扫描命中两份回放原生库，四份原样库均未命中。

| 文件 | 字节 | SHA-256 |
| --- | ---: | --- |
| replay-install.apk | 97054960 | `9a1ee6c70cc83055aad63de5ce618c3a0e63f910c1e7aab4e56587d10c2a1151` |
| replay-browse.apk | 97053688 | `2bc99313a0dc85fa874969325a3e89aba4864bd45cdf57942c8a85a4fd1d4ea0` |

## 复验

本机 `C:/Y10R/env.ps1` 和 `package.ps1`。复跑构建请改用空目录，避免已有 .ok 跳过已完成步骤。用 `git archive 23c6bc98` 分别导出 product、replay，接入仓库、apps/mobile、apps/tauri 的本地 node_modules。原样和回放用不同 CARGO_TARGET_DIR，各自清理 Tauri、Wry 目标缓存，再分别于 apps/mobile 按下列步骤执行。每次切换渠道前先保存 APK 和同次构建的 gen/schemas，再清理 Android app 产物。回放仅指定 x86_64。每次使用全新临时签名时证书和包摘要会变化。

~~~powershell
$apk = 'src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk'
$env:ORG_GRADLE_PROJECT_yeziInstall = 'true'
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
python -B tests/check_apk.py $apk arm64-v8a x86_64
apksigner.bat verify --verbose --print-certs $apk
$env:ORG_GRADLE_PROJECT_yeziInstall = 'false'
Push-Location src-tauri/gen/android
./gradlew.bat --offline :app:clean
Pop-Location
pnpm exec tauri android build --debug --apk --target aarch64 x86_64
python -B tests/check_apk.py $apk arm64-v8a x86_64 --browse
apksigner.bat verify --verbose --print-certs $apk
~~~

保留的 APK 可用 `Get-FileHash -Algorithm SHA256` 和 Build Tools 36.0.0 的 `apksigner.bat verify --verbose --print-certs` 独立核对。复核授权请使用对应版本的 gen/schemas，不能将浏览版最后生成的文件当作安装版证据。对保留产物的第二次核验使用 `C:/Y10R/recheck.py`，逐一将对应 ACL、检查器、应用配置、种子和命令表放在 `verify-<包名>`，固定证书并运行 `zipalign -c -P 16 4`。原生库临时根检查见 `C:/Y10R/check-cert.py`。
