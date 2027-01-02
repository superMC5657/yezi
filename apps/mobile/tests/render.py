"""Render offline. Pass DEMO_OUT_DIR, a screenshot directory and optionally --apk, --downloads, --installs, --updates, --discovery, --detail or --settings. Use --settings-09 for the 09 baseline."""
import json
import os
import re
import sys
import tomllib
from pathlib import Path
from urllib.parse import urlparse

from playwright.sync_api import expect, sync_playwright


MOBILE = Path(__file__).resolve().parents[1]
MOBILE_DIST = Path(os.getenv("MOBILE_OUT_DIR", MOBILE / "dist"))
DEMO = Path(sys.argv[1])
OUTPUT = Path(sys.argv[2])
OUTPUT.mkdir(exist_ok=True, parents=True)
APK = "--apk" in sys.argv[3:]
DOWNLOADS = "--downloads" in sys.argv[3:]
INSTALLS = "--installs" in sys.argv[3:]
UPDATES = "--updates" in sys.argv[3:]
DISCOVERY = "--discovery" in sys.argv[3:]
DETAIL = "--detail" in sys.argv[3:]
SETTINGS_09 = "--settings-09" in sys.argv[3:]
SETTINGS = "--settings" in sys.argv[3:] or SETTINGS_09


def serve(route):
    url = urlparse(route.request.url)
    base = {"mobile.test": MOBILE_DIST, "desktop.test": DEMO}.get(url.hostname)
    if base:
        path = (base / (url.path.lstrip("/") or "index.html")).resolve()
        if path.is_relative_to(base.resolve()) and path.is_file():
            if INSTALLS and base == DEMO and path.match("tauri-mock-*.js"):
                # The demo disables external install links. Feed the same fixed IPC result as
                # App.deepLinkInstallGuard.test.tsx without changing any rendering code.
                body, count = re.subn(r'case"handle_deep_link":return [^;]+;',
                                      'case"handle_deep_link":return {action:"install_app",'
                                      'payload:{app_id:"localsend/localsend"}};', path.read_text("utf-8"))
                assert count == 1
                return route.fulfill(body=body, content_type="text/javascript")
            return route.fulfill(path=path)
    route.abort()


def desktop(browser, theme):
    page = browser.new_page(viewport={"width": 1280, "height": 860}, locale="zh-CN")
    page.route("**/*", serve)
    page.goto(f"https://desktop.test/?theme={theme}&lang=zh")
    page.locator(".app-brand-badge").wait_for()
    if SETTINGS:
        page.locator('[data-view-id="settings"]').first.click()
        page.locator(".settings-section").first.wait_for()
    else:
        page.get_by_text("我的应用" if UPDATES else "最新", exact=True).first.click()
        page.locator(".installed-actions-group" if UPDATES else ".app-card").first.wait_for()
    if INSTALLS:
        page.evaluate("window.dispatchYeZiDeepLink('yezi://install/localsend/localsend')")
        page.locator(".modal-layer-confirm .modal-kv").wait_for()
    if APK or DOWNLOADS:
        page.locator(".app-card .app-name").first.click()
        page.get_by_title("查看全部构建资产").click()
        page.locator(".asset-list-scroll").wait_for()
    if DETAIL:
        page.locator(".app-card .app-name").first.click()
        page.locator(".readme-markdown-body").wait_for()
    if DOWNLOADS:
        page.locator(".asset-list-scroll").get_by_text("选用", exact=True).first.click()
        page.get_by_role("button", name="下载", exact=True).click()
        page.get_by_role("progressbar").first.wait_for()
        page.wait_for_timeout(300)
    else:
        page.wait_for_timeout(600)
    page.screenshot(path=OUTPUT / f"tauri-{theme}.png", animations="disabled")
    page.close()


