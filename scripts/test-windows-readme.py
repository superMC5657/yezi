"""Run python scripts/test-windows-readme.py [gpui|tauri] on an idle Windows test desktop.

Requires Pillow, psutil, pywin32 and Playwright. Exercises the system clipboard.
Restoration is best effort for text and images, not file lists or application handles.
"""

import json
import os
import subprocess
import sys
import threading
import time
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory

import psutil
import win32clipboard as clipboard
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]


def fixture(folder):
    for i in range(133):
        im = Image.new("RGB", (640, 360), (i, 110, 255 - i))
        pen = ImageDraw.Draw(im)
        pen.rectangle((36, 33, 560, 317), fill=(220, 230, i))
        pen.text((60, 65), f"YeZi {i}", fill="black")
        im.save(folder / f"{i}.png")
    md = "# Native smoke\n\n[Gallery](#gallery)\n\n"
    for n in range(40):
        md += f"## Chapter {n}\n\n"
        md += ("Long README, scroll and select. 中文段落 :rocket: " * 4 + "\n\n") * 6
        md += "~~~rust\nlet value = 123;\n~~~\n\n"
    md += '## Gallery\n\n<picture><source media="(prefers-color-scheme: dark)" srcset="https://fixture.invalid/132.png"><img alt="shot0" src="https://fixture.invalid/0.png"></picture>\n\n'
    md += "".join(f"![shot{i}](https://fixture.invalid/{i}.png)\n\n" for i in range(1, 132))
    (folder / "README.md").write_text(md, encoding="utf-8", newline="\n")
    print(f"Fixture {len(md.encode())} bytes, 132 images, 40 chapters", flush=True)


def build(shell):
    target = (
        ["-p", "yezi-tauri", "--test", "native_readme"]
        if shell == "tauri"
        else ["-p", "yezi-gpui", "--bin", "yezi-gpui"]
    )
    cmd = ["cargo", "test", "--locked", "--no-run", "--message-format=json", *target]
    out = subprocess.run(cmd, check=False, cwd=ROOT, stdout=subprocess.PIPE, encoding="utf8")
    exe = None
    for line in out.stdout.splitlines():
        event = json.loads(line)
        if event.get("reason") == "compiler-message":
            print(event["message"]["rendered"])
        if event.get("executable") and event["profile"]["test"]:
            exe = event["executable"]
    out.check_returncode()
    assert exe, f"missing {shell} test binary"
    return exe


@contextmanager
def preserve_clipboard():
    # Restore only when the clipboard still contains the test image.
    clipboard.OpenClipboard()
    try:
        formats = [
            clipboard.CF_UNICODETEXT,
            clipboard.CF_DIB,
            clipboard.CF_DIBV5,
            *(
                clipboard.RegisterClipboardFormat(name)
                for name in ("PNG", "HTML Format", "Rich Text Format")
            ),
        ]
        saved = {
            fmt: clipboard.GetClipboardData(fmt)
            for fmt in formats
            if clipboard.IsClipboardFormatAvailable(fmt)
        }
        initial = clipboard.GetClipboardSequenceNumber()
    finally:
        clipboard.CloseClipboard()
    try:
        yield
    finally:
        if clipboard.GetClipboardSequenceNumber() != initial:
            from PIL import ImageGrab

            seq = clipboard.GetClipboardSequenceNumber()
            im = ImageGrab.grabclipboard()
            if (
                isinstance(im, Image.Image)
                and im.size == (640, 360)
                and im.convert("RGB").getpixel((0, 0)) == (9, 110, 246)
            ):
                clipboard.OpenClipboard()
                try:
                    if seq == clipboard.GetClipboardSequenceNumber():
                        clipboard.EmptyClipboard()
                        for fmt, data in saved.items():
                            clipboard.SetClipboardData(fmt, data)
                finally:
                    clipboard.CloseClipboard()


class Samples:
    def __init__(self, p):
        self.root = psutil.Process(p.pid)
        self.start = time.perf_counter()
        self.peak = 0
        self.latest = (0, 0, 0)
        threading.Thread(target=self.watch, daemon=True).start()

    def watch(self):
        try:
            while self.root.is_running():
                procs = [self.root, *self.root.children(recursive=True)]
                mem = []
                for p in procs:
                    try:
                        mem.append(p.memory_info())
                    except psutil.NoSuchProcess:
                        continue
                private = sum(m.private for m in mem) / 1048576
                self.peak = max(private, self.peak)
                self.latest = (len(mem), private, sum(m.rss for m in mem) / 1048576)
                time.sleep(0.08)
        except psutil.NoSuchProcess:
            pass

    def mark(self, name):
        n, private, rss = self.latest
        print(
            f"{time.perf_counter() - self.start:.2f}s {name}: n={n} private={private:.1f} MiB RSS={rss:.1f} MiB peak-private={self.peak:.1f} MiB",
            flush=True,
        )


