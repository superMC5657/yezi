"""Offline account layouts with a simulated IPC boundary. Pass the mobile dist and output path."""
import base64
import json
import sys
from pathlib import Path
from urllib.parse import urlparse

from playwright.sync_api import sync_playwright

DIST = Path(sys.argv[1]).resolve()
OUT = Path(sys.argv[2])
OUT.mkdir(parents=True, exist_ok=True)
ROOT = Path(__file__).resolve().parents[3]
LOGO = "data:image/svg+xml;base64," + base64.b64encode(
    (ROOT / "assets/brand/app-icon-small.svg").read_bytes()
).decode()

FIXTURE = """
const {theme, language, narrow, install, logo} = config;
const appearance = Object.fromEntries(Object.entries({
    theme, language, ui_scale:narrow?'150':'100', font_size:narrow?'16':'14'
}).map(([k,value]) => [k,{value,options:[value]}]));
const apps = [{ id:'fixture/both', name:'Fixture Both', source:'remote',
    description:'固定样本', description_en:'Fixture', platforms:['android','ios'] }];
const anonymous = { status:'anonymous', client_id:'', generation:1, attempt:0, flow:'idle',
    user:null, user_code:null, verification_uri:null, retry_ms:null, failures:0 };
let row = anonymous;
window.project = changes => {
    row = {...anonymous, ...changes};
    if (row.user) row.user.avatar_url = logo;
    dispatchEvent(new Event('yezi://account-changed'));
};
window.unexpected = [];
window.__TAURI_INTERNALS__ = {
  async invoke(name,args) {
    switch (name) {
      case 'get_startup_snapshot': return {apps, generation:1, appearance, capabilities:{
          platform:'android', device:true, apk_download:true, query:install, uninstall:install,
          install:install?'source':'unsupported', system_theme:true, system_proxy:true, documents:true,
          copy_verification:true, open_verification:true
      }};
      case 'device_info': return {system_version:'16', abis:['x86_64']};
      case 'apk_downloads': return {revision:1, tasks:[]};
      case 'apk_installs': return {enabled:true, revision:1, installed:[], installs:[]};
      case 'favorite_apps': return apps;
      case 'browse_home': return {featured:apps, recent:[], fallback:false};
      case 'browse_detail': return {app_id:args.appId, release_repo:args.appId, status:'available',
          cached_at:1, version:'v1', changelog:'Fixture', has_apk:false};
      case 'recent_views': return [];
      case 'confirmed_icons': case 'app_actions': return args.appIds.map(() => null);
      case 'similar_apps': return {target_id:args.appId, items:[]};
      case 'readme_page': return {app_id:args.appId, owner:'', repo:'', host:'github.com', variants:[], kept:[], failure:null, unchecked:false, unsupported:false};
      case 'network_settings': return {generation:'1',proxy:'direct',active_mirror:'direct',quotas:[]};
      case 'catalog_sources': return {revision:1, sources:[]};
      case 'apply_theme':
      case 'settings_anchor':
      case 'refresh_catalog':
      case 'catalog_icon': return null;
      case 'mobile_account':
        if (args.request.action === 'start') row = {...anonymous, attempt:row.attempt+1,
          flow:'waiting',user_code:'XXXX-XXXX',verification_uri:'https://github.com/login/device',retry_ms:60000};
        if (args.request.action === 'cancel') row = {...row, flow:'idle', user_code:null,
          verification_uri:null, retry_ms:null};
        return row;
      case 'account_action': return false;
      default: unexpected.push(name); throw Error(name);
    }
  }
};
history.replaceState({tab:'mine'},'');
"""


def serve(route):
    url = urlparse(route.request.url)
    path = (DIST / (url.path.lstrip("/") or "index.html")).resolve()
    if url.hostname == "mobile.test" and path.is_relative_to(DIST) and path.is_file():
        return route.fulfill(path=path)
    route.abort()


