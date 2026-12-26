#!/usr/bin/env python3
"""Measure the real React detail with Chromium; does not launch a native Tauri WebView."""
import argparse
import os
from pathlib import Path
import subprocess
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]


def check(browser, url, require_initial_visibility):
    page = browser.new_page(viewport={"width": 360, "height": 640}, permissions=["clipboard-read", "clipboard-write"])
    # Only load same-origin local fixture modules, no services or release downloads.
    page.route("**/*", lambda route: route.continue_() if
               urlsplit(route.request.url).netloc == urlsplit(url).netloc else route.abort())
    page.goto(url)
    trigger = page.get_by_role("button", name="Open fixture")
    trigger.focus()
    page.keyboard.press("Enter")
    dialog = page.get_by_role("dialog")
    alert = dialog.get_by_role("alert")
    alert.wait_for()
    expected = ("Missing dependencies: " + ", ".join(f"libfixture-{i}" for i in range(16))
                + " at /opt/fixture/" + "w" * 280)
    assert alert.inner_text().strip() == expected
    primary = dialog.locator(".install-action-buttons .btn-primary")
    primary.wait_for()
    dialog.evaluate("el => Promise.all(el.getAnimations().map(a => a.finished))")
    bounds = primary.bounding_box()
    body = dialog.locator(".modal-body")
    clip = body.bounding_box()
    assert bounds and clip
    assert clip["x"] <= bounds["x"] and bounds["x"] + bounds["width"] <= min(360, clip["x"] + clip["width"]) + .5
    initially_visible = clip["y"] <= bounds["y"] and bounds["y"] + bounds["height"] <= min(640, clip["y"] + clip["height"]) + .5
    assert primary.is_enabled()
    assert alert.evaluate("el => el.scrollWidth <= el.clientWidth + 1")
    readme = dialog.locator(".readme-markdown-body")
    logo = readme.locator('a[href="https://example.invalid/sponsor"] img')
    logo.wait_for()
    for element in (logo, readme.locator("b")):
        box, area = element.bounding_box(), readme.bounding_box()
        assert box and area
        assert abs(box["x"] + box["width"] / 2 - area["x"] - area["width"] / 2) < 1, (box, area)
    assert readme.locator("th").evaluate_all(
        "cells => cells.map(cell => getComputedStyle(cell).textAlign.replace(/^-webkit-/, ''))"
    ) == ["center", "left", "right", "left"]
    logo.evaluate("image => image.width = 350")
    assert readme.locator("table").first.evaluate("el => el.scrollWidth <= el.clientWidth + 1")
    assert readme.evaluate("el => el.scrollWidth <= el.clientWidth + 1")
    for _ in range(32):
        if alert.evaluate("el => el === document.activeElement"):
            break
        page.keyboard.press("Tab")
    assert alert.evaluate("el => el === document.activeElement")
    page.keyboard.press("Control+c")
    page.wait_for_function("text => navigator.clipboard.readText().then(value => value === text)", arg=expected)
    # Keyboard navigation inside the existing scrollable modal must still reach the action.
    for _ in range(32):
        if primary.evaluate("el => el === document.activeElement"):
            break
        page.keyboard.press("Tab")
    assert primary.evaluate("el => el === document.activeElement")
    visible = primary.bounding_box()
    assert visible and clip["y"] <= visible["y"] and visible["y"] + visible["height"] <= clip["y"] + clip["height"] + .5
    dialog.get_by_role("button", name="Contents").click()
    dialog.locator(".readme-outline button").last.click()
    page.wait_for_function("""() => {
        const body = document.querySelector('.modal-body').getBoundingClientRect();
        const guide = document.querySelector('.readme-markdown-body #guide').getBoundingClientRect();
        return guide.top >= body.top && guide.bottom <= body.bottom;
    }""")
    readme.locator(".readme-code-head button").click()
    page.wait_for_function("""async () => (await navigator.clipboard.readText()).trim() === 'const name = "fixture";'""")
    page.evaluate("document.documentElement.dataset.theme = 'dark'")
    page.wait_for_function("""() => {
        const shot = document.querySelector('img.readme-zoomable');
        return shot?.complete && shot.naturalWidth > 0 && !shot.srcset &&
            shot.currentSrc === 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==';
    }""")
    readme.locator("img.readme-zoomable").click()
    preview = page.locator(".readme-image-stage")
    preview.wait_for()
    preview.get_by_role("img").wait_for()
    page.get_by_role("button", name="Copy image").click()
    page.wait_for_function("async () => (await navigator.clipboard.read()).some(item => item.types.includes('image/png'))")
    page.get_by_role("button", name="Zoom in").click()
    assert preview.locator("img").evaluate("img => img.style.width") == "125%"
    page.keyboard.press("Escape")
    preview.wait_for(state="detached")
    assert dialog.is_visible()
    page.keyboard.press("Escape")
    dialog.wait_for(state="detached")
    assert trigger.evaluate("el => el === document.activeElement")
    print("360x640, 125% scale and largest font; primary bounds:", bounds,
          "initially fully visible:", initially_visible, "after Tab:", visible,
          "diagnostic copied:", len(expected), "characters; focus restored")
    if require_initial_visibility and not initially_visible:
        raise AssertionError("primary initially outside the visible modal body")
    page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--chromium", help="browser binary (or system-configured Playwright Chromium)")
    parser.add_argument("--require-initial-visibility", action="store_true",
                        help="also enforce the unresolved initial-visibility requirement")
    options = parser.parse_args()
    with subprocess.Popen(["node", "tests/narrow-detail/serve.mjs"], cwd=ROOT / "apps/tauri",
                          stdout=subprocess.PIPE, text=True, env={**os.environ, "NO_COLOR": "1"}) as server:
        try:
            for line in server.stdout:
                if line.startswith("FIXTURE_URL="):
                    url = line.strip().partition("=")[2]
                    break
            else:
                raise RuntimeError("local fixture did not start")
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(executable_path=options.chromium, chromium_sandbox=True)
                try:
                    check(browser, url, options.require_initial_visibility)
                finally:
                    browser.close()
        finally:
            server.terminate()


if __name__ == "__main__":
    main()