def gpui(exe, env):
    with subprocess.Popen(
        [exe, "native_readme", "--ignored", "--nocapture", "--test-threads=1"],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        encoding="utf8",
        errors="replace",
    ) as p:
        sample = Samples(p)
        watchdog = threading.Timer(100, p.kill)
        watchdog.start()
        try:
            finished = False
            for line in p.stdout:
                if "PHASE " in line:
                    phase = line.split("PHASE ")[1].split(" ")[0]
                    sample.mark(phase)
                    finished |= phase == "idle"
                print(line.rstrip(), flush=True)
            assert p.wait() == 0 and finished
        finally:
            watchdog.cancel()
            if p.poll() is None:
                p.kill()


def tauri(exe, env):
    from urllib.parse import urlsplit

    from playwright.sync_api import sync_playwright

    flags = "--remote-debugging-port=0 --disable-backgrounding-occluded-windows --disable-renderer-backgrounding"
    with subprocess.Popen(
        ["node", "tests/narrow-detail/serve.mjs"],
        cwd=ROOT / "apps" / "tauri",
        stdout=subprocess.PIPE,
        text=True,
    ) as vite:
        try:
            url = next(line.strip().split("=")[1] for line in vite.stdout if line.startswith("FIXTURE_URL"))
            port = str(urlsplit(url).port)
            profile = Path(env["YEZI_README_FIXTURE"]) / "profile"
            with subprocess.Popen(
                [exe, "--ignored", "--nocapture"],
                env=dict(
                    env,
                    YEZI_FIXTURE_PORT=port,
                    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=flags,
                ),
            ) as p:
                sample = Samples(p)
                try:
                    for _ in range(200):
                        active = next(profile.rglob("DevToolsActivePort"), None)
                        if active or p.poll() is not None:
                            break
                        time.sleep(0.1)
                    assert active, "WebView2 failed to start"
                    debug = active.read_text().splitlines()[0]
                    with sync_playwright() as pw:
                        browser = pw.chromium.connect_over_cdp("http://127.0.0.1:" + debug)
                        context = browser.contexts[0]
                        page = context.pages[0]
                        cdp = context.new_cdp_session(page)
                        cdp.send("Emulation.setFocusEmulationEnabled", {"enabled": True})
                        page.set_default_timeout(10000)
                        errors = []
                        page.on("pageerror", lambda e: errors.append(str(e)[:200]))
                        page.on(
                            "console",
                            lambda msg: print("console", msg.text[:200]) if msg.type == "error" else None,
                        )
                        page.on(
                            "response",
                            lambda r: print("error", r.status, r.url[:120]) if r.status >= 400 else None,
                        )
                        print("WebView2", browser.version, page.url, flush=True)
                        try:
                            check_webview(page, sample, profile.parent)
                            assert not errors, errors
                        except Exception:
                            print(page.evaluate("document.body.innerText.slice(0,250)"))
                            raise
                        finally:
                            page.evaluate("void window.__TAURI_INTERNALS__.invoke('finish_smoke')")
                finally:
                    try:
                        p.wait(5)
                    except subprocess.TimeoutExpired:
                        p.kill()
        finally:
            vite.terminate()
    assert p.returncode == 0