def run(browser, language, theme, narrow, install):
    size = dict(width=320, height=568) if narrow else dict(width=390, height=844)
    page = browser.new_page(viewport=size, is_mobile=True, has_touch=True, locale=language, color_scheme=theme)
    page.set_default_timeout(4500)
    errors = []
    page.on("pageerror", lambda error: errors.append(error))
    page.route("**/*", serve)
    config = dict(theme=theme, language=language, narrow=narrow, install=install, logo=LOGO)
    page.add_init_script("const config = " + json.dumps(config) + ";\n" + FIXTURE)
    page.goto("https://mobile.test/")
    page.locator(f"html[lang='{language}'] main:visible .account-entry").wait_for()
    prefix = language[:2] + "-" + theme

    def hit(selector):
        page.locator(selector + ":visible").tap()

    def capture(name):
        page.wait_for_timeout(240)
        bad = page.evaluate("""() => [...document.querySelectorAll(
            'main,nav,.modal-body,.account-entry,.account-name,.account-code,.account-uri,.account-panel,button,input'
          )].filter(el => {
            const r = el.getBoundingClientRect();
            if (!r.width) return false;
            if (el.matches('input,button') && (r.height < 43.9 || r.width < 43.9)) return true;
            if (el.matches('.account-code') && !/^X{4}-X{4}$/.test(el.textContent)) return true;
            return r.x < -1 || r.right > innerWidth + 1 || (!el.matches('input') && el.scrollWidth > el.clientWidth + 1);
          }).map(el => [el.className,el.scrollWidth,el.clientWidth])""")
        assert not bad and not errors and not page.evaluate("unexpected"), (prefix, name, bad, errors)
        page.screenshot(path=OUT / f"{prefix}-{name}.png", animations="disabled")

    capture("me")
    hit("main .app-card")
    hit("main .account-entry")
    capture("project")
    hit(".account-custom")
    page.locator(".account-client").focus()
    page.locator(".account-client").fill("FixtureClient")
    capture("client")
    hit(".account-start")
    page.locator(".account-code").wait_for()
    capture("waiting")
    hit(".account-open")
    page.locator(".account-uri").scroll_into_view_if_needed()
    capture("browser")
    page.evaluate("project({flow:'expired'})")
    capture("expired")
    hit(".account-cancel")
    page.locator(".account-panel").wait_for(state="hidden")
    capture("return")
    page.go_back()
    page.locator("main:visible .download-link").last.tap()
    user = dict(login="fixture-user-with-a-long-name-for-layout", has_list_scope=False,
                has_org_scope=False, is_expired=False)
    hit("main .account-entry")
    hit(".account-start")
    page.locator(".account-code").wait_for()
    page.evaluate("user => project({generation:2,status:'signed_in',flow:'authorized',attempt:2,user})", user)
    page.locator(".account-panel").wait_for(state="hidden")
    page.locator("#settings-account img").wait_for()
    page.locator(".toast").wait_for()
    hit("main .account-entry")
    logout = page.locator(".account-logout")
    logout.scroll_into_view_if_needed()
    assert not page.locator(".toast").count()
    assert logout.evaluate("""el => {
      const r = el.getBoundingClientRect();
      return [r.top + 2, r.top + r.height / 2, r.bottom - 2].every(y =>
        el.contains(document.elementFromPoint(r.left + r.width / 2, y)));
    }""")
    capture("immediate-exit")
    hit(".account-cancel")
    page.locator(".account-panel").wait_for(state="hidden")
    page.locator("#settings-account").scroll_into_view_if_needed()
    capture("settings")
    hit("main .account-entry")
    capture("scope")
    page.locator(".account-logout").scroll_into_view_if_needed()
    capture("signout")
    page.evaluate("user => project({generation:2,status:'offline',user})", user)
    capture("offline")
    page.evaluate("project({generation:3,status:'unavailable'})")
    capture("storage")
    page.evaluate("""() => {
      project({});
      history.replaceState({tab:'mine',overlay:'account',purpose:'comment'},'');
      dispatchEvent(new PopStateEvent('popstate'));
    }""")
    capture("comment")
    page.close()
    print(prefix, size, "install" if install else "browse", "14 PNG")


with sync_playwright() as playwright:
    chromium = playwright.chromium.launch()
    print("Chromium", chromium.version)
    run(chromium, "zh-CN", "light", False, True)
    run(chromium, "en-US", "dark", False, False)
    run(chromium, "zh-CN", "dark", True, False)
    run(chromium, "en-US", "light", True, True)
    chromium.close()