def mobile(browser):
    seed = json.loads((MOBILE.parents[1] / "assets/data/catalog.json").read_text("utf-8"))
    apps = [
        {**{k: row[k] for k in ("id", "name", "description", "platforms", "category")},
         "latest_version": row.get("default_version"), "released_at": row.get("released_at"),
         "added_at": row.get("added_at"), "stars": row.get("stars"), "source": "remote", "cataloged": True,
         "forge": "github", "platform_state": "known"}
        for row in sorted(seed, key=lambda row: row["id"] != "localsend/localsend")
        if DISCOVERY or "android" in row.get("platforms", [])
    ][:120 if DISCOVERY else 20]
    if INSTALLS or UPDATES:
        apps[0] = {**apps[0], "id": "yezi-test/sample", "name": "叶子安装样例", "description": "隔离测试包"}
    page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True,
                            has_touch=True, locale="zh-CN", color_scheme="light")
    page.route("**/*", serve)
    errors = []
    page.on("pageerror", lambda error: errors.append(error))
    support = dict(enabled=INSTALLS or UPDATES, global_install_permission=INSTALLS)
    page.add_init_script("const apps = " + json.dumps(apps) + "; const support = " + json.dumps(support) + """
        const {enabled} = support;
        let installs = JSON.parse(sessionStorage.getItem("installs")) || {...support, revision: 0, installs: [], installed: []};
        window.result = (status, installId = installs.installs[0].install_id) => {
          const {app_id, package_name, version, attempt_id, facts} = downloads.tasks[0];
          const row = {app_id, package_name, version, attempt_id, status, install_id: installId, version_code: facts.version_code, version_name: facts.version_name};
          const managed = {...row, id: installId, release_repo: app_id, origin: 'yezi', visibility: 'confirmed',
            signer_sha256: facts.signer_sha256};
          installs = {...support, revision: installs.revision + 1, installs: [row], installed: status === 'installed' ? [managed] : installs.installed};
          sessionStorage.setItem("installs", JSON.stringify(installs));
          window.dispatchEvent(new Event('yezi://downloads-changed'));
          return installs;
        };
        const countPlatforms = rows => Object.fromEntries(['windows', 'macos', 'linux', 'ios', 'android', 'other']
          .map(id => [id, rows.filter(app => app.platforms.includes(id)).length]));
        window.catalog = apps;
        window.requests = [];
        window.authorized = false;
        window.opened = 0;
        let generation = 0, saved = [];
        let downloads = JSON.parse(sessionStorage.getItem("downloads")) || {revision: 0, tasks: []};
        window.progress = patch => {
          downloads = {revision: downloads.revision + 1, tasks: [{...downloads.tasks[0], ...patch}]};
          sessionStorage.setItem("downloads", JSON.stringify(downloads));
          window.dispatchEvent(new Event('yezi://downloads-changed'));
          return downloads;
        };
        window.taskList = long => {
          const task = downloads.tasks[downloads.tasks.length - 1];
          const rows = long ? apps.slice(1, 14).map(app => ({...task, app_id: app.id, release_repo: app.id,
            attempt_id: app.id, file_name: app.name + '.apk', digest: 'pending', status: 'interrupted', reason: null})) : [];
          downloads = {revision: downloads.revision + 1, tasks: [...rows, task]};
          window.dispatchEvent(new Event('yezi://downloads-changed'));
        };
        const appearance = JSON.parse(sessionStorage.getItem('appearance')) || {
          theme: {value: 'system', options: ['light','dark','system']},
          language: {value:'zh-CN', options:['zh-CN','en-US']},
          font_size: {value:'14', options:['12','14','16']},
          ui_scale: {value:'100', options:['100','110','125','150']}
        };
        let mirror = sessionStorage.getItem('mirror') || 'direct';
        let list = JSON.parse(sessionStorage.getItem('sources')) || {revision: 1, primary: 'official', sources: []};
        window.__TAURI_INTERNALS__ = {
          async invoke(name, args) {
            switch (name) {
              case 'get_startup_snapshot':
                if (location.search === '?error') throw Error('private_storage_unavailable');
                return { apps, generation: ++generation, appearance: structuredClone(appearance), capabilities: {
                  platform:'android', device:true, apk_download:true, query:enabled, uninstall:enabled,
                  install:enabled ? support.global_install_permission ? 'global' : 'source' : 'unsupported',
                  system_theme:true, system_proxy:true, documents:true,
                  export_files:true, open_links:true, clipboard:true, ...window.platform
                } };
              case 'mobile_account': return { generation:1, attempt:0, status:'anonymous', user:null,
                client_id:'', flow:'idle', user_code:null, verification_uri:null, retry_ms:null, failures:0 };
              case 'settings_anchor':
                if (args.anchor) sessionStorage.setItem('anchor', args.anchor);
                return sessionStorage.getItem('anchor');
              case 'apply_theme': return;
              case 'save_appearance':
                appearance[args.key].value = args.value;
                sessionStorage.setItem('appearance', JSON.stringify(appearance));
                return;
              case 'network_settings':
                return {proxy:window.proxyStatus || 'system', generation:'1', active_mirror:mirror, quotas:[
                  {host:'github.com', resource:'core', rate_limit_remaining:34, rate_limit_limit:60,
                   rate_limit_reset:1800000000},
                  {host:'codeberg.org',resource:'core',rate_limit_remaining:99,rate_limit_limit:100}
                ]};
              case 'switch_mirror':
                mirror = args.mirrorId || 'direct';
                sessionStorage.setItem('mirror', mirror);
                return mirror;
              case 'test_proxy': return {generation:'1',success:true,latency_ms:288};
              case 'catalog_sources': return list;
              case 'pick_catalog_document': return 'document:' + '0'.repeat(64);
              case 'save_catalog_sources':
                if (!args.confirmed || args.revision !== list.revision) throw 'unconfirmed';
                list = {...list, revision: list.revision + 1, sources: args.sources};
                sessionStorage.setItem('sources', JSON.stringify(list));
                return list;
              case 'acknowledge_catalog': return true;
              case 'browse_home':
                return { featured: apps.slice(0, 5), recent: apps.slice(5, 10), fallback: false };
              case 'browse_apps': {
                const {query, category, platforms, sort, ascending, window: period, page} = args.filter;
                const matched = apps.filter(app => (!category || app.category === category)
                  && period !== 'days7'
                  && (!query || (app.name + app.id).toLowerCase().includes(query.toLowerCase())
                    || query === 'Photoshop' && app.category === 'graphics'));
                const found = matched.filter(app => app.platforms.some(id => platforms.includes(id)));
                const key = app => sort === 'stars' ? app.stars ?? 0
                  : Date.parse((period === 'released' ? app.released_at : app.added_at) ?? app.released_at ?? 0);
                if (sort !== 'default') found.sort((a, b) => (key(b) - key(a)) * (ascending ? -1 : 1));
                const items = found.slice(0, page * 50).slice((page - 1) * 50);
                const unconfirmed = Number(!!window.fault?.unconfirmed);
                if (unconfirmed) items[1] = {...items[1], platforms: [], platform_state: 'unknown'};
                return { items: items.map(app => ({...app, alternative: query === 'Photoshop' ? 'Adobe Photoshop' : undefined})),
                  total: found.length, has_more: found.length > page * 50, matched: matched.length, unconfirmed,
                  platform_counts: countPlatforms(matched) };
              }
              case 'browse_categories': {
                const found = apps.filter(app => app.platforms.some(id => args.platforms.includes(id)));
                const ids = [...new Set(found.map(app => app.category))];
                return { total: found.length, matched: apps.length, platform_counts: countPlatforms(apps),
                  groups: ids.map(id => { const rows = found.filter(app => app.category === id);
                    return {id, count: rows.length, top: rows.slice(0, 3)}; }) };
              }
              case 'search_history': {
                const {change} = args;
                let rows = JSON.parse(sessionStorage.getItem('history')) || [];
                if (change === 'clear') rows = [];
                if (change?.record) rows = [change.record, ...rows.filter(row => row !== change.record)];
                if (change?.remove) rows = rows.filter(row => row !== change.remove);
                sessionStorage.setItem('history', JSON.stringify(rows));
                return rows;
              }
              case 'search_online': return window.discovery.online(args);
              case 'trend_board': return window.discovery.board(args);
              case 'trend_cards': return window.discovery.cards(args);
              case 'app_platforms': return window.discovery.platforms(args);
              case 'catalog_icon': return null;
              case 'app_actions': return args.appIds.map(id => window.actions?.[id] ?? null);
              case 'confirmed_icons': return args.appIds.map(() => null);
              case 'recent_views': {
                let rows = JSON.parse(sessionStorage.getItem('recent')) || [];
                if (args?.change === 'clear') rows = [];
                else if (args?.change) rows = [args.change.open, ...rows.filter(id => id !== args.change.open)];
                sessionStorage.setItem('recent', JSON.stringify(rows));
                return rows.map(id => apps.find(app => app.id === id)).filter(Boolean);
              }
              case 'similar_apps': return window.project?.similar(args) ?? {target_id: args.appId, items: []};
              case 'readme_page': return window.project?.readme(args) ?? {app_id: args.appId, owner: '', repo: '', host: 'github.com',
                variants: [], kept: [], failure: null, unchecked: false, unsupported: false};
              case 'readme_image': return window.project.image(args.url);
              case 'icon_source': return window.project.icon(args);
              case 'hand_off': window.handed = [...window.handed ?? [], args.item]; return !window.refused;
              case 'file_exports': return window.project?.exports ?? {revision: 0, tasks: []};
              case 'start_file_export': case 'cancel_file_export': case 'stop_saving_export': case 'save_file_export': return window.project.export(name, args.request);
              case 'apk_downloads': return downloads;
              case 'apk_installs': return installs;
              case 'preview_apk_install': {
                const previous = installs.installed.find(row => row.app_id === downloads.tasks[0].app_id) ?? null;
                return {id: 'review', previous, source_changed: !!previous && previous.release_repo !== downloads.tasks[0].release_repo};
              }
              case 'preview_apk_link': return window.link;
              case 'manage_apk': {
                const {id, action, appId} = args.request;
                if (id !== window.link.id || appId !== window.link.app_id) throw 'stale';
                if (action === 'link') installs.installed = [window.link];
                if (action === 'unlink') installs.installed = [];
                installs.revision++;
                window.lastAction = action;
                return;
              }
              case 'check_apk_updates':
                if (Object.keys(args || {}).length || downloads.tasks.length) throw 'unexpected';
                installs.installed = window.checked;
                installs.revision++;
                return;
              case 'install_permission': return window.authorized;
              case 'install_settings': window.opened++; return;
              case 'install_apk': {
                if (window.holdInstall) return new Promise((_, reject) => {
                  window.rejectInstall = () => reject("device_unknown");
                });
                const {attemptId, previousInstallId, installId, allowUnverified} = args.request;
                window.requests.push(args.request);
                if (!window.authorized) throw 'permission_required';
                if (args.request.previewId !== 'review') throw 'stale';
                if (window.link && !args.request.allowSourceChange) throw 'source_changed';
                if (attemptId !== downloads.tasks[0].attempt_id || previousInstallId !== (installs.installs[0]?.install_id ?? null))
                  throw 'already_started';
                if (!allowUnverified && downloads.tasks[0].status === "completed_unverified") throw 'unverified';
                return result("pending", installId);
              }
              case 'start_apk_download': {
                const {appId, selectionKey, attemptId, previousAttemptId} = args.request;
                if (previousAttemptId !== (downloads.tasks[0]?.attempt_id ?? null)) throw Error('already_started');
                const file = window.apk.candidates.find(file => file.key === selectionKey);
                if (appId !== apps[0].id || !file || !/^[0-9a-f]{32}$/.test(attemptId)) throw Error('selection_changed');
                return progress({app_id: appId, release_repo: window.repo || appId, selection_key: file.key, file_name: file.name,
                  version: window.version || 'v0.0.0-fixture', package_name: window.apk.package_name, attempt_id: attemptId,
                  status: 'downloading', received: 12582912, total: 33554432, digest: 'pending',
                  sha256: null, reason: null, facts: null});
              }
              case 'cancel_apk_download':
                if (args.request.attemptId !== downloads.tasks[0].attempt_id) throw Error('selection_changed');
                return progress({status: 'cancelled'});
              case 'favorite_apps': return saved;
              case 'toggle_favorite':
                saved = saved.length ? [] : apps.filter(a => a.id === args.appId);
                return saved.length > 0;
              case 'browse_detail':
                if (window.holdRefresh && args.mode === 'refresh') {
                  await new Promise(resolve => { window.finishRefresh = resolve; });
                }
                if (window.finishRefresh && args.mode === 'cached' && !navigator.onLine) {
                  window.readOffline = true;
                }
                return { app_id: args.appId, release_repo: window.repo || args.appId, description: '',
                  version: window.version || 'v0.0.0-fixture', released_at: '2026-03-01', ...window.project?.detail(args.appId), changelog: window.project ? '### 新增\\n\\n- 批量发送文件夹\\n- **修复** 大文件传输中断\\n\\n完整记录见[发布页](https://example.org/releases)' : enabled ? '隔离测试包' : '固定样本 · 局域网文件传输',
                  status: 'available', has_apk: !!window.apk, apk: window.apk, is_stale: false, cached_at: 1, action: window.actions?.[args.appId] ?? null, ...window.project?.release };
              case 'device_info':
                return location.search === '?unknown' ? null :
                  { system_version: '16', abis: ['arm64-v8a', 'armeabi-v7a'] };
              case 'refresh_catalog':
                if (args.reason === 'startup' || !navigator.onLine) throw Error('offline');
                if (args.reason === 'manual' || args.reason === 'reconnect') {
                  if (window.slowSync) {
                    await new Promise(resolve => {window.finish = resolve});
                  }
                  window.dispatchEvent(new Event('yezi://catalog-changed'));
                  if (window.revoked) return {failures:[{index:2, reason:'address'}], source_revision:list.revision,
                    updated:false, graduated:[], count:apps.length, failed_sources:1, all_failed:false};
                  return {failures:[],source_revision:list.revision,updated:true,graduated:[],count:apps.length,failed_sources:0,all_failed:false};
                }
            }
            throw Error('Unexpected command: ' + name);
          }
        };
    """)

    def capture(name):
        page.wait_for_timeout(330)
        page.evaluate("() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))")
        page.wait_for_function("""() => document.getAnimations().every(
          a => a.effect.getTiming().iterations === Infinity || a.playState === 'finished')""")
        bad = page.evaluate("""() => [...document.querySelectorAll('button,main,input,nav,[role=dialog],.modal-body')]
          .filter(el => {
            const r = el.getBoundingClientRect();
            const control = el.matches('button,input');
            if (!r.width) return false;
            if (r.right > innerWidth + 1 || r.x < -1) return true;
            if (!control) return r.bottom > innerHeight + 1 || r.y < -1 || el.scrollWidth > el.clientWidth + 1;
            if (r.width < 44 || r.height < 44) return true;
            if (el.matches('.segmented-item') && el.scrollWidth > el.clientWidth + 1) return true;
            const scroller = el.closest('main, .modal-body');
            if (!scroller || scroller.scrollHeight <= scroller.clientHeight)
              return r.bottom > innerHeight + 1 || r.y < -1;
            const bounds = scroller.getBoundingClientRect();
            // DOMRects are viewport pixels. Scroll offsets use the unzoomed CSS box.
            const scale = bounds.height / scroller.offsetHeight;
            const top = (r.top - bounds.top) / scale + scroller.scrollTop;
            return !['auto', 'scroll'].includes(getComputedStyle(scroller).overflowY) ||
              bounds.top < -1 || bounds.bottom > innerHeight + 1 || r.height / scale > scroller.clientHeight + 1 ||
              top < -1 || top + r.height / scale > scroller.scrollHeight + 1;
          }).map(el => [el.className, el.outerHTML.slice(0, 70), el.getBoundingClientRect().toJSON()])""")
        assert not bad and page.evaluate("document.documentElement.scrollWidth <= innerWidth"), (name, bad)
        page.screenshot(path=OUTPUT / f"mobile-{name}.png", animations="disabled")

    def tap(name):
        page.get_by_role("button", name=name, exact=isinstance(name, str)).tap()

    def wait(text):
        page.get_by_text(text, exact=False).filter(visible=True).first.wait_for()

    def home_content():
        wait("最近更新")
        expected = apps[:10]
        rows = page.get_by_role("main").get_by_role("button", name=re.compile(r"^查看 .+ 详情$"))
        expect(rows).to_have_count(len(expected))
        for i, row in enumerate(expected):
            expect(rows.nth(i)).to_contain_text(row["name"])

    page.goto("https://mobile.test/")
    wait("刷新失败")
    home_content()
    if SETTINGS:
        settings_scenarios(page, wait, tap, capture)
        assert not errors, errors
        page.close()
        return
    if APK or DOWNLOADS or INSTALLS or UPDATES or DISCOVERY or DETAIL:
        if DETAIL:
            detail_scenarios(page, wait, tap, capture)
        elif DISCOVERY:
            discovery_scenarios(page, wait, tap, capture)
        elif UPDATES:
            update_scenarios(page, wait, tap, capture)
        elif INSTALLS:
            install_scenarios(page, wait, tap, capture)
        elif DOWNLOADS:
            download_scenarios(page, wait, tap, capture)
        else:
            apk_scenarios(page, wait, tap, capture)
        assert not errors, errors
        page.close()
        return
    capture("light")
    tap("重试")
    wait("已同步")
    home_content()
    page.emulate_media(color_scheme="dark")
    capture("dark")
    tap("发现")
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    main = page.get_by_role("main")
    page.wait_for_timeout(250)
    main.evaluate("m => m.scrollTop = 540")
    scroll = main.evaluate("m => m.scrollTop")
    assert scroll > 0
    tap("查看 " + apps[11]["name"] + " 详情")
    wait("有效发布仓")
    page.go_back()
    expect(page.get_by_role("button", name="分类，当前为 全部分类")).to_be_visible()
    page.wait_for_timeout(350)
    assert abs(main.evaluate("m => m.scrollTop") - scroll) < 1
    tap("查看 " + apps[11]["name"] + " 详情")
    wait("有效发布仓")
    page.reload()
    wait("有效发布仓")
    page.go_back()
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    capture("restored")
    assert abs(main.evaluate("m => m.scrollTop") - scroll) < 1
    main.evaluate("m => m.scrollTop = 0")
    tap(re.compile("分类，当前"))
    tap(re.compile("^网络应用"))
    page.get_by_role("dialog").wait_for(state="hidden")
    tap("搜索应用")
    search = page.get_by_role("searchbox", name="搜索应用")
    search.fill("LocalSend")
    expect(page.get_by_role("listitem")).to_have_count(1)
    capture("search")
    tap("查看 LocalSend 详情")
    wait("此版本未找到 APK")
    expect(page.get_by_role("heading", name="LocalSend")).to_be_visible()
    page.reload()
    wait("此版本未找到 APK")
    tap("收藏")
    page.get_by_role("button", name="取消收藏").wait_for()
    capture("detail")
    tap("返回")
    expect(search).to_have_value("LocalSend")
    expect(page.get_by_role("button", name="分类，当前为 网络应用")).to_be_visible()
    tap("我的")
    wait("本地收藏")
    capture("mine")
    tap("发现")
    page.set_viewport_size({"width": 844, "height": 390})
    tap(re.compile("平台，当前"))
    expect(page.locator("nav")).to_have_js_property("inert", True)
    page.reload()
    expect(page.get_by_role("dialog")).to_be_visible()
    expect(page.locator("[inert] [role=dialog]")).to_have_count(0)
    page.get_by_role("checkbox", name="Android").tap()
    capture("filters")
    page.go_back()
    wait("未选择平台，请")
    expect(page.locator("nav")).to_have_js_property("inert", False)
    capture("landscape")
    tap("清除条件")
    page.set_viewport_size({"width": 320, "height": 568})
    page.evaluate("document.documentElement.style.setProperty('--font-scale','1.4')")
    search.fill("zzz-no-match")
    wait("本地未找到匹配应用")
    capture("large")
    tap("设备")
    wait("arm64-v8a")
    tap("设备信息说明")
    expect(page.get_by_role("dialog")).to_be_visible()
    capture("overlay")
    page.go_back()
    wait("支持的 ABI")
    page.go_back()
    expect(search).to_have_value("zzz-no-match")
    page.evaluate("sessionStorage.removeItem('recent')")
    page.goto("https://mobile.test/?unknown")
    tap("设备")
    wait("无法读取设备信息")
    capture("unknown")
    page.go_back()
    wait("最近更新")
    page.goto("https://mobile.test/?error")
    wait("无法打开本地目录")
    capture("failure")
    page.context.set_offline(True)
    page.goto("https://mobile.test/")
    wait("当前离线")
    home_content()
    capture("offline")
    tap("数据来源")
    expect(page.get_by_role("dialog")).to_be_visible()
    tap("关闭")
    expect(page.get_by_role("dialog")).to_have_count(0)
    tap("重试")
    page.context.set_offline(False)
    wait("已同步")
    home_content()
    assert not errors, errors
    page.close()


