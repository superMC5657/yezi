# ADR-0003: 嵌入式 SQLite 持久化与 ETag 条件请求缓存

- **状态**: Accepted
- **日期**: 2026-09-03
- **决策者**: 架构与核心团队

## 上下文

客户端需要离线可用性、已安装应用生命周期追踪以及抵御 GitHub API 严格限流（未认证 60次/小时）。

## 决策

1. 选用 Rust 嵌入式关系型数据库 `rusqlite`（开启 `bundled` 特性，零外部环境依赖），在本地用户目录 `%APPDATA%/com.yezi.app/yezi.db` 统一管理数据。
2. **ETag 条件请求缓存机制**：
   - 建立 `api_etag_cache` 表，存储 GitHub 各 Release 接口返回的 ETag 标识与 Payload 快照。
   - 发起更新轮询时携带 `If-None-Match: <etag>` 请求头。返回 `304 Not Modified` 时复用正文，仍有一次网络往返。按 [GitHub REST 条件请求说明](https://docs.github.com/en/rest/using-the-rest-api/best-practices-for-using-the-rest-api#use-conditional-requests)，正确携带授权头并收到 304 才能确定免扣主配额。
   - 打开应用详情时，各部分只请求一次（`detail_service.rs`、`github/readme_fetch.rs`）：
     - 详情请求 `releases/latest`、`/repos/{owner}/{repo}` 和按需获取的默认 README。各端点独立使用可用的 ETag，手动强刷跳过验证器。收录库已给出官方图标时，不再查找仓库里的图标。
     - 两个客户端会同时请求详情和 README 语言变体。变体先列根目录，非强制刷新时只等待同一应用正在进行的详情，不启动新的详情请求。默认分支直接用 `HEAD` 表示，不另外查询分支名。
     - GitHub 返回的 README 原文以文件的 git blob 哈希作 ETag。它与目录列表里的 `sha` 相同时，直接用详情已下载的原文，只下载其余语言；不同则重新下载。
     - README 变体只有全部读到时才写入数据库和内存缓存。有语言没读到时交回已读到的部分和原因，下次打开重新读取，避免把缺失的语言当作仓库没有提供。
3. 建立 `installed_apps` 表维护已安装应用的安装途径（MSI/便携版）、路径、安装哈希与快捷方式信息。
4. 建立 `user_settings` 表与 `user_favorites` 表维护外观主题、当前镜像节点、OAuth 登录凭据与本地收藏夹。