def check_webview(page, sample, folder):
    trigger = page.get_by_text("Open fixture")
    trigger.wait_for()
    assert page.evaluate("!!window.__TAURI_INTERNALS__ && !window.__YEZI_DEMO_MOCK__")
    sample.mark("base")
    start = time.perf_counter()
    trigger.click()
    body = page.locator(".modal-body")
    images = page.locator(".readme-markdown-body img.readme-zoomable")
    page.wait_for_function("""() => { const imgs=document.querySelectorAll('img.readme-zoomable');
      return imgs.length===132 && [...imgs].every(el=>el.src.startsWith('data:image/png') && !el.hasAttribute('data-yezi-src')) }""")
    print(
        "ready_ms",
        round((time.perf_counter() - start) * 1000),
        "height",
        body.evaluate("el=>el.scrollHeight"),
    )
    sample.mark("loaded")
    assert body.evaluate("el=>el.scrollHeight>el.clientHeight && el.clientHeight<860")
    body.hover(position={"x": 30, "y": 310})
    page.evaluate(
        """() => { window.times=[]; const loop=()=>{ times.push(performance.now()); if(times.length<600) requestAnimationFrame(loop); }; loop(); }"""
    )
    for _ in range(64):
        page.mouse.wheel(0, 265)
        page.wait_for_timeout(16)
    y = body.evaluate("el=>el.scrollTop")
    intervals = page.evaluate("times.slice(1).map((v,i)=>v-times[i]).sort((a,b)=>a-b)")
    print(
        "wheel y",
        y,
        "rAF ms p50 p95 max",
        *[round(intervals[int((len(intervals) - 1) * i)], 1) for i in [0.5, 0.95, 1]],
    )
    assert y > 1000
    sample.mark("scrolled")
    for title, slug in [
        ("Chapter 38", "chapter-38"),
        ("Chapter 2", "chapter-2"),
        ("Gallery", "gallery"),
    ]:
        page.get_by_role("button", name="Contents").click()
        page.locator(".readme-outline").get_by_text(title, exact=True).click()
        page.wait_for_function(
            """slug=>{const b=document.querySelector('.modal-body').getBoundingClientRect();
            const h=document.getElementById(slug).getBoundingClientRect();return h.top>=b.top-1 && h.bottom<b.bottom;}""",
            arg=slug,
        )
        page.wait_for_timeout(400)
        print("jump", slug, body.evaluate("el=>el.scrollTop"))
    sample.mark("jumped")
    original_y = body.evaluate("el=>el.scrollTop")
    images.first.click()
    tools = page.locator(".readme-preview-tools")
    stage = page.locator(".readme-image-stage")
    stage.wait_for()
    print("gallery", tools.locator(":scope > span").inner_text(), flush=True)
    stage.hover()
    for _ in range(4):
        page.mouse.wheel(0, -100)
        page.wait_for_timeout(70)
    box = stage.bounding_box()
    x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
    page.mouse.move(x, y)
    page.mouse.down()
    page.mouse.move(x - 65, y - 45, steps=4)
    page.mouse.up()
    metrics = stage.evaluate("s=>[s.scrollLeft,s.scrollTop,s.scrollWidth/s.clientWidth]")
    print("zoom and pan", metrics)
    assert metrics[0] > 40 and metrics[1] > 25 and metrics[2] > 2
    sample.mark("zoomed")
    assert tools.locator(":scope > span").inner_text() == "1 / 132"
    buttons = tools.locator("button")
    for n in range(1, 275):
        buttons.nth(1).click()
        page.wait_for_function(
            """i=>{const im=document.querySelector('.readme-image-stage img');
          return im.alt==='shot'+i && im.complete && im.naturalWidth===640;}""",
            arg=n % 132,
        )
        if n % 66 == 0:
            sample.mark("cycling")
    buttons.first.click()
    assert stage.locator("img").get_attribute("alt") == "shot9"
    sample.mark("gallery")
    buttons.nth(5).click()
    tools.locator('.copy-icon[data-copied="true"]').wait_for()
    from PIL import ImageGrab

    im = ImageGrab.grabclipboard()
    with Image.open(folder / "9.png") as fixture_image:
        assert im.size == fixture_image.size and im.convert("RGB").tobytes() == fixture_image.tobytes()
    print("clipboard OK", im.size)
    page.keyboard.press("Escape")
    stage.wait_for(state="detached")
    assert abs(body.evaluate("el=>el.scrollTop") - original_y) < 30
    sample.mark("returned")
    images.first.click()
    stage.wait_for()
    for theme, color in [("dark", 132), ("light", 0)]:
        page.evaluate("t=>document.documentElement.dataset.theme=t", theme)
        page.wait_for_timeout(650)
        print("theme", theme, "scrollTop", body.evaluate("el=>el.scrollTop"))
        stage.wait_for(state="detached")
        assert abs(body.evaluate("el=>el.scrollTop") - original_y) < 30
        page.wait_for_function(
            """n=>{const im=document.querySelector('img.readme-zoomable'); if(!im?.naturalWidth)return false;
            const c=document.createElement('canvas').getContext('2d'); c.drawImage(im,0,0); return c.getImageData(0,0,1,1).data[0]===n;}""",
            arg=color,
        )
        sample.mark("theme")
    # Replacing the HTML while deep in the gallery must keep the same shot in view.
    shot = images.nth(65)
    for _ in range(4):
        shot.evaluate("el=>el.scrollIntoView({block:'center'})")
        page.wait_for_timeout(300)
    middle = shot.bounding_box()["y"]
    assert 0 < middle < 860
    for theme in ["dark", "light"] * 3:
        page.evaluate("t=>document.documentElement.dataset.theme=t", theme)
        page.wait_for_timeout(650)
        top = shot.bounding_box()["y"]
        print("mid", theme, "image y", top, "scrollTop", body.evaluate("el=>el.scrollTop"))
        assert abs(top - middle) < 30
        sample.mark("mid")
    page.keyboard.press("Escape")
    trigger.wait_for()
    page.wait_for_timeout(5000)
    sample.mark("idle")


if __name__ == "__main__":
    for name in sys.argv[1:] or ["gpui", "tauri"]:
        run = {"gpui": gpui, "tauri": tauri}[name]
        exe = build(name)
        with TemporaryDirectory(prefix="yezi-native-", ignore_cleanup_errors=True) as temp:
            fixture(Path(temp))
            with preserve_clipboard():
                run(exe, dict(os.environ, YEZI_README_FIXTURE=temp, YEZI_DATA_DIR=temp))