def discovery_fixture(page):
    """Trend and online results use made-up repositories. Times and counts are fixed."""
    page.evaluate("""() => {
      const local = catalog.slice(0, 6);
      const repo = (id, description, extra) => ({id, name: id.split('/')[1], description, source: 'unknown', cataloged: false,
        category: 'external', platforms: [], platform_state: 'unknown', forge: 'github', stars: 18240, ...extra});
      const outside = [
        repo('fixture-labs/extraordinarily-long-repository-name-without-breaks', '名称很长的仓库，用来检查换行'),
        repo('fixture/desk-notes', '跨桌面平台的便签', {stars: 964}),
        repo('fixture/library-only', '只发布源码包的开发库', {stars: 52100}),
        repo('fixture/pending', '平台查询失败的项目', {stars: 73}),
      ];
      const facts = {
        [outside[0].id]: ['android', 'windows', 'macos', 'linux', 'ios'], [outside[1].id]: ['windows', 'linux'], [outside[2].id]: [],
      };
      const time = 1790000000;
      window.fault = {};
      window.discovery = {
        board({board, language, force}) {
          const name = board ?? 'weekly';
          if (fault.board === 'hang') return new Promise(done => { window.releaseBoard = () => done(discovery.rows(name)); });
          if (fault.board === 'empty') return {...discovery.rows(name), status: 'empty', items: []};
          if (fault.board && !fault.cached) return {...discovery.rows(name), status: 'error', error_kind: fault.board, cached_at: null, items: []};
          return {...discovery.rows(name), ...fault.board && {stale: true, error_kind: fault.board}};
        },
        rows: name => ({board: name, growth_period: {weekly: 'week', monthly: 'month', new: 'week'}[name] ?? 'today', status: 'ok', error_kind: null, stale: false, cached_at: time,
          items: [outside[0], local[0], outside[1], local[1], outside[2], outside[3], ...local.slice(2)].map((app, i) => ({...app,
            needs_card: fault.cards === 'missing' && app.source === 'unknown',
            card_expired: fault.cards === 'old' && app.source === 'unknown', ...['daily', 'weekly', 'monthly'].includes(name) && i !== 2 && {stars_gained: 1480 - i * 140}}))}),
        cards: ({appIds}) => appIds.map((id, i) => ({error: ['rate-limited', 'timeout', 'not-found', 'unavailable'][i],
          ...fault.cards === 'old' && i !== 2 && {card: outside.find(app => app.id === id)}})),
        platforms: ({appIds}) => appIds.map(id => ({id, state: !(id in facts) ? 'unknown' : facts[id].length ? 'known' : 'none',
          platforms: facts[id] ?? []})),
        online({page}) {
          const base = {page, duplicates: 1, revalidate: false, stale: false, cached_at: time, error: null};
          if (fault.online === 'page' && page > 1) throw 'network';
          if (fault.online === 'limit') throw 'rate-limited';
          if (fault.online === 'listed') return {...base, items: [], has_more: false};
          if (fault.online === 'stale') return {...base, items: outside.slice(0, 2), has_more: false, stale: true, error: 'network'};
          return {...base, items: page === 1 ? outside.slice(0, 2) : outside.slice(2), has_more: page === 1};
        },
      };
    }""")


