"""Generate offline Release rows for the disposable Yezi03 debug overlay."""
import json


def fixture(app, title, names):
    owner, repo = app.split("/")
    tag = "v0.4-fixture"
    record = dict(repo=app, id="R_fixture_" + repo, status="available",
                  date="2026-12-31", asset_ids={})
    files = []
    for index, name in enumerate(names, 101):
        record["asset_ids"][name] = str(index)
        if name.endswith((".aab", ".apks", ".sha256")):
            continue
        files.append(dict(
            upstream_id=str(index), name=name, size_bytes=48000000, sha256="a" * 64,
            download_url=f"https://github.com/{app}/releases/download/{tag}/{name}",
            kind="apk", os="android", arch="arm64-v8a", recommended=True,
        ))
    print(f"""INSERT INTO app_details
    (app_id, name, owner, repo, latest_version, cached_at, release_json, releases_json)
    VALUES ('{app}', '{title}', '{owner}', '{repo}', '{tag}', strftime('%s','now'),
            '{json.dumps(record)}', '{json.dumps(files)}')
    ON CONFLICT(app_id) DO UPDATE SET latest_version=excluded.latest_version,
       cached_at=excluded.cached_at, release_json=excluded.release_json,
       releases_json=excluded.releases_json WHERE latest_version='v0.0.0-fixture';""")


print("BEGIN;")
fixture("localsend/localsend", "LocalSend", [
    "LocalSend-arm64-v8a.apk", "LocalSend-armeabi-v7a.apk", "LocalSend-x86_64.apk",
    "LocalSend-universal.apk", "LocalSend-x86_64.apk.sha256",
])
fixture("rustdesk/rustdesk", "RustDesk", [
    "RustDesk-foss-x86_64.apk", "RustDesk-play-x86_64.apk", "RustDesk-debug.apk",
])
fixture("predidit/kazumi", "Kazumi", [
    "Kazumi.aab", "Kazumi.apks", "split_config.x86_64.apk", "Kazumi-Setup.exe",
])
fixture("mihonapp/mihon", "Mihon", ["Mihon-release.apk"])
print("COMMIT;")
