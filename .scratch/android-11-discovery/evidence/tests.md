# 测试记录

2027-01-01，Rust 1.101.0 MSVC、Node 24.14.0、pnpm 10.33.0、Python 3.13.0。独立的 APPDATA、LOCALAPPDATA、TEMP 和 Cargo 输出目录，Cargo 离线。

## 命令与结果

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked --workspace --no-fail-fast` | 2987 通过，0 失败，59 忽略。基线 2972 |
| 其中 `yezi-core --test architecture_guards` | 29 通过 |
| `cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo fmt --all -- --check` | 通过 |
| `python -B scripts/check-android-core.py` | AArch64 链接通过，仅依赖 libc、libdl、libm |
| `cargo build --locked -p yezi-tauri -p yezi-gpui` | 通过 |
| `pnpm --dir apps/mobile check` | 类型检查通过，13 文件 254 项通过。基线 235 |
| `pnpm --dir apps/mobile build` | 通过 |
| `pnpm --dir apps/tauri check` | 198 文件 2591 通过，1 跳过。与基线相同 |
| `pnpm --dir apps/tauri build`、`build:demo` | 通过 |
| `python -B apps/mobile/tests/test_check_apk.py` | 9 通过 |

首次全量测试有 82 项桌面安装器用例报「路径不安全」。原因是本轮的 TEMP 写成了正斜杠 `C:/Y11/tmp`，改为反斜杠后全部通过。安装器代码未改。

被忽略的 59 项需要真实安装包、外部程序或联网，本步没有单独运行。Kotlin 代码未改，没有重跑 Gradle 单元测试。

## 验收对应的用例

| 验收 | 用例 |
| --- | --- |
| 11-01 ① 当前筛选、清除、空选择、数量 | 前端 `shows category totals, platform counts and the chosen sort…`、`offers every platform only when the platform filter emptied the list` |
| 11-01 ② 模拟 iOS | 宿主 `offline_mobile_matrix_owns_platform_even_when_the_user_changes_filters`，[platforms.test.tsx](../../../apps/mobile/tests/platforms.test.tsx) 三组场景 |
| 11-01 ③ 跨日、未知日期、本地库、并列 | 核心 `windows_match_the_desktop_feed_across_day_boundaries_ties_and_local_items`，与桌面最新列表逐项相等。`sort_directions_keep_unknown_dates_last_and_ties_stable`、`platform_counts_cover_the_whole_page_source_and_ignore_the_selection` |
| 11-01 ④ 延迟补查 | 前端 `looks platforms up in one batch and keeps late answers on their own repository`，宿主 `unknown_and_confirmed_empty_platforms_stay_distinct` |
| 11-02 ① 展开、返回、位置 | 前端 `searches an uncataloged repository after resetting an empty platform choice…`、`restores the list under search when its filters did not change` |
| 11-02 ② 无 APK 元数据、切换平台 | 前端 `drops online replies of an earlier query and never applies an old page after a platform change`、`browses boards and online results without device facts on …` 三组 |
| 11-02 ③ 平替、去重、追加失败 | 核心 `local_hits_hidden_rows_and_repeated_coordinates_appear_once`、`commercial_names_explain_the_match_only_when_the_title_does_not`，前端 `explains why a commercial name matched and lists a repository once across online pages` |
| 11-02 ④ 连续输入、离线、清空 | 核心 `fresh_pages_skip_the_network_and_failures_keep_a_dated_page`、`a_reply_from_the_previous_account_is_dropped_without_reaching_the_cache`，宿主 `history_edits_return_the_settled_list_and_survive_a_restart`，前端 `fills, removes and clears history in order even when an earlier edit is slow`、`labels cached online results offline…` |
| 11-03 ① 六榜、时效、刷新失败 | 前端 `keeps the list and a retry when a refresh fails, then replaces it once`，核心 `cached_boards_report_their_time_and_filter_one_document_by_language` |
| 11-03 离线恢复 | 前端 `loads a failed board again after reconnecting or returning to the view` |
| 11-03 ② 无设备信息 | 前端 `browses boards and online results without device facts on …`，宿主 `answers_without_a_device` 在三组场景内调用 |
| 11-03 ③ 增量与状态区分 | 核心 `board_rows_keep_rank_and_never_present_total_stars_as_growth`，前端 `browses six boards, shows growth only when the source reports it and names every state` |
| 11-03 ④ 切榜与共用缓存 | 前端 `ignores boards and cards of a board that is no longer shown`，富卡统一经 `get_repo_cards_batch` 读写 `repo_card_cache` |
| 跨端路径 | 前端 `searches an uncataloged repository after resetting an empty platform choice and returns to the same place`、`keeps each view's filters, sort, loaded pages and scroll position while switching`，另见[设备记录](device.md) |