def detail_fixture(page):
    """The repository text, files and pictures are made up. The project rows come from the bundled catalog."""
    page.evaluate(r"""() => {
      const readme = `# LocalSend 说明

![CI](https://img.shields.io/badge/ci-passing-green.svg) ![license](https://img.shields.io/badge/license-MIT-blue.svg)

在局域网内互传文件，[跳到安装](#安装)，也可阅读[贡献指南](docs/CONTRIBUTING.md)。

> [!TIP]
> 两台设备需要连接同一个网络。

![主界面截图](https://pics.example/main.png)
![设置页截图](https://pics.example/settings.png)
![缺失的截图](https://pics.example/missing.png)

## 支持的系统与架构

| 系统 | 最低版本 | 架构 | 发布渠道 | 说明 |
| --- | --- | --- | --- | --- |
| Android | 7.0 | arm64-v8a, armeabi-v7a, x86_64 | GitHub Releases, F-Droid | 分包与通用包 |
| Windows | 10 | x64, arm64 | winget, scoop | 便携包和安装包 |

## 安装

\`\`\`powershell
winget install --id LocalSend.LocalSend --source winget --accept-package-agreements --accept-source-agreements --scope user
\`\`\`

- [x] 文件夹
- [ ] 剪贴板同步

### 常见问题

1. 找不到设备时检查防火墙。
2. 传输中断后可以继续。
`;
      const picture = (label, w, h) => 'data:image/svg+xml,' + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><rect width="100%" height="100%" fill="#3f7f6b"/><circle cx="${w / 2}" cy="${h / 2}" r="${Math.min(w, h) / 4}" fill="#cfe6dd"/><text x="50%" y="50%" text-anchor="middle" font-size="${Math.round(h / 12)}" fill="#14352b">${label}</text></svg>`);
      const long = 'LocalSend-1.17.0-android-with-an-extraordinarily-long-build-identifier-20260301';
      const file = (name, size, platform, arch, digest) => ({key: 'key-' + name, name, size, platform, arch, digest});
      const files = [
        file(long + '-arm64v8.apk', 21180416, 'android', 'arm64', 'published'),
        file(long + '-armeabi-v7a.apk', 19180416, 'android', 'arm', 'published'),
        file(long + '.apks', 64180416, 'android', null, 'manifest'),
        file('LocalSend-1.17.0.ipa', null, 'ios', null, 'absent'),
        file('LocalSend-1.17.0-windows-x86-64.exe', 16180416, 'windows', 'x64', 'published'),
        file('LocalSend-1.17.0-linux-x86-64.AppImage', 33180416, 'linux', 'x64', 'conflict'),
        file('source-notes.zip', 180416, null, null, 'absent'),
      ];
      const facts = app => ({name: app.name, owner: app.id.split('/')[0], repo: app.id.split('/')[1], forge: 'github', forge_host: 'github.com',
        homepage: 'https://localsend.org/', license: 'Apache-2.0', stars: 68240, forks: 3590, category: app.category, verified: true,
        cataloged: true, source: 'remote', alternatives: ['AirDrop'], platforms: ['windows', 'macos', 'linux', 'android', 'ios']});
      const text = (id, failure = null) => ({app_id: id, owner: id.split('/')[0], repo: id.split('/')[1], host: 'github.com',
        kept: failure ? ['zh-CN', 'en-US'] : [], failure, unchecked: false, unsupported: false, variants: [
          {lang: 'zh-CN', path: 'README_zh.md', read_at: 1790000000, markdown: readme}, {lang: 'en-US', path: 'README.md', read_at: 1790000000, markdown: '# LocalSend guide\n\nShare files nearby.\n\n## Install\n\nUse a package.'}]});
      window.apk = {revision: 'r', abis: ['arm64-v8a', 'armeabi-v7a'], system_version: '16', package_name: 'org.localsend.localsend_app',
        package_source: 'official', incomplete: false, recommended: 'apk-64',
        candidates: [{key: 'apk-64', name: files[0].name, abi: 'arm64-v8a'}, {key: 'apk-32', name: files[1].name, abi: 'armeabi-v7a'}],
        excluded: [{name: files[2].name, abi: null, reason: 'split'}, ...files.slice(3).map(({name}) => ({name, abi: null, reason: 'not_apk'}))]};
      window.actions = {[apps[0].id]: 'apk', [apps[1].id]: 'export', [apps[2].id]: 'apk', [apps[3].id]: 'export'};
      window.project = {
        facts: {}, release: {}, failure: null, exports: {revision: 0, tasks: []},
        similar: ({appId}) => ({target_id: appId, items: appId === apps[0].id ? apps.slice(1, 4).map((app, i) => ({...app,
          reasons: [[{kind: 'keywords', tokens: ['文件传输', '局域网']}], [{kind: 'owner', owner: 'x'}], [{kind: 'category', category: 'network'}]][i]})) : []}),
        readme: ({appId}) => project.unsupported ? {...text(appId), host: 'codeberg.org', variants: [], unsupported: true} : text(appId, project.failure),
        image: url => url.includes('missing') ? null : url.includes('badge') ? picture('badge', 90, 20)
          : url.includes('settings') ? picture('设置页', 480, 900) : picture('主界面', 1200, 700),
        icon: ({appId, mode}) => ({app_id: appId, image: null, source: 'docs', level: mode === 'next' ? 5 : 4, total: 5, can_cycle: true}),
        detail: id => ({version: 'v1.17.0',
          project: {...facts(apps.find(app => app.id === id)), ...project.facts},
          files: {page: 'https://github.com/' + id + '/releases', incomplete: !!project.partial, private: project.partial === 'private', files}, ...project.release}),
        export(name, request) {
          const old = project.exports.tasks[0];
          const source = files.find(item => item.key === (request.fileKey ?? old.file_key));
          const task = name === 'start_file_export' ? {attempt_id: request.attemptId, app_id: request.appId, file_key: source.key, file_name: source.name,
            release_repo: request.appId, version: 'v1.17.0', status: 'downloading', received: 9180416, total: source.size, sha256: null, digest: 'pending', reason: null}
            : {...old, ...name === 'cancel_file_export' ? {status: 'cancelled'} : {status: 'ready', reason: 'target_unwritable'}};
          return project.set(task);
        },
        set(task) {
          project.exports = {revision: project.exports.revision + 1, tasks: [{...project.exports.tasks[0], ...task}]};
          window.dispatchEvent(new Event('yezi://exports-changed'));
          return project.exports;
        },
      };
      // Rows were already labelled from an empty device.
      window.dispatchEvent(new Event('yezi://catalog-changed'));
    }""".replace("apps", "catalog"))


