"""Render both production bundles offline with Playwright. Pass DEMO_OUT_DIR and a screenshot directory."""
import json
import sys
from pathlib import Path
from urllib.parse import urlparse

from playwright.sync_api import expect, sync_playwright


MOBILE = Path(__file__).resolve().parents[1]
DEMO = Path(sys.argv[1])
OUTPUT = Path(sys.argv[2])
OUTPUT.mkdir(exist_ok=True, parents=True)


def serve(route):
    url = urlparse(route.request.url)
    base = {"mobile.test": MOBILE / "dist", "desktop.test": DEMO}.get(url.hostname)
    if base:
        path = (base / (url.path.lstrip("/") or "index.html")).resolve()
        if path.is_relative_to(base.resolve()) and path.is_file():
            return route.fulfill(path=path)
    route.abort()


def desktop(browser, theme):
    page = browser.new_page(viewport={"width": 1280, "height": 860}, locale="zh-CN")
    page.route("**/*", serve)
    page.goto(f"https://desktop.test/?theme={theme}&lang=zh")
    page.locator(".app-brand-badge").wait_for()
    page.get_by_text("最新", exact=True).first.click()
    page.locator(".app-card").first.wait_for()
    page.wait_for_timeout(600)
    page.screenshot(path=OUTPUT / f"tauri-{theme}.png", animations="disabled")
    page.close()


def mobile(browser):
    seed = json.loads((MOBILE.parents[1] / "assets/data/catalog.json").read_text("utf-8"))
    apps = [
        {**{k: row[k] for k in ("id", "name", "description")}, "source": "remote"}
        for row in seed if "android" in row.get("platforms", [])
    ][:12]
    page = browser.new_page(viewport={"width": 390, "height": 844}, is_mobile=True,
                            has_touch=True, locale="zh-CN", color_scheme="light")
    page.route("**/*", serve)
    errors = []
    page.on("pageerror", lambda error: errors.append(error))
    page.add_init_script("const apps = " + json.dumps(apps) + """
        let generation = 0;
        window.__TAURI_INTERNALS__ = {
          async invoke(name, args) {
            switch (name) {
              case 'get_startup_snapshot':
                if (location.search === '?error') throw Error('private_storage_unavailable');
                return { apps, generation: ++generation };
              case 'device_info':
                return location.search === '?unknown' ? null :
                  { system_version: '16', abis: ['arm64-v8a', 'armeabi-v7a'] };
              case 'refresh_catalog':
                if (args.reason === 'startup' || !navigator.onLine) throw Error('offline');
                if (args.reason === 'manual' || args.reason === 'reconnect') {
                  window.dispatchEvent(new Event('yezi://catalog-changed'));
                  return;
                }
            }
            throw Error('Unexpected command: ' + name);
          }
        };
    """)

    def capture(name):
        page.evaluate("() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)))")
        page.wait_for_function("""() => document.getAnimations().every(
          a => a.effect.getTiming().iterations === Infinity || a.playState === 'finished')""")
        assert page.evaluate("""() => document.documentElement.scrollWidth <= innerWidth &&
          Array.from(document.querySelectorAll('button,main')).every(el => {
            const r = el.getBoundingClientRect();
            return !r.width || (r.right <= innerWidth && r.bottom <= innerHeight &&
              r.x >= 0 && r.y >= 0 && (el.tagName !== 'BUTTON' || (r.width >= 44 && r.height >= 44)));
          })"""), name
        page.screenshot(path=OUTPUT / f"mobile-{name}.png", animations="disabled")

    page.goto("https://mobile.test/")
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    page.get_by_text("刷新失败", exact=False).wait_for()
    capture("light")
    page.get_by_role("button", name="重试").tap()
    expect(page.get_by_role("status")).to_contain_text("已同步")
    page.emulate_media(color_scheme="dark")
    capture("dark")
    page.get_by_role("listitem").last.scroll_into_view_if_needed()
    scroll = page.get_by_role("main").evaluate("el => el.scrollTop")
    page.get_by_role("button", name="设备", exact=True).tap()
    expect(page.get_by_text("arm64-v8a", exact=False)).to_be_visible()
    capture("device")
    page.get_by_role("button", name="设备信息说明").tap()
    expect(page.get_by_role("dialog")).to_be_visible()
    page.set_viewport_size({"width": 844, "height": 390})
    capture("overlay")
    page.go_back()
    expect(page.get_by_role("dialog")).to_have_count(0)
    expect(page.get_by_text("支持的 ABI")).to_be_visible()
    page.go_back()
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    assert page.get_by_role("main").evaluate("el => el.scrollTop") == scroll
    page.get_by_role("main").evaluate("el => el.scrollTop = 0")
    capture("landscape")
    page.set_viewport_size({"width": 320, "height": 568})
    page.goto("https://mobile.test/?unknown")
    page.get_by_role("button", name="设备", exact=True).tap()
    page.get_by_text("无法读取设备信息", exact=False).wait_for()
    capture("unknown")
    page.go_back()
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    page.goto("https://mobile.test/?error")
    page.get_by_text("无法打开本地目录", exact=False).wait_for()
    capture("failure")
    page.context.set_offline(True)
    page.goto("https://mobile.test/")
    page.get_by_text("当前离线", exact=False).wait_for()
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    capture("offline")
    page.get_by_role("button", name="数据来源").tap()
    expect(page.get_by_role("dialog")).to_be_visible()
    page.get_by_role("button", name="关闭").tap()
    expect(page.get_by_role("dialog")).to_have_count(0)
    expect(page.get_by_role("listitem")).to_have_count(len(apps))
    page.get_by_role("button", name="重试").tap()
    page.context.set_offline(False)
    expect(page.get_by_role("status")).to_contain_text("已同步")
    assert not errors, errors
    page.close()


with sync_playwright() as playwright:
    browser = playwright.chromium.launch()
    print("Chromium", browser.version)
    mobile(browser)
    desktop(browser, "light")
    desktop(browser, "dark")
    browser.close()
