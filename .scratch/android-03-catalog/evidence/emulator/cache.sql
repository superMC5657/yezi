-- Fixed response for the empty, offline Yezi03 AVD debug sandbox only.
INSERT INTO app_details(app_id, name, owner, repo, latest_version, changelog,
                        cached_at, release_json, releases_json)
VALUES ('localsend/localsend', 'LocalSend', 'localsend', 'localsend',
        'v0.0.0-fixture', '固定说明 · 局域网文件传输', strftime('%s','now'),
        '{"repo":"localsend/localsend","status":"available","id":"R_fixture","date":"2026-03-01"}',
        '[{"name":"LocalSend.apk","kind":"apk","os":"android","arch":"universal","size_bytes":48000000,"download_url":"https://example.invalid/LocalSend.apk"}]');
SELECT app_id, latest_version, cached_at FROM app_details;