def detail_scenarios(page, wait, tap, capture):
    page.set_default_timeout(5000)
    detail_fixture(page)
    main = page.get_by_role("main")
    dialog = page.get_by_role("dialog")
    section = lambda text: main.get_by_role("heading", name=text).first.evaluate(
        "node => node.scrollIntoView({block: 'start'})")

    def size(width, height, scale=None):
        page.set_viewport_size({"width": width, "height": height})
        page.evaluate("scale => scale ? document.documentElement.style.setProperty('--font-scale', scale)"
                      " : document.documentElement.style.removeProperty('--font-scale')", scale)

    def text_fits():
        # Only code and tables scroll sideways.
        wide = main.evaluate("""view => [...view.querySelectorAll('.readme-markdown-body *')].filter(node =>
          !node.closest('pre, table') && node.getBoundingClientRect().right > innerWidth + 1).map(node => node.outerHTML.slice(0, 80))""")
        assert not wide, wide
        return main.evaluate("""view => [...view.querySelectorAll('.readme-page pre, .readme-page table')]
          .map(node => [node.tagName, node.scrollWidth, node.clientWidth])""")

    def states(name):
        main.evaluate("m => m.scrollTop = 0")
        capture(f"detail-{name}")
        for heading, part in (("发布说明", "release"), ("项目信息", "facts"), ("相似开源项目", "similar"), ("README", "readme"), ("安装", "code")):
            section(heading)
            capture(f"detail-{part}-{name}")

    tap("查看 LocalSend 详情")
    wait("LocalSend 说明")
    wait("部分图片未能加载")
    boxes = text_fits()
    assert all(inner > outer for _, inner, outer in boxes) and len(boxes) == 2, boxes
    states("light")
    page.emulate_media(color_scheme="dark")
    states("dark")

    # Files: folded, unfolded, and one export from start to a place that cannot be written.
    tap(re.compile("^构建文件"))
    section("构建文件")
    capture("files-dark")
    page.emulate_media(color_scheme="light")
    capture("files-light")
    main.get_by_role("button", name=re.compile(r"^仅下载 .+arm64v8\.apk$")).tap()
    wait("正在下载")
    capture("files-downloading")
    page.evaluate("project.set({status: 'ready', received: 21180416, sha256: 'ab'.repeat(32), digest: 'verified'})")
    wait("已下载，尚未保存")
    tap("保存到…")
    wait("所选位置无法写入")
    capture("files-unwritable")
    page.evaluate("project.set({status: 'ready', reason: 'target_occupied'})")
    wait("所选位置已有同名文件")
    capture("files-occupied")
    page.evaluate("project.set({status: 'blocked', sha256: 'cd'.repeat(32), digest: 'mismatch', reason: 'digest_mismatch'})")
    wait("文件已删除")
    capture("files-mismatch")
    tap(re.compile("^构建文件"))
    capture("files-folded")

    # Pictures: open, zoom, switch, close where the reader was.
    section("README")
    picture = main.get_by_alt_text("设置页截图")
    picture.scroll_into_view_if_needed()
    before = main.evaluate("m => m.scrollTop")
    picture.tap()
    dialog.wait_for()
    capture("image-light")
    for _ in range(4):
        dialog.get_by_role("button", name="放大").tap()
    capture("image-zoomed")
    dialog.get_by_role("button", name="上一张").tap()
    expect(dialog.get_by_role("button", name="重置缩放")).to_have_text("100%")
    dialog.get_by_role("button", name="复制图片").tap()
    dialog.get_by_role("button", name="已复制").wait_for()
    assert page.evaluate("atob(handed.at(-1).image).startsWith('\\x89PNG')")
    page.evaluate("window.refused = true")
    dialog.get_by_role("button", name="已复制").tap()
    dialog.get_by_role("button", name="复制失败").wait_for()
    capture("image-copy-failed")
    page.go_back()
    dialog.wait_for(state="hidden")
    assert abs(main.evaluate("m => m.scrollTop") - before) < 1

    # A refused link and copy stay beside the text.
    tap("章节导航")
    capture("outline")
    main.get_by_role("navigation", name="章节导航").get_by_text("安装", exact=True).tap()
    main.get_by_role("button", name="复制", exact=True).tap()
    main.get_by_role("button", name="复制失败").wait_for()
    main.get_by_text("贡献指南").tap()
    wait("无法在浏览器中打开")
    capture("link-refused")
    page.get_by_role("button", name="关闭通知").tap()
    page.evaluate("window.refused = false")
    main.get_by_role("button", name="EN", exact=True).tap()
    wait("LocalSend guide")
    capture("readme-en")
    main.get_by_role("button", name="中文", exact=True).tap()
    wait("LocalSend 说明")

    # Another project and back to the same place.
    section("相似开源项目")
    before = main.evaluate("m => m.scrollTop")
    main.get_by_role("listitem").filter(has_text="同一作者").get_by_role("button").tap()
    expect(main.get_by_role("heading", name="相似开源项目")).to_have_count(0)
    assert main.evaluate("m => m.scrollTop") == 0
    page.go_back()
    main.get_by_role("heading", name="相似开源项目").wait_for()
    page.wait_for_function("top => Math.abs(document.querySelector('main:not([hidden])').scrollTop - top) < 2", arg=before)

    # Narrow with large text, cached text, a local project outside the catalog.
    page.evaluate("project.failure = 'rate-limited'; project.partial = 'private';"
                  "project.release = {status: 'unavailable', is_stale: true, failure: 'rate-limited'};"
                  "project.facts = {name: 'extraordinarily-long-repository-name-without-breaks', verified: false, source: 'local', cataloged: false}")
    size(320, 568, "1.4")
    main.evaluate("m => m.scrollTop = 0")
    tap("刷新详情")
    wait("未能更新 README")
    wait("发布信息请求失败：请求过于频繁")
    boxes = text_fits()
    assert all(inner > outer for _, inner, outer in boxes) and len(boxes) == 2, boxes
    states("large")
    tap(re.compile("^构建文件"))
    section("构建文件")
    wait("私有仓库的文件需要登录凭据")
    capture("files-large")
    page.emulate_media(color_scheme="dark")
    section("README")
    picture = main.get_by_alt_text("主界面截图")
    picture.scroll_into_view_if_needed()
    picture.tap()
    dialog.wait_for()
    capture("image-large-dark")
    page.set_viewport_size({"width": 844, "height": 390})
    capture("image-landscape")
    page.go_back()
    size(390, 844)
    page.emulate_media(color_scheme="light")

    # The README of other hosts is never read, which is not the same as having none.
    page.evaluate("project.unsupported = true; project.failure = null; project.partial = null; project.release = {};"
                  "project.facts = {...project.facts, forge: 'codeberg', forge_host: 'codeberg.org'}")
    tap("刷新详情")
    wait("叶子暂不读取此托管源的 README")
    section("README")
    capture("readme-unsupported")
    page.go_back()
    wait("继续查看")
    region = main.get_by_role("region", name="继续查看")
    region.evaluate("node => node.scrollIntoView()")
    capture("recent")
    size(320, 568, "1.4")
    region.evaluate("node => node.scrollIntoView()")
    capture("recent-large")
    size(390, 844)
    tap("清空浏览记录")
    expect(main.get_by_text("继续查看")).to_have_count(0)


def discovery_scenarios(page, wait, tap, capture):
    page.set_default_timeout(5000)
    discovery_fixture(page)
    main = page.get_by_role("main")
    dialog = page.get_by_role("dialog")

    def chip(name):
        main.get_by_role("button", name=re.compile(f"^({name})(，当前为|, currently)")).tap()
        dialog.wait_for()

    def pick(name, option):
        chip(name)
        dialog.get_by_role("button", name=re.compile("^" + re.escape(option))).first.tap()
        dialog.wait_for(state="hidden")

    def view(name):
        page.get_by_role("tab", name=name, exact=True).tap()

    def size(width, height, scale=None):
        page.set_viewport_size({"width": width, "height": height})
        page.evaluate("scale => scale ? document.documentElement.style.setProperty('--font-scale', scale)"
                      " : document.documentElement.style.removeProperty('--font-scale')", scale)

    def top():
        main.evaluate("m => m.scrollTop = 0")

    # 11-01: platforms, categories and the latest page.
    tap("发现")
    rows = page.get_by_role("listitem")
    rows.first.wait_for()
    capture("catalog-light")
    chip("平台")
    capture("platforms-light")
    dialog.get_by_role("button", name="全部平台").tap()
    capture("platforms-all")
    tap("清空选择")
    page.go_back()
    wait("未选择平台，请")
    capture("platforms-none")
    tap("清除条件")
    rows.first.wait_for()
    chip("分类")
    capture("categories-light")
    dialog.get_by_role("button", name=re.compile("^网络应用")).tap()
    dialog.wait_for(state="hidden")
    expect(main.get_by_role("button", name="分类，当前为 网络应用")).to_be_visible()
    capture("category-rows")
    tap("清除条件")
    page.evaluate("fault.unconfirmed = true")
    pick("排序", "星标从多到少")
    wait("1 个项目的平台未能确认")
    top()
    wait("平台未确认")
    capture("catalog-unconfirmed")
    page.evaluate("fault.unconfirmed = false")
    tap("清除条件")
    view("最新")
    rows.first.wait_for()
    capture("latest-light")
    chip("时间")
    capture("periods-light")
    page.go_back()
    pick("时间", "7 天")
    page.get_by_role("button", name="查看 90 天").wait_for()
    capture("latest-empty")
    page.get_by_role("button", name="查看 90 天").tap()
    rows.first.wait_for()
    page.emulate_media(color_scheme="dark")
    capture("latest-dark")
    chip("排序")
    capture("sort-dark")
    page.go_back()

    # 11-03: boards, cached results and failures.
    view("趋势")
    wait("榜单取自")
    wait("平台未确认")
    capture("trends-dark")
    chip("榜单")
    capture("boards-dark")
    page.go_back()
    page.evaluate("Object.assign(fault, {board: 'rate-limited', cached: true})")
    tap("刷新榜单")
    wait("的榜单。")
    expect(rows.first).to_be_visible()
    page.emulate_media(color_scheme="light")
    capture("trends-stale")
    page.evaluate("Object.assign(fault, {board: 'timeout', cached: false})")
    pick("榜单", "月趋势")
    page.get_by_role("button", name="重试").first.wait_for()
    capture("trends-timeout")
    page.evaluate("Object.assign(fault, {board: 'empty'})")
    pick("榜单", "新秀")
    page.locator(".empty").first.wait_for()
    capture("trends-empty")
    page.evaluate("Object.assign(fault, {board: null, cards: 'missing'})")
    pick("榜单", "健康度")
    wait("4 个仓库的信息加载失败，GitHub 请求次数已达上限")
    capture("trends-cards-failed")
    page.evaluate("fault.cards = 'old'")
    pick("榜单", "上升最快")
    wait("GitHub 限流，仓库信息未更新")
    capture("trends-cards-old")
    page.evaluate("fault.cards = null")
    pick("榜单", "周趋势")
    rows.first.wait_for()
    chip("分类")
    capture("trend-categories")
    page.go_back()
    size(320, 568, "1.4")
    top()
    capture("trends-large")
    chip("榜单")
    capture("boards-large")
    page.go_back()
    size(844, 390)
    capture("trends-landscape")
    size(390, 844)

    # 11-02: history, alternatives, online pages and failures.
    view("分类")
    rows.first.wait_for()
    chip("平台")
    dialog.get_by_role("button", name="全部平台").tap()
    page.go_back()
    # The title bar does not scroll, so search opens from any depth.
    main.evaluate("m => m.scrollTop = 1800")
    offset = main.evaluate("m => m.scrollTop")
    assert offset > 844
    capture("catalog-deep")
    button = page.get_by_role("button", name="搜索应用").bounding_box()
    page.touchscreen.tap(button["x"] + button["width"] / 2, button["y"] + button["height"] - 4)
    box = page.get_by_role("searchbox")
    box.fill("Photoshop")
    wait("Adobe Photoshop")
    capture("alternatives-light")
    for query in ("fixture", "https://github.com/fixture-labs/extraordinarily-long-repository-name-without-breaks"):
        box.fill(query)
        page.wait_for_timeout(450)
        box.press("Enter")
    tap("清空关键词")
    wait("搜索历史")
    capture("history-light")
    box.fill("fixture")
    wait("本地未找到匹配应用")
    page.evaluate("fault.online = 'page'")
    tap("在线搜索")
    wait("在线结果")
    rows.first.wait_for()
    expect(main.locator(".page-header .count-badge")).to_have_text("0")
    expect(main.locator(".online-results .count-badge")).to_have_text("2")
    capture("online-light")
    tap("加载更多在线结果")
    wait("后续结果加载失败")
    capture("online-page-failed")
    page.evaluate("fault.online = null")
    page.locator(".online-results").get_by_role("button", name="重试").tap()
    expect(page.get_by_text("后续结果加载失败")).to_have_count(0)
    page.emulate_media(color_scheme="dark")
    capture("online-dark")
    # The keyboard takes about 300 px of this window.
    size(390, 430)
    box.focus()
    last = page.locator(".online-results li").last
    last.scroll_into_view_if_needed()
    expect(last).to_be_in_viewport()
    capture("online-keyboard")
    size(320, 568, "1.4")
    top()
    capture("search-large")
    page.locator(".online-results").evaluate("el => el.scrollIntoView()")
    capture("online-large")
    size(390, 844)
    page.evaluate("fault.online = 'limit'")
    box.fill("fixture-limit")
    wait("本地未找到匹配应用")
    tap("在线搜索")
    wait("GitHub 搜索次数已达上限")
    capture("online-limited")
    page.evaluate("fault.online = 'stale'")
    box.fill("fixture-stale")
    tap("在线搜索")
    wait("的缓存结果")
    capture("online-stale")
    page.evaluate("fault.online = 'listed'")
    box.fill("fixture-listed")
    tap("在线搜索")
    wait("在线结果都已在本地结果中列出")
    capture("online-listed")
    tap("退出搜索")
    rows.first.wait_for()
    page.wait_for_timeout(300)
    assert abs(main.evaluate("m => m.scrollTop") - offset) < 1

    # English names are the longest labels.
    tap("我的")
    tap("设置")
    tap(re.compile("^语言 ·"))
    dialog.get_by_role("button", name="English", exact=True).tap()
    dialog.wait_for(state="hidden")
    tap("Back")
    tap("Discover")
    page.evaluate("Object.assign(fault, {online: null, board: null})")
    size(320, 568, "1.4")
    rows.first.wait_for()
    capture("catalog-en-large")
    view("Trending")
    wait("Board from")
    capture("trends-en-large")
    chip("Board")
    capture("boards-en-large")
    page.go_back()
    size(390, 844)
    page.emulate_media(color_scheme="light")
    capture("trends-en")
    chip("Platforms")
    capture("platforms-en")
    page.go_back()
    dialog.wait_for(state="hidden")

    # The largest font size and scale on the narrowest window.
    tap("Me")
    tap("Settings")
    for title, value in (("Font Size", "Comfortable"), ("Scale", "150%")):
        tap(re.compile("^" + title + " ·"))
        dialog.get_by_role("button", name=value, exact=True).tap()
        dialog.wait_for(state="hidden")
    size(320, 582)
    tap("Back")
    tap("Discover")
    for name in ("Trending", "Latest", "Categories"):
        view(name)
        rows.first.wait_for()
        page.wait_for_timeout(200)
        top()
        capture(name.lower() + "-en-max")


