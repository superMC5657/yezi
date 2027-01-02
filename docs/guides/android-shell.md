# Android 移动壳与设备启动

[应用身份和图标](../adr/0044-android-shell.md) · [共享核心](android-core.md) · [移动入口](../../apps/mobile/src-tauri/src/lib.rs)

## 工具链

Windows 10 x64 MSVC 上验证过以下组合。根目录使用 Node 24.14.0、pnpm 10.33.0、Rust 1.101.0，移动包使用 Tauri CLI 2.11.4、Tauri Rust 与 JS API 2.13.0、React 19。Gradle 包装器为 8.14.3，配合 OpenJDK 24.0.2、AGP 8.13.2、Kotlin 2.3.10、JVM 17 字节码和 NDK r29。系统最低 API 24，编译和目标 API 36。需要支持 ES2020 和容器查询的系统 WebView。设备回归环境为 Android 16、WebView 133 与 Android 7.0、WebView 113。WebView 52 无法执行前端模块，需先更新系统网页组件。

Tauri 2.13.0 的 Jackson 2.15.3 在初始化时可能引用 [API 26 才有的异常](https://developer.android.com/reference/java/lang/BootstrapMethodError)。Android 工程只为 ExceptionUtil.isFatal 的这一项类型检查增加版本判断。R8 规则显式保留 TauriActivity.getPluginManager 供 JNI 调用。升级依赖时用 API 24 重测调试和 Release 冷启动。参见 [Jackson #4653](https://github.com/FasterXML/jackson-databind/issues/4653)。

在新 PowerShell 中将 JAVA_HOME 指向上述 JDK，ANDROID_HOME 指向 SDK，确保能调用 sdkmanager、adb、pnpm 和 cargo。Windows 下需要允许构建进程创建符号链接。Android 工程随仓库提供，直接构建。重新运行 android init 会改写原生定制。

```powershell
$env:Path = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:Path"
$env:NDK_HOME = "$env:ANDROID_HOME\ndk\29.0.14206865"
sdkmanager "platform-tools" "platforms;android-36" "build-tools;36.0.0" "build-tools;35.0.0" "ndk;29.0.14206865"
rustup target add aarch64-linux-android x86_64-linux-android
pnpm install --frozen-lockfile
Set-Location apps/mobile
pnpm check
pnpm build
adb devices -l
pnpm exec tauri android dev
```

只连接获准使用的测试设备。调试服务器监听 1421，Windows 上按 TAURI_DEV_HOST 绑定地址，使用可信开发网络。按 Ctrl+C 结束 dev 后再打包。dev 从 Vite 加载，离线验证使用嵌入前端的调试 APK。

模拟器启动时保留开机动画。若 Gradle 已成功但迟迟没有安装，检查 `adb shell getprop init.svc.bootanim`。使用 `-no-boot-anim` 时它可能为空，即使 `sys.boot_completed` 已为 1。移除此参数重新启动，等到返回 `stopped`。可参照 [cargo-mobile2 的模拟器启动等待逻辑](https://github.com/tauri-apps/cargo-mobile2/blob/dev/src/android/device.rs#L200-L225)。

## 构建和安装

每次只运行一个 Android 构建。固定响应回放副本必须使用独立的 CARGO_TARGET_DIR，避免临时 CA、测试项目和正常构建共享增量输出。不同目标共享 Gradle 中间文件和 universal 输出路径。下列命令在 apps/mobile 执行，完成检查后按 ABI 分开保存。Python 3 通过 Android Build Tools 检查最终 Manifest、DEX 类定义、原生库、图标、资源和同次生成的 Tauri 权限。

```powershell
$apk = "src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk"
pnpm exec tauri android build --debug --apk --target aarch64
python tests/check_apk.py $apk arm64-v8a
& "$env:ANDROID_HOME\build-tools\36.0.0\apksigner.bat" verify --verbose $apk
Copy-Item $apk "$env:TEMP/yezi-arm64-debug.apk"
pnpm exec tauri android build --debug --apk --target x86_64
python tests/check_apk.py $apk x86_64
Copy-Item $apk "$env:TEMP/yezi-x86_64-debug.apk"
```

如果构建被打断或 DEX 检查失败，退出并行任务后在 src-tauri/gen/android 下运行 `./gradlew :app:clean`，再从 apps/mobile 重建。Kotlin 的增量缓存不适用于 Windows 跨盘的 Cargo 源码与 Gradle 工程，工程关闭了该缓存。

对全新隔离设备设置 ANDROID_SERIAL，先核对系统属性、测试包是否已存在，再通过 adb install 安装对应 ABI 的包。以下例子使用 ARM64。首次安装不加覆盖参数，设备上已有同名应用时换用干净的测试环境。

```powershell
adb shell getprop ro.product.model
adb shell getprop ro.build.version.release
adb shell getprop ro.product.cpu.abilist
adb shell pm path com.yezi.mobile.debug
adb install "$env:TEMP/yezi-arm64-debug.apk"
```

1. 在隔离设备关闭 Wi-Fi 并打开飞行模式，从启动器点「叶子测试」。载入后应看到本地目录和重试。进入设备页，比对系统版本与 ABI 顺序。
2. 从顶部设备按钮打开设备页，再打开说明。连续系统返回应依次回到设备页、首页、系统。旋转、切换系统深浅色和字号、切入后台再回来，确认系统栏不遮挡操作区。
3. 在 Android 设置中只清测试包的缓存。用 `adb shell run-as com.yezi.mobile.debug ls -li files/yezi` 比对数据库。回到桌面后用 `adb shell am kill com.yezi.mobile.debug` 回收后台进程，再从图标启动验证持久化。
4. 恢复联网，观察刷新或主动重试。失败保留已读内容，成功时由核心发送清单变化信号。运行日志位于测试包私有的 files/yezi/logs。主源和镜像的证据分别记录，不从“已同步”推断首跳成功。

## 隔离测试候选

在仓库根按上文准备好 SDK、JDK、两个 Rust 目标和锁定依赖后执行。输出目录必须不存在。脚本用临时 PKCS12 为本轮四个安装包签名，退出时删除密钥。重跑会生成新证书和摘要。复核旧包请使用留存文件、独立记录的证书指纹与文件摘要。同一轮的两个版本才可配对覆盖。

```powershell
$dir = Join-Path $env:TEMP ("yezi-candidate-" + [guid]::NewGuid())
python -B apps/mobile/tests/test_check_apk.py
python -B apps/mobile/tests/build_candidate.py $dir 4005
```

命令使用 [Tauri APK 构建](https://v2.tauri.app/distribute/google-play/) 生成双 ABI 安装版 Release。随后 Gradle 用同一对原生库重打包，脚本逐项核对库摘要。Gradle 属性 `yeziTestVersionCode` 只对 Release 生效，同时选用 `com.yezi.mobile.test` 和「叶子测试」。不设置该属性时，分发身份和版本取默认值。版本名来自根 package.json。测试构建不使用桌面更新凭据。不要在正式构建中设置这个属性。

- `test-4004.apk` 和 `test-4005.apk` 同时包含 arm64-v8a 和 x86_64。用同一文件在专用真机和模拟器验证。先查设备和包名，确认没有同名应用。在无账号的隔离设备上全新安装旧版，离线收藏后通过系统安装新版。复核安装前后版本码、签名、base.apk 摘要和收藏。再回收进程并重开。
- `arm64-4005.apk` 和 `x64-4005.apk` 用于独立核对单 ABI 包体与性能。单 ABI 包与双 ABI 文件分开记录。
- 每次打包后立即检查同次生成的本地命令授权、最终 APK 和签名。单独复查时将下列变量设为验收时留存的值，确保 gen/schemas 对应同一构建。仅对 APK 执行 `apksigner verify --verbose --print-certs` 无需源码或密钥。

```powershell
python -B apps/mobile/tests/check_apk.py "$dir/test-4005.apk" arm64-v8a x86_64 --test-release --version-code 4005 --version-name 0.4.3 --cert-sha256 $cert --sha256 $digest --previous "$dir/test-4004.apk"
```

按[验收矩阵](../../.scratch/android-08-release/spec.md)保留设备与隐私证据。正式分发需要独立的[应用签名](https://developer.android.com/studio/publish/app-signing)、渠道和地区核对。

## 浏览与收藏

首页通过 `catalog().browse_home` 在 Android 范围内读取精选和最近更新。进入发现，在 Android 和网络应用条件下搜索 LocalSend。清空平台选择时应提示选择平台，选择全部平台后可重新搜索。分类、平台、关键词、时间档和排序通过 `browse_apps` 在核心内交叉处理后分页。加载下一页，打开详情再按系统返回，检查条件、滚动位置和后续页。弹层打开时切换系统字号，系统返回应先关闭弹层。

详情先读本地，源码仓与有效发布仓由核心分别提供。首页和发现进入时可自动重验过期详情，从我的进入时仅手动刷新联网。收藏绑定源码项目。用隔离目录和固定 Release 响应验证收藏后离线重启、从我的打开缓存详情、取消收藏再重启。没有缓存时仍可阅读目录概要。设备截图和首屏测量方法见 [Android 03 验收记录](../../.scratch/android-03-catalog/evidence/README.md)。

## 发现、在线搜索与趋势

发现页有分类、最新、趋势三个视图。搜索按钮在标题栏，列表滚动到任何位置都能打开，搜索覆盖在当前视图上，关闭后回到原视图。从分类视图打开时沿用当前分类，在搜索中改选的分类和排序只影响搜索结果。平台是各视图共用的条件，在搜索中改选后，原视图也按新平台从第一页开始。平台没有变化时，原视图的筛选、已加载页数和滚动位置都保持。首次按运行平台筛选，清空平台是一种有效选择，返回和重载后保持。

| 命令 | 内容 |
| --- | --- |
| `browse_apps` | 本地列表的一页、总数，以及平台筛选前的总数、各平台数量和平台未知的条目数 `unconfirmed`。列表展示后补查到的平台随 `found` 交回，由核心一并筛选和计数。最新使用 `window`，取值 `days7`、`days30`、`days90`、`released`，各档互斥，沿用 [ADR-0021](../adr/0021-latest-catalog-new-arrivals-view-and-reverse-sort.md) |
| `browse_categories` | 分类总数与代表应用，同样接收 `found` |
| `search_history` | 读取，或记录、删除、清空后返回整份历史 |
| `search_online` | 在线结果的一页。去掉本地已命中的项目和重复坐标。失败或超时时有旧页则返回旧页、缓存时间和原因，没有旧页则以原因拒绝。`mode` 取值 `cached`（有效期内的旧首页先交付，并以 `revalidate` 要求重验）、`revalidate`、`force`（用户要求重新搜索）、`stored`（只读缓存，恢复页面时使用） |
| `trend_board` / `trend_cards` | 六榜的名次、增量周期、取得时间和失败原因。没有仓库信息的行标 `needs_card`，超过 12 小时的标 `card_expired`，随后每批 10 个读取，手动刷新时重新读取全部未收录仓库。每个仓库返回 `card`、`error`，或两者同时返回（刷新失败，保留旧信息） |
| `app_platforms` | 补查平台，区分已确认、无安装包和未知 |

搜索、榜单和仓库信息的失败原因取值相同：`rate-limited`、`timeout`、`network`、`unavailable`，仓库信息另有 `not-found`。由核心按响应判断，界面不解析错误文字。

这些命令不读取安装状态，没有 Android 桥时照常工作。平台未知的项目不计入任何平台的数量，只要选了平台就会显示，并标明正在确认或未确认，确认没有安装包才归入「其他」。依据见 [ADR-0045](../adr/0045-mobile-platform-boundaries.md#能力与动作)。列表各行沿用请求时的名次，晚到的富卡和平台结果只填写自己的仓库。榜单没有给出周期增量时只显示总星标。切回榜单、回到趋势视图、恢复前台、恢复联网或清单同步后向核心重读榜单，由核心判断缓存是否新鲜，重读期间保留当前列表。账号快照的 `generation` 变化（登录、退出、换号）后清空在线结果，只恢复缓存仍允许显示的部分。已打开的未收录详情和收藏列表先只留仓库坐标，再重新读取。未收录行在名称下显示仓库坐标，同名仓库可以区分。上游榜单不含分类，分类筛选按收录目录进行，另有「未收录」一项。

在下面的浏览器命令后加 `--discovery` 可重放平台、最新、历史、在线翻页、限流、六榜、过期榜单、平台未确认、仓库信息未加载和未更新的原因、双语窄屏。

## 项目详情、README 与文件导出

本节的「构建文件」是构建资产（[CONTEXT.md](../../CONTEXT.md)）在移动端界面上的名称。

详情依次显示身份与版本、主操作、APK 选择、发布说明、构建文件、项目信息、相似项目和 README。文件名单默认折叠，正在处理的任务始终显示。从相似项目进入另一详情后，系统返回恢复原项目的 README 语言和滚动位置。

| 命令 | 内容 |
| --- | --- |
| `browse_detail` | 返回 `project`（开发者、托管源、主页、协议、统计、收录标记）和 `files`（当前发布的全部文件、大小、平台、架构和校验依据，不含下载地址）。`incomplete` 表示刷新后才能导出，`moved_to` 表示发布仓已转移，`private` 表示已确认私有，后两种刷新无效。`action` 是当前发布可做的事：`apk` 有适用安装包，`export` 只能导出。联网失败时 `failure` 给出原因，其余字段仍是本机副本 |
| `app_actions` | 按顺序返回每行的 `action`，与详情用同一规则，每批至多 128 项，GitHub 之外的托管源相同。只读本机有效期内的详情，不联网。没有详情、已过期或私有的项目返回空 |
| `similar_apps` / `recent_views` | 相似项目与理由。最近浏览的读取、记录和清空，每次返回整份列表 |
| `confirmed_icons` / `icon_source` | 批量读取已确认图标，每批至多 48 项。未收录项目的图标来源，`mode` 取值 `cached`（只读本机，离线和「我的」也可用）、`normal`（可联网找到第一个来源）、`next`（换下一个） |
| `readme_page` | `cached` 只读本地，`normal` 与 `refresh` 联网。每种语言带各自的读取时间 `read_at`。没读全时以 `kept` 列出沿用本机副本的语言，并给出与上节相同的失败原因。没读全的正文不写入缓存。只读取 GitHub 仓库，其他托管源返回 `unsupported`，界面给出源码仓链接，不说成没有 README |
| `prepare_readme` / `readme_image` | 正文准备不联网。图片经核心缓存后以 `data:` 返回，请求不带访问令牌，WebView 不直接连接图片主机 |
| `hand_off` | 把网页链接、文本或 PNG 交给系统，返回系统是否接受。只接受 http 和 https 地址 |
| `file_exports`、`start_file_export`、`save_file_export` | 下载到私有目录并核对摘要，再写入系统选择器给出的文档 |
| `stop_saving_export`、`cancel_file_export` | 前者停止正在进行的保存，文件回到待保存。后者取消下载或丢弃文件，对保存中的任务无效 |

正文在 WebView 内净化后渲染，脚本和内联事件都不保留，章节锚点在页内跳转，其他链接只经 `hand_off` 打开。能打开链接的平台还提供「问题反馈」，在源码仓新建 Issue 并填好名称和版本，地址由 [buildIssueUrl](../../apps/tauri/src/utils/appHelper.ts) 与桌面共用。[readmeRender](../../apps/tauri/src/components/AppDetailModal/readmeRender.ts) 负责渲染，[markdownImages](../../apps/tauri/src/services/markdownImages.ts) 负责图片回填，Tauri 桌面端与移动端共用。正文里的图片地址可以是 http 或局域网主机，请求不带凭据，与桌面相同。

导出与安装互相独立，命令、文件键和私有目录都不同。导出写入用户在系统选择器中给出的文档，安装把文件交给 PackageInstaller 会话，两者都不经 FileProvider。FileProvider 只用于把复制的图片交给剪贴板。导出不写下载回执、安装会话和已装记录。

取消选择器后任务回到待保存。每次保存有自己的编号，停止保存只影响这一次，选择器尚未返回也有效。只写入空文档：所选文档已有内容时不写也不删，任务以 `target_occupied` 回到待保存。写入失败或中途停止时，叶子写过的文档和确认为空的文档会删除，无法判断的保留。摘要与发布方不符的文件立即删除。任务只属于本次运行，私有目录在首次读取任务时清空。发布变化后，旧版任务只能丢弃。

已确认私有的仓库不提供导出，因为下载不带访问令牌。登录期间读取的独立发布仓不能证明是公开的，仍可导出，但任务随该账号会话结束而消失。发布仓已转移时，文件地址属于新仓，与收录坐标不符，按「构建资产取自有效发布仓的同一条 Release」（[CONTEXT.md](../../CONTEXT.md)、[ADR-0035](../adr/0035-unified-installer-and-inplace-update-engine.md)）拒绝，安装与导出相同。界面给出新坐标和发布页链接，收录清单更新后恢复。桌面的普通下载不做这项比对，可以直接下载。

退出登录或换号后，未收录项目的详情、README、手动更换的图标和列表摘要只留仓库坐标，再重新读取。公开仓库的导出任务保留到本次运行结束。

「继续查看」的读取、记录和清空在移动端由核心一次完成。桌面两端沿用各自的编排和偏好写入。GPUI 与移动端共用核心的掩码类型，Tauri 由 `recentViewsMask.ts` 实现，两份实现都按 [recent-views-mask.json](../../tests/fixtures/recent-views-mask.json) 的样例测试。

能力快照的 `export_files`、`open_links`、`clipboard` 决定这些操作是否出现，命令入口再核对一次。浏览版可以导出，不能安装。模拟 iOS 只能阅读和查看文件。

在下面的浏览器命令后加 `--detail` 可重放详情、README、图片预览、构建文件、导出状态、深色、大字号和横屏。设备测试参考 [Android 12 验收记录](../../.scratch/android-12-detail/evidence/device.md)。用 `sendevent` 注入双指手势时，每个触点都要带压力值，并且不能与上一次相同，否则系统按悬停处理。

## 前台下载与核验

详情页选择具体 APK，点「下载并核验」。从「我的 → 下载任务」可查看进度、取消或重试。需要同一次发布的完整核验依据和可信包名。缺少记录、选择过期或换仓时刷新详情重新选择。无官方摘要时保存实测值，展示「未校验」。清单读取失败、冲突与摘要不符分别阻止发布。签名证书指纹只描述归档，不能证明签名与已装版本兼容。

`start_apk_download` 只接受 `request` 内的 `appId`、`selectionKey`、`attemptId`、`previousAttemptId`。核心在登记时核对同一项目的上次尝试标识，首次下载传空值，已被新任务取代的请求不能再次开工。操作标识是 16 个随机字节的小写十六进制串，重试使用新值。`cancel_apk_download` 只接收 `request.attemptId`。事件 `yezi://downloads-changed` 只唤醒当前文档，`apk_downloads` 返回按启动顺序倒排的各项目最近一次尝试，运行时修订号用于丢弃迟到的回执。

核心在 `files/yezi/apk-downloads/<attemptId>/` 写入 `transfer.part`。核验阶段 Kotlin 只读取同目录的 `candidate.apk`，将编译后的清单以唯一资源名隔离，避免读取 WebView 的同名清单。清单展开上限为 8 MiB。核对包名、签名信息、系统与原生库要求并复算摘要后，核心才可发布为 `complete.apk`。SQLite 的 `apk_downloads` 保留当前任务与已用标识。进程重建清理未完成文件并复核完成文件，不自动续传。

在仓库根执行如下隔离测试。HTTPS 测试需要 PATH 上的 OpenSSL 和本地 Cargo 缓存。归档测试需要先构建移动调试包，并且只在一次性模拟器安装独立测试程序。测试程序会加载 WebView，读取自有归档并报告签名指纹。每次生成使用临时签名，重复执行请使用新的模拟器覆盖层。

```powershell
cargo test --locked -p yezi-core --lib apk_
python apps/mobile/tests/https_download.py
$fixtures = Join-Path $env:TEMP ("yezi-reader-" + [guid]::NewGuid())
python apps/mobile/tests/apk_samples.py $fixtures --mib 4 --classes apps/mobile/src-tauri/gen/android/app/build/tmp/kotlin-classes/universalDebug
adb install "$fixtures/reader-test.apk"
adb shell am instrument -w org.yezi.readertest/.ReaderTest
```

按下方浏览器命令追加 `--downloads` 检查下载视图。实机验证方法与本地 HTTPS 样例见 [Android 05 验收记录](../../.scratch/android-05-download/evidence/README.md)。

## 确认和系统安装

默认安装版在构建时从共享种子的 Android 标识生成有限的包名可见性声明，按需核对安装目标、管理记录及用户请求关联的项目。没有全量包查询权限。浏览版不声明安装与卸载请求权限、目标包名或安装回调接收器。下列命令在 apps/mobile 执行，切换前保存对应 APK。

```powershell
$env:ORG_GRADLE_PROJECT_yeziInstall = "false"
pnpm exec tauri android build --debug --apk --target x86_64
python tests/check_apk.py $apk x86_64 --browse
Remove-Item Env:ORG_GRADLE_PROJECT_yeziInstall
pnpm exec tauri android build --debug --apk --target x86_64
python tests/check_apk.py $apk x86_64
```

1. 在详情或下载任务里核对应用、包名、版本、发布仓、文件和校验结论。上游没有摘要时须另行勾选风险。用户确认后才读来源授权。API 26 起如未授权，可主动进入[本来源设置](https://developer.android.com/reference/android/content/pm/PackageManager#canRequestPackageInstalls())。回来后重读授权与任务，仍需再次确认。API 24–25 先读全局「未知来源」开关。关闭时可主动进入安全设置，返回后重新核对。应用不会自行更改系统设置。
2. `install_apk` 只接收 `request` 内的 `attemptId`、`installId`、`previousInstallId`、`allowUnverified`、`previewId` 和 `allowSourceChange`。沿用下载尝试，每次安装另生成 16 字节随机标识。前序指向同一下载的上一次安装，首次传 null。核心调用 `recheck_apk`，复核有效发布仓、选择、归档与设备要求。SQLite 的 `apk_installs` 每个包名只允许一条活动会话，关联落盘后才开始写入。Kotlin 边写入边核对字节数和实测 SHA-256。写入并同步后，核心再次复核发布仓、选择和发布凭据。失效时放弃未提交的会话。Kotlin 在提交前检查授权和已装包身份。
3. [PackageInstaller](https://developer.android.com/reference/android/content/pm/PackageInstaller) 的确认界面由系统负责。应用私有接收器按尝试和会话核对回执，应用未打开时也可在 `files/yezi/install-inbox` 原子保存结果。系统提交返回前仍显示准备中。API 24–25 若在提交时中断且缺少系统回执，显示待确认。`apk_installs` 在启动、恢复前台和用户重新查询时读取回执。仅系统成功且包名、版本与签名均匹配时，才在「我的应用」显示该次安装的实际版本名和版本码。超过 JavaScript 安全整数范围的版本码按十进制文本传递。查询受限或系统结果不明时显示待确认，可重新查询，不会重新提交。安装记录独立于下载任务，不能据此判断设备上所有应用的当前状态。

使用隔离模拟器测试自有样本，见 [Android 06 验收记录](../../.scratch/android-06-install/evidence/README.md)。在 src-tauri/gen/android 执行 `./gradlew :app:testUniversalDebugUnitTest` 验证写入与回调边界。在下面的浏览器命令末尾添加 `--installs` 对照确认页。

## 我的应用与手动更新

「我的应用」只读本地记录。安装成功时，核心将系统回执和实际包身份一同写入 SQLite。手动关联从项目详情进入，核心依据有效发布仓和官方目录原文解析唯一包名。用户在弹层中核对项目、包名、实际版本和签名后确认，核心再次读取系统事实。冲突、多渠道、来源不明或签名缺失的目标不能关联。浏览其他目录条目不会触发设备扫描。

- `apk_installs` 在启动和恢复前台时核对受管包。系统查询受限会显示上次确认信息。只有可见范围内确认不存在的包才标为「已移除」。签名不符的同名包保留旧证据，不能打开、覆盖或卸载。管理弹层的「取消关联」只在本机解除关系。已有成功回执不会在冷启动后恢复已解除的关联。收藏独立保留。
- 「检查更新」调用 `check_apk_updates`，按有效发布仓读取最新正式 Release，复用更新规则、条件请求和单 APK 筛选。只展示待核对版本。失败和无候选保留上次可信结果。部分失败显示未确认数量与限流提示。离线快照按当前包映射和规则复核。点「更新」或「核对」后刷新详情，选择 APK 并主动下载。版本标签、显示版本与实际版本码相互独立。
- `preview_apk_install` 核对实际包，预览标识绑定下载尝试和已装证据。覆盖安装要求相同包名、完全一致的当前签名证书集合及更高的版本码。签名轮换缺少兼容性证据时停止。发布仓改变需另行确认。系统提交前再次核对已装目标，取消或失败保留原记录。
- `preview_apk_link` 只接受源码项目标识。`manage_apk` 通过 `request` 内的 `appId`、`id` 和 `action` 确认关联、取消关联、打开应用或前往系统卸载。包名由核心提供。系统卸载页的返回仅触发重读。确认移除或外部换回同签名低版本后，详情和下载任务允许重新下载同一份构建资产。历史成功回执不授权再次安装。

在独立模拟器用 `python apps/mobile/tests/apk_samples.py <新目录> --updates` 生成无权限、可启动的同签名、异签和包名变体样本。只在隔离回放构建中加入样本包名。浏览器命令追加 `--updates` 检查界面。设备回放与限制见 [Android 07 验收记录](../../.scratch/android-07-updates/evidence/README.md)。

## 设置、网络与收录清单

从「我的 → 设置」进入。外观直接使用核心启动快照提供的主题、语言、界面缩放和字号选项。系统字号由 WebView 叠加，系统栏跟随当前画布。手机分组位置单独写入 `ui.mobile.settings_anchor`。同键保存串行等待数据库回执，失败只恢复该键最近一次成功值。替换设置完成后发送无载荷的 `yezi://settings-changed`，页面会重读本地快照并丢弃先前的编辑及同步回执。

- 下载加速镜像留空表示不使用下载镜像，仍跟随系统代理。Android 系统配置经内置桥送入核心，无法解析或使用 PAC 时显示明确提示。只有代理状态会在设置页显示。可用本机固定响应核对直连测速与镜像测速的路由，禁止在日常设备上改代理。
- 「收录清单」展开后可编辑额外地址，或从系统文档选择器选择 JSON。新增源需要确认信任。文档授权留在 Android，核心只接收不透明标识及限长内容。离线时「立即同步」只检查本地文档。读取、校验或写入失败时保留可用目录。重新选择同一文档可恢复授权。详情时效由核心配置决定，收藏和我的应用仍需主动刷新。
- 在下面的浏览器命令后加 `--settings` 可重放慢同步、跨页切换主题和语言、配额、确认和横竖屏。设备测试参考 [Android 09 验收记录](../../.scratch/android-09-settings/evidence/README.md)。

## 自动化与边界

根目录运行 `cargo test --locked --workspace` 覆盖宿主会话和共享核心，无需 Android SDK。仅 Android 目标装配 Tauri 和 Kotlin，业务经 yezi-core。参照 [Tauri 移动桥](https://v2.tauri.app/develop/plugins/develop-mobile/)与[能力授权](https://v2.tauri.app/security/capabilities/)，[本地 main 权限](../../apps/mobile/src-tauri/capabilities/main.json)只开放启动、刷新、设备信息、外观与分组偏好、镜像及配额、GitHub 账号会话（`mobile_account`）与当前尝试的用户码复制和浏览器验证（`account_action`）、清单源与文档授权、目录浏览与发现、图标、本地收藏、私有 APK 下载、安装决策、结果读取与受管应用操作，以及相似项目、最近浏览、列表行动作、README、构建资产导出和系统交付（`hand_off`）。图标由核心按应用 ID 定位，壳仅编码图标目录内的图片。设备信息不可用返回 null，目录快照字段缺失保留已有值，空数组确认清空。

以下浏览器对照在仓库根执行，需要 Python Playwright 和 Chromium。脚本拦截请求，只提供本地构建文件与种子固定响应。截图不证明原生安装、系统返回或 Android 联网。

```powershell
$env:DEMO_OUT_DIR = Join-Path $env:TEMP ("yezi-demo-" + [guid]::NewGuid())
pnpm --dir apps/tauri build:demo
pnpm --dir apps/mobile build
python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .shots/android-shell
```
