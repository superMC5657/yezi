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