def update_scenarios(page, wait, tap, capture):
    package = "org.yezi.test.sample"
    apk = dict(revision="fixture", abis=["arm64-v8a"], system_version="16", recommended="arm64",
               candidates=[dict(key="arm64", name="YeZi-Sample-arm64-v8a.apk", abi="arm64-v8a")],
               excluded=[], incomplete=False, package_name=package, package_source="official")
    link = dict(id="fixture", app_id="yezi-test/sample", release_repo="yezi-test/archives", package_name=package,
                version_name="2.0", version_code=41, signer_sha256=["0123456789abcdef" * 4],
                origin="manual", visibility="confirmed")
    checked = [
        {**link, "update": dict(status="found", version="v2.1", release_repo=link["release_repo"])},
        *[{**link, "id": name, "app_id": "yezi-test/" + name, "app_name": name,
           "package_name": "org.yezi.test." + name.lower().replace(" ", ""), "visibility": state, "update": update}
          for name, state, update in [
              ("Leaf Notes", "confirmed", dict(status="failed", version="v2.0", release_repo="yezi-test/notes")),
              ("Leaf Pad", "confirmed", dict(status="rate_limited", version="v1.2", release_repo="yezi-test/pad")),
              ("Leaf Lock", "confirmed", dict(status="frozen", version=None, release_repo="yezi-test/lock")),
              ("Leaf Camera", "restricted", None), ("Leaf Mail", "removed", None),
          ]],
    ]
    facts = dict(package_name=package, version_name="2.0", version_code=42, min_sdk=24, device_sdk=36,
                 system_version="16", native_abis=[], device_abis=["arm64-v8a"], split=False,
                 signer_sha256=link["signer_sha256"])
    page.evaluate("data => Object.assign(window, data)", dict(apk=apk, link=link, checked=checked, repo=link["release_repo"],
                                                              version="v2.1", authorized=True))
    tap("查看 叶子安装样例 详情")
    tap("收藏")
    tap("关联已装应用")
    wait("确认关联")
    capture("link")
    page.go_back()
    assert page.evaluate("!window.lastAction")
    tap("关联已装应用")
    tap("确认关联")
    page.wait_for_function("window.lastAction === 'link'")
    expect(page.get_by_role("dialog")).to_have_count(0)
    tap("关闭通知")
    tap("返回")
    tap("我的")
    tap("检查更新")
    wait("发现新版本，待核对")
    assert page.evaluate("!sessionStorage.getItem('downloads') && !requests.length")
    capture("light")
    page.context.set_offline(True)
    wait("当前离线，显示上次检查结果")
    expect(page.get_by_role("button", name="检查更新", exact=True)).to_be_disabled()
    expect(page.get_by_role("button", name="更新", exact=True)).to_be_disabled()
    capture("offline-updates")
    page.context.set_offline(False)
    expect(page.get_by_role("button", name="检查更新", exact=True)).to_be_enabled()
    page.emulate_media(color_scheme="dark")
    capture("dark")
    page.set_viewport_size({"width": 320, "height": 568})
    page.evaluate("document.documentElement.style.setProperty('--font-scale','1.4')")
    capture("large")
    page.set_viewport_size({"width": 390, "height": 844})
    page.evaluate("document.documentElement.style.removeProperty('--font-scale')")
    tap("管理 叶子安装样例")
    wait("打开应用")
    capture("manage")
    tap("卸载应用")
    wait("前往系统卸载")
    capture("uninstall")
    page.go_back()
    expect(page.get_by_role("dialog")).to_have_count(0)
    assert page.evaluate("window.lastAction === 'link'")
    # The catalog switches release repositories between discovery and selection.
    page.evaluate("window.repo = window.link.app_id")
    tap("更新")
    tap("下载并核验")
    wait("正在下载")
    page.evaluate("facts => progress({facts, status: 'verified', digest: 'verified',"
                  " sha256: '9876543210abcdef'.repeat(4)})", facts)
    tap("安装")
    confirm = page.get_by_role("button", name="确认更新")
    expect(confirm).to_be_disabled()
    capture("update")
    page.set_viewport_size({"width": 844, "height": 390})
    page.get_by_role("checkbox").tap()
    expect(confirm).to_be_enabled()
    capture("landscape")
    confirm.tap()
    wait("等待你在系统")
    page.evaluate("result('cancelled')")
    wait("已取消安装")
    tap("重试安装")
    expect(confirm).to_be_disabled()
    assert page.evaluate("requests.length === 1 && JSON.parse(sessionStorage.getItem('installs')).installed[0].version_code === 41")
    page.go_back()
    expect(page.get_by_role("dialog")).to_have_count(0)
    tap("返回")
    wait("发现新版本，待核对")
    tap("管理 叶子安装样例")
    tap("取消关联")
    tap("确认取消关联")
    page.wait_for_function("window.lastAction === 'unlink'")
    expect(page.get_by_role("dialog")).to_have_count(0)
    expect(page.get_by_role("button", name="查看 叶子安装样例 详情")).to_have_count(1)


