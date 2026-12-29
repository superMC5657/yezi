#!/usr/bin/env python3
"""Measure the Launchpad header in the local Tauri demo with Chromium."""
import argparse
from pathlib import Path
import subprocess

from playwright.sync_api import sync_playwright

TAURI = Path(__file__).resolve().parents[1] / "apps/tauri"
SERVE = """
import { createServer } from 'vite';
const server = await createServer({
  configFile: 'vite.demo.config.ts',
  server: { host: '127.0.0.1', port: 0, hmr: false },
  logLevel: 'error',
});
await server.listen();
console.log(server.resolvedUrls.local[0]);
"""


def check(browser, url, language, sidebar, scale, font):
    page = browser.new_page(viewport={"width": 1120, "height": 720})
    page.route("**/*", lambda r: r.continue_() if r.request.url.startswith(url) else r.abort())
    page.add_init_script(f"localStorage.setItem('yezi_sidebar_width', '{sidebar}')")
    page.goto(f"{url}?lang={language}&scale={scale}&font={font}")
    label = "Launchpad" if language == "en-US" else "广场"
    nav = page.locator(".sidebar")
    nav.get_by_text(label, exact=True).click()
    header = page.locator(".launchpad-view .page-header")
    header.locator(".count-badge").wait_for()
    page.evaluate("document.fonts.ready")
    assert abs(nav.bounding_box()["width"] - sidebar * scale / 100) < 1
    boxes = header.evaluate("""el => [
        el, ...el.querySelectorAll('.page-title > span, .search-box, button')
    ].map(node => node.getBoundingClientRect().toJSON())""")
    area, title, badge, search, refresh, submit = boxes
    for box in boxes[1:]:
        assert area["left"] - 1 <= box["left"] < box["right"] <= area["right"] + 1, boxes
    assert title["right"] <= badge["left"], boxes
    assert badge["right"] <= search["left"] or max(title["bottom"], badge["bottom"]) <= search["top"], boxes
    assert search["right"] <= refresh["left"] and refresh["right"] <= submit["left"], boxes
    if scale == 100:
        assert search["top"] < title["bottom"], boxes
    print(f"PASS {language} sidebar={sidebar} scale={scale}% font={font}")
    page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chromium", help="path to a Chromium browser")
    options = parser.parse_args()
    with subprocess.Popen(["node", "--input-type=module", "-e", SERVE], cwd=TAURI,
                          stdout=subprocess.PIPE, text=True) as server:
        try:
            url = server.stdout.readline().strip()
            if not url.startswith("http://127.0.0.1:"):
                raise RuntimeError("local demo did not start")
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(executable_path=options.chromium, chromium_sandbox=True)
                for language in ("en-US", "zh-CN"):
                    for sidebar, scale, font in [(220, 150, 14), (280, 150, 14), (280, 150, 16), (220, 100, 14)]:
                        check(browser, url, language, sidebar, scale, font)
                browser.close()
        finally:
            server.terminate()


if __name__ == "__main__":
    main()