def install_scenarios(page, wait, tap, capture):
    package = "org.yezi.test.sample"
    apk = dict(revision="fixture", abis=["arm64-v8a"], system_version="16", recommended="arm64",
               candidates=[dict(key="arm64", name="YeZi-Sample-arm64-v8a.apk", abi="arm64-v8a")],
               excluded=[], incomplete=False, package_name=package, package_source="official")
    facts = dict(package_name=package, version_name="2.0", version_code=42, min_sdk=24, device_sdk=36,
                 system_version="16", native_abis=[], device_abis=["arm64-v8a"], split=False,
                 signer_sha256=["0123456789abcdef" * 4])
    page.evaluate("apk => { window.apk = apk }", apk)
    tap("查看 叶子安装样例 详情")
    tap("下载并核验")
    wait("正在下载")
    page.evaluate("facts => progress({facts, status: 'verified', digest: 'verified',"
                  " sha256: '9876543210abcdef'.repeat(4)})", facts)
    tap("安装")
    capture("confirm")
    page.evaluate("window.holdInstall = true")
    tap("确认安装")
    page.wait_for_function("!!window.rejectInstall")
    page.go_back()
    expect(page.get_by_role("dialog")).to_have_count(0)
    page.evaluate("window.holdInstall = false; rejectInstall()")
    wait("无法读取设备信息")
    capture("late")
    tap("关闭通知")
    page.evaluate("facts => progress({facts,attempt_id:'2'.repeat(32),status:'completed_unverified',"
                  "digest:'completed_unverified'})", {**facts, "device_sdk": 24, "system_version": "7.0"})
    wait("已下载 · 未校验")
    tap("安装")
    confirm = page.get_by_role("button", name="确认安装")
    expect(confirm).to_be_disabled()
    risk = page.get_by_role("checkbox", name="我了解未校验的风险")
    page.emulate_media(color_scheme="dark")
    capture("risk")
    page.set_viewport_size({"width": 844, "height": 390})
    risk.tap()
    capture("landscape")
    expect(confirm).to_be_enabled()
    page.set_viewport_size({"width": 320, "height": 568})
    page.evaluate("document.documentElement.style.setProperty('--font-scale','1.4')")
    risk.scroll_into_view_if_needed()
    assert page.locator(".install-target .text-mono").evaluate("el => el.scrollWidth <= el.clientWidth")
    capture("large")
    page.set_viewport_size({"width": 390, "height": 844})
    page.evaluate("document.documentElement.style.removeProperty('--font-scale')")
    confirm.tap()
    wait("安装来源授权")
    wait("开关影响所有应用")
    capture("permission")
    tap("打开设置")
    page.wait_for_function("opened === 1")
    page.evaluate("document.dispatchEvent(new Event('visibilitychange'))")
    wait("未获得来源授权")
    expect(confirm).to_be_disabled()
    risk.tap()
    confirm.tap()
    tap("打开设置")
    page.wait_for_function("opened === 2")
    page.evaluate("authorized = true; window.dispatchEvent(new Event('focus'))")
    wait("已获得来源授权")
    assert page.evaluate("requests.length") == 2
    risk.tap()
    confirm.tap()
    wait("等待你在系统")
    expect(page.get_by_role("dialog")).to_have_count(0)
    page.evaluate("result('cancelled')")
    wait("已取消安装")
    page.get_by_role("main").evaluate("m => m.scrollTop = m.scrollHeight")
    capture("cancelled")
    tap("重试安装")
    expect(confirm).to_be_disabled()
    risk.tap()
    confirm.tap()
    wait("等待你在系统")
    expect(page.get_by_role("dialog")).to_have_count(0)
    page.evaluate("result('unknown')")
    tap("返回")
    tap("我的")
    tap(re.compile("下载任务"))
    page.reload()
    wait("安装结果待确认")
    tap("重新查询")
    assert page.evaluate("requests.length") == 0
    page.emulate_media(color_scheme="light")
    capture("unknown")
    page.evaluate("result('installed')")
    wait("安装成功")
    capture("installed")
    tap("返回")
    expect(page.get_by_role("heading", name="我的应用 1")).to_be_visible()
    capture("mine")
    long_name = "叶子安装样例 · " + "LongApplicationName" * 4
    long_file = "YeZi-" + "LongApplicationName" * 5 + ".apk"
    page.evaluate("""([name, file]) => {
        progress({attempt_id:'3'.repeat(32), app_id:'fixture/long', app_name:name, file_name:file,
                  package_name:'org.yezi.test.long', facts:{...JSON.parse(sessionStorage.getItem('downloads')).tasks[0].facts,
                  package_name:'org.yezi.test.long'},
                  status:'completed_unverified', digest:'completed_unverified'});
    }""", [long_name, long_file])
    tap(re.compile("下载任务"))
    tap("安装")
    expect(page.get_by_role("dialog")).to_contain_text(long_name)
    page.set_viewport_size({"width": 320, "height": 568})
    page.evaluate("document.documentElement.style.setProperty('--font-scale','1.4')")
    expect(page.locator(".install-target")).to_contain_text(long_file)
    assert page.locator(".install-target dd").evaluate_all(
        "values => values.every(el => el.scrollWidth <= el.clientWidth + 1)")
    capture("long-target")
    risk.scroll_into_view_if_needed()
    capture("long-risk")
    assert page.evaluate("requests.length") == 0


def download_scenarios(page, wait, tap, capture):
    package = "org.localsend.localsend_app"
    apk = dict(revision="fixture", abis=["arm64-v8a"], system_version="16", recommended="foss",
               candidates=[dict(key="foss", name="LocalSend-foss-arm64-v8a.apk", abi="arm64-v8a")],
               excluded=[], incomplete=False, package_name=package, package_source="official")
    page.evaluate("apk => { window.apk = apk }", apk)
    tap("查看 LocalSend 详情")
    wait("下载并核验")
    main = page.get_by_role("main")
    capture("start")
    tap("下载并核验")
    wait("12.0 MB / 32.0 MB")
    expect(page.get_by_role("progressbar")).to_have_attribute("aria-valuenow", "37.5")
    main.evaluate("m => m.scrollTop = m.scrollHeight")
    capture("progress")
    tap("返回")
    tap("我的")
    tap(re.compile("下载任务"))
    wait("正在下载")
    tap("取消下载")
    wait("已取消下载")
    page.reload()
    wait("已取消下载")
    capture("cancelled")
    page.evaluate("apk => { window.apk = apk }", apk)
    page.evaluate("progress({status: 'blocked', reason: 'digest_unavailable', digest: 'unavailable'})")
    wait("暂时无法核实")
    capture("unavailable")
    page.evaluate("taskList(true)")
    wait("下载已中断")
    scroll = main.evaluate("el => { el.scrollTop = el.scrollHeight; return el.scrollTop }")
    assert scroll > 0
    tap("查看详情")
    wait("刷新详情")
    assert main.evaluate("el => el.scrollTop") == 0
    tap("返回")
    wait("暂时无法核实")
    assert main.evaluate("el => el.scrollTop") == scroll
    expect(page.get_by_role("button", name="查看详情")).to_be_focused()
    capture("list-return")
    page.evaluate("taskList(false)")
    expect(page.get_by_text("下载已中断")).to_have_count(0)
    page.evaluate("progress({status: 'cancelled', reason: null, digest: 'pending'})")
    tap("重试下载")
    wait("正在下载")
    page.emulate_media(color_scheme="dark")
    page.set_viewport_size({"width": 844, "height": 390})
    page.evaluate("progress({total: null})")
    expect(page.get_by_role("progressbar")).not_to_have_attribute("aria-valuenow", re.compile(".+"))
    capture("landscape")
    page.evaluate("progress({status: 'blocked', reason: 'digest_mismatch', digest: 'mismatch', sha256: 'f'.repeat(64)})")
    wait("文件已删除")
    capture("mismatch")
    tap("重试下载")
    wait("正在下载")
    facts = dict(package_name=package, version_name="2.0", version_code=42, min_sdk=24, device_sdk=36,
                 system_version="16", native_abis=[], device_abis=["arm64-v8a"], split=False,
                 signer_sha256=["0123456789abcdef" * 4])
    page.set_viewport_size({"width": 390, "height": 844})
    page.evaluate("facts => progress({facts, status: 'blocked', digest: 'verified',"
                  " reason: 'package_mismatch', sha256: '9876543210abcdef'.repeat(4)})",
                  {**facts, "package_name": "org.example.other"})
    wait("实际包名与已确认的包名不符")
    tap("核验详情")
    capture("identity")
    tap("重试下载")
    wait("正在下载")
    page.evaluate("facts => progress({facts, status: 'completed_unverified', digest: 'completed_unverified',"
                  " sha256: '9876543210abcdef'.repeat(4)})", facts)
    wait("上游未提供官方")
    tap("核验详情")
    capture("unverified")
    page.set_viewport_size({"width": 320, "height": 568})
    page.evaluate("document.documentElement.style.setProperty('--font-scale', '1.4')")
    page.get_by_text("实际包名", exact=True).evaluate("el => el.parentElement.scrollIntoView()")
    capture("large")
    page.evaluate("document.documentElement.style.removeProperty('--font-scale')")
    page.set_viewport_size({"width": 390, "height": 844})
    page.emulate_media(color_scheme="light")
    page.reload()
    wait("已下载 · 未校验")
    page.evaluate("progress({attempt_id: 'a'.repeat(32), status: 'verified', digest: 'verified'})")
    wait("与官方一致")
    tap("核验详情")
    capture("verified")
    tap("下载说明")
    expect(page.get_by_role("dialog")).to_be_visible()
    page.go_back()
    wait("与官方一致")
    expect(page.get_by_role("button", name=re.compile("安装"))).to_have_count(0)
    expect(page.get_by_text("安装成功")).to_have_count(0)
    page.go_back()
    wait("本地收藏")


def apk_scenarios(page, wait, tap, capture):
    def package(key, abi="arm64-v8a"):
        return dict(key=key, name=f"LocalSend-{key}.apk", abi=abi)

    def fixture(**changes):
        data = dict(revision=json.dumps(changes, sort_keys=True), abis=["arm64-v8a", "armeabi-v7a"], system_version="16",
                    candidates=[package("play-arm64"), package("foss-arm64")],
                    excluded=[dict(name="LocalSend-x64.apk", abi="x86_64", reason="unsupported_abi"),
                              dict(name="LocalSend.aab", abi=None, reason="bundle")],
                    recommended=None, incomplete=False,
                    package_name="org.localsend.localsend_app", package_source="official")
        page.evaluate("apk => { window.apk = apk }", {**data, **changes})

    fixture()
    tap("查看 LocalSend 详情")
    wait("按文件名和渠道")
    options = page.get_by_role("button", name=re.compile(r"\.apk"), pressed=True)
    expect(options).to_have_count(0)
    capture("variants")
    tap(re.compile("foss-arm64"))
    expect(options).to_have_count(1)
    tap("刷新详情")
    expect(options).to_contain_text("foss-arm64")
    tap(re.compile("不可选文件"))
    wait("设备未报告支持此架构")
    page.emulate_media(color_scheme="dark")
    main = page.get_by_role("main")
    main.evaluate("m => m.scrollTop = m.scrollHeight")
    capture("selected")
    page.set_viewport_size({"width": 844, "height": 390})
    page.locator(".apk-picker").evaluate("m => m.scrollIntoView()")
    capture("landscape")
    fixture(candidates=[package("release-with-a-long-filename-without-architecture", None)],
            abis=[], system_version=None, package_name=None, package_source=None,
            excluded=[dict(name="LocalSend-arm64.apk", abi="arm64-v8a", reason="device_unknown")])
    tap("刷新详情")
    wait("待检查")
    expect(options).to_have_count(0)
    page.set_viewport_size({"width": 320, "height": 568})
    page.evaluate("document.documentElement.style.setProperty('--font-scale','1.4')")
    page.locator(".apk-picker").evaluate("m => m.scrollIntoView()")
    capture("unknown")
    page.set_viewport_size({"width": 390, "height": 844})
    page.evaluate("document.documentElement.style.removeProperty('--font-scale')")
    page.emulate_media(color_scheme="light")
    fixture(candidates=[])
    tap("刷新详情")
    wait("此版本没有可选")
    tap(re.compile("不可选文件"))
    main.evaluate("m => m.scrollTop = m.scrollHeight")
    capture("excluded")
    fixture(candidates=[package("arm64"), package("universal", "universal")], recommended="arm64")
    tap("刷新详情")
    expect(options).to_contain_text("arm64")
    capture("recommended")
    tap(re.compile("LocalSend-universal"))
    expect(options).to_contain_text("universal")
    page.evaluate("window.holdRefresh = true")
    tap("刷新详情")
    page.wait_for_function("!!window.finishRefresh")
    page.context.set_offline(True)
    page.wait_for_function("window.readOffline === true")
    expect(page.locator(".apk-picker")).to_have_count(0)
    fixture(candidates=[{**package("universal", "universal"), "key": "replacement"},
                        package("play-universal", "universal")])
    page.evaluate("window.finishRefresh()")
    wait("当前离线")
    wait("按文件名和渠道")
    expect(options).to_have_count(0)
    expect(page.get_by_role("button", name="刷新详情")).to_be_disabled()
    main.evaluate("m => m.scrollTop = m.scrollHeight")
    capture("offline-replaced")
    expect(page.get_by_role("button", name=re.compile("安装|下载"))).to_have_count(0)
    expect(page.get_by_role("link")).to_have_count(0)


def settings_scenarios(page, wait, tap, capture):
    page.set_default_timeout(4500)
    def choose(title, value):
        tap(re.compile("^" + title + " ·"))
        page.get_by_role("dialog").get_by_role("button", name=value, exact=True).tap()
        page.get_by_role("dialog").wait_for(state="hidden")

    tap("我的")
    tap("设置")
    wait("已启用")
    capture("settings-light")
    tap("立即同步")
    wait("同步完成")
    tap(re.compile("收起.*收录清单"))
    capture("settings-ready")
    original = page.viewport_size
    page.set_viewport_size({"width": 1280, "height": 800})
    settings = page.locator("main.mobile-settings")
    width = settings.bounding_box()["width"]
    layout = tomllib.loads((MOBILE.parents[1] / "config/yezi.toml").read_text("utf-8"))["layout"]
    assert width == layout["settings_max_width"]
    assert abs(settings.bounding_box()["x"] * 2 + width - 1280) < 2
    capture("settings-tablet")
    page.set_viewport_size(original)
    tap("主题 · 跟随系统")
    capture("theme")
    page.go_back()
    expect(page.get_by_role("button", name="主题 · 跟随系统")).to_be_focused()
    page.emulate_media(color_scheme="dark")
    expect(page.locator("html")).to_have_attribute("data-theme", "dark")
    tap("展开 API 配额")
    wait("GitHub · GraphQL")
    page.locator("#settings-network").evaluate("el => el.scrollIntoView()")
    capture("quotas-dark")
    tap("收起 API 配额")
    choose("字号", "舒适")
    choose("缩放", "150%")
    page.set_viewport_size({"width": 320, "height": 644})
    settings.evaluate("el => el.scrollTop = 0")
    capture("narrow-zh")
    page.set_viewport_size(original)
    choose("缩放", "100%")
    choose("字号", "标准")
    tap(re.compile("展开.*收录清单"))
    tap("添加源")
    page.get_by_label("额外源地址 1").fill("https://fixture.invalid/catalog.json")
    tap("选择文档")
    wait("本地文档")
    tap("保存并同步")
    wait("额外源提供的应用")
    page.get_by_role("button", name="确认保存").scroll_into_view_if_needed()
    capture("sources-confirm")
    page.evaluate("window.slowSync = true")
    tap("确认保存")
    wait("同步中")
    if not SETTINGS_09:
        tap("展开 下载加速镜像")
    page.get_by_label("下载加速镜像", exact=True).fill("https://mirror.example")
    tap("测速")
    wait("288 ms")
    tap("保存")
    wait("镜像设置已保存")
    page.evaluate("window.proxyStatus = 'unavailable'; window.dispatchEvent(new Event('yezi://network-changed'))")
    wait("无法解析，已回退直连")
    page.locator("#settings-network").evaluate("el => el.scrollIntoView()")
    capture("proxy-failure")
    if not SETTINGS_09:
        tap("收起 下载加速镜像")
        wait("https://mirror.example")
    choose("主题", "明亮")
    choose("语言", "English")
    expect(page.locator("html")).to_have_attribute("lang", "en-US")
    tap("Back")
    expect(page.get_by_role("button", name="Settings")).to_be_focused()
    tap("Settings")
    page.evaluate("window.finish()")
    wait("Apps in the catalog")
    page.evaluate("window.slowSync = false")
    page.locator("#settings-network").evaluate("el => el.scrollIntoView()")
    capture("network-en")
    choose("Language", "简体中文")
    page.evaluate("window.revoked = true")
    tap("立即同步")
    wait("恢复授权")
    page.get_by_text(re.compile("恢复授权")).last.scroll_into_view_if_needed()
    capture("source-revoked")
    choose("语言", "English")
    choose("Font Size", "Comfortable")
    choose("Scale", "150%")
    page.set_viewport_size({"width": 320, "height": 644})
    page.locator("main.mobile-settings").evaluate("el => el.scrollTop = 0")
    capture("narrow")
    page.locator("#settings-network").evaluate("el => el.scrollIntoView()")
    if not SETTINGS_09:
        tap("Expand Download Mirror")
    field = page.locator(".mirror-field")
    assert field.locator("input").bounding_box()["width"] >= field.bounding_box()["width"] * 0.95
    capture("narrow-network")
    page.set_viewport_size({"width": 667, "height": 320})
    tap(re.compile("^Theme ·"))
    capture("wide-dialog")
    tap("Dark")
    page.get_by_role("dialog").wait_for(state="hidden")
    page.reload()
    wait("Appearance")
    expect(page.locator("html")).to_have_attribute("data-theme", "dark")
    expect(page.locator("html")).to_have_attribute("data-font-size", "16")
    expect(page.get_by_role("button", name="Scale · 150%")).to_be_visible()
    assert page.evaluate("sessionStorage.getItem('anchor')") == "appearance"
    capture("wide")
    page.set_viewport_size({"width": 390, "height": 600})
    if not SETTINGS_09:
        tap("Expand Download Mirror")
    editor = page.get_by_label("Download Mirror", exact=True)
    expect(editor).to_have_value("https://mirror.example")
    editor.focus()
    editor.blur()
    if not SETTINGS_09:
        tap("Collapse Download Mirror")
    assert page.evaluate("sessionStorage.getItem('anchor')") == "network"
    page.reload()
    wait("Enabled")
    expect(page.get_by_role("heading", name="Network", exact=True)).to_be_in_viewport()
    if SETTINGS_09:
        expect(editor).to_have_value("https://mirror.example")
    else:
        expect(editor).to_have_count(0)
        expect(page.get_by_text("https://mirror.example")).to_be_in_viewport()
    capture("network-restored")
    tap("Back")
    wait("Local favorites")
    page.set_viewport_size({"width": 360, "height": 760})
    capture("mine-en")
    tap("Discover")
    wait("LocalSend")
    capture("discover-en")


with sync_playwright() as playwright:
    browser = playwright.chromium.launch()
    print("Chromium", browser.version)
    mobile(browser)
    desktop(browser, "light")
    desktop(browser, "dark")
    browser.close()
