use super::http::{
    check_trends_text_url, decode_truncated_utf8, resolve_retry_after_delay_ms, send_direct_first,
    should_notify_trends_auth_expired, trends_auth_headers, TrendSend, TrendVia,
    DOFORCE_RETRY_DEFAULT_WAIT_MS,
};
use super::models::{TrendBoardId, TrendBoardResponse, TrendRepoItem};
use super::parse::{
    healthy_score, parse_compact_number, parse_doforce_json, parse_github_search_json,
    parse_trending_html, sort_healthy, sort_rising,
};
use super::service::{
    board_language, build_doforce_cache_key, build_trending_url, build_trends_cache_key,
    check_l2_freshness, decode_trend_l2_payload, encode_trend_l2_payload, trend_db_ttl_secs,
    trend_l2_effective_ttl_secs, trend_l2_jitter_secs, TrendCacheTarget,
    TREND_DB_PAYLOAD_MAX_BYTES,
};
use crate::test_support::{dead_addr, serve, Reply};
use std::time::Duration;
use yezi_model::FetchErrorKind;

fn direct_client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

fn proxy_client(proxy: &str) -> reqwest::Client {
    reqwest::Client::builder()
        .proxy(reqwest::Proxy::http(proxy).unwrap())
        .build()
        .unwrap()
}

async fn run_against(url: String, with_proxy: bool) -> (Option<u16>, String, TrendVia) {
    let proxy = serve(|_| Reply::ok("via-proxy")).await;
    let url = reqwest::Url::parse(&url).unwrap();
    let proxied = with_proxy.then(|| proxy_client(&proxy.base));
    let (outcome, via) = send_direct_first(
        &direct_client(),
        proxied.as_ref(),
        &url,
        Duration::from_secs(5),
        Duration::from_secs(5),
    )
    .await;
    match outcome {
        TrendSend::Resp(r) => {
            let s = r.status().as_u16();
            (Some(s), r.text(), via)
        }
        _ => (None, String::new(), via),
    }
}

async fn run(target_status: &'static str, with_proxy: bool) -> (Option<u16>, String, TrendVia) {
    let target = serve(move |_| Reply::status(target_status).body("direct")).await;
    run_against(format!("{}/repo", target.base), with_proxy).await
}

#[tokio::test]
async fn retries_via_proxy_on_5xx_when_proxy_active() {
    let (status, body, via) = run("502 Bad Gateway", true).await;
    assert_eq!(
        (status, body.as_str(), via),
        (Some(200), "via-proxy", TrendVia::Proxy)
    );
}

#[tokio::test]
async fn no_retry_on_success_or_429() {
    let (status, body, via) = run("200 OK", true).await;
    assert_eq!(
        (status, body.as_str(), via),
        (Some(200), "direct", TrendVia::Direct)
    );
    let (status, _, via) = run("429 Too Many Requests", true).await;
    assert_eq!((status, via), (Some(429), TrendVia::Direct));
}

#[tokio::test]
async fn no_retry_without_system_proxy() {
    let (status, _, via) = run("503 Service Unavailable", false).await;
    assert_eq!((status, via), (Some(503), TrendVia::Direct));
}

#[tokio::test]
async fn retries_via_proxy_on_transport_error() {
    let (status, body, via) = run_against(format!("http://{}/repo", dead_addr()), true).await;
    assert_eq!(
        (status, body.as_str(), via),
        (Some(200), "via-proxy", TrendVia::Proxy)
    );
}

#[test]
fn truncation_cut_inside_multibyte_char_returns_valid_prefix() {
    let full = "ab€cd".as_bytes();
    let cut = &full[..4];
    assert!(std::str::from_utf8(cut).is_err());
    assert_eq!(decode_truncated_utf8(cut.to_vec()), "ab");
}

#[test]
fn truncation_on_char_boundary_keeps_whole_text() {
    let full = "ab€cd";
    assert_eq!(decode_truncated_utf8(full.as_bytes()[..5].to_vec()), "ab€");
}

#[test]
fn auth_headers_only_for_github_api_host() {
    use reqwest::header::AUTHORIZATION;
    let api = trends_auth_headers("api.github.com", Some("tok123"));
    let v = api
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(v.contains("tok123"), "{}", v);
    assert!(api.get(reqwest::header::USER_AGENT).is_none());
    assert!(trends_auth_headers("API.GitHub.com", Some("t"))
        .get(AUTHORIZATION)
        .is_some());
    assert!(trends_auth_headers("api.github.com", None)
        .get(AUTHORIZATION)
        .is_none());
    let active_trend_host = crate::proxy::trend_host();
    for host in ["github.com", active_trend_host.as_str()] {
        assert!(
            trends_auth_headers(host, Some("tok123")).is_empty(),
            "{} must stay credential-free",
            host
        );
    }
}

#[test]
fn allowlist_accepts_trends_origins() {
    let active_doforce = &crate::config::get_project_config().trends.doforce_url;
    assert!(check_trends_text_url("https://github.com/trending?since=daily").is_ok());
    assert!(check_trends_text_url(active_doforce).is_ok());
    assert!(check_trends_text_url("https://api.github.com/search/repositories?q=x").is_ok());
}

#[test]
fn allowlist_rejects_non_https_unknown_and_spoofed_hosts() {
    assert!(check_trends_text_url("http://github.com/trending").is_err());
    assert!(check_trends_text_url("https://evil.example.com/x").is_err());
    assert!(check_trends_text_url("https://github.com.evil.example.com/").is_err());
    assert!(check_trends_text_url("https://apigithub.com/").is_err());
    assert!(check_trends_text_url("https://gittrend.io/api/trending").is_err());
    assert!(check_trends_text_url("not a url").is_err());
}

#[test]
fn trends_401_notifies_auth_expired_only_for_authed_github_api() {
    assert!(should_notify_trends_auth_expired(true, true, 401));
    assert!(!should_notify_trends_auth_expired(true, false, 401));
    assert!(!should_notify_trends_auth_expired(false, true, 401));
    assert!(!should_notify_trends_auth_expired(true, true, 403));
    assert!(!should_notify_trends_auth_expired(true, true, 429));
    assert!(!should_notify_trends_auth_expired(true, true, 200));
}

#[test]
fn parses_compact_numbers_and_trending_html() {
    assert_eq!(parse_compact_number("1,234"), Some(1234));
    assert_eq!(parse_compact_number("1.2k"), Some(1200));
    assert_eq!(parse_compact_number("2M"), Some(2_000_000));
    assert_eq!(parse_compact_number("56"), Some(56));
    assert_eq!(parse_compact_number("n/a"), None);

    assert!(parse_trending_html("").is_empty());
    let html = r#"
<div class="Box">
  <article class="Box-row">
    <a href="/sponsors/acme">Sponsor</a>
    <h2 class="h3 lh-condensed"><a href="/acme/atlas">atlas</a></h2>
    <p class="col-9 color-fg-muted my-1 pr-4">Atlas &amp; <b>maps</b> -&gt; desc</p>
    <div class="f6 color-fg-muted mt-2">
      <a href="/acme/atlas/stargazers">12,000</a>
      <a href="/acme/atlas/forks">400</a>
      <span>1,234 stars today</span>
    </div>
  </article>
  <article class="Box-row">
    <h2 class="h3 lh-condensed"><a href="/acme/beacon">beacon</a></h2>
    <div class="f6 color-fg-muted mt-2">
      <a href="/acme/beacon/stargazers">1,500</a>
      <span>1 star today</span>
    </div>
  </article>
  <article class="Box-row">
    <a href="/acme/comet/stargazers">1.2k</a>
    <h2 class="h3 lh-condensed"><a href="/acme/comet">comet</a></h2>
    <a href="/acme/comet/forks">60</a>
  </article>
  <article class="Box-row">
    <h2 class="h3 lh-condensed"><a href="/ACME/ATLAS">atlas dup</a></h2>
  </article>
</div>
"#;
    let parsed = parse_trending_html(html);
    assert_eq!(parsed.len(), 3);
    assert_eq!(parsed[0].id, "acme/atlas");
    assert_eq!(parsed[0].stars_gained, Some(1234));
    assert_eq!(parsed[0].stars, 12000);
    assert_eq!(parsed[0].forks, Some(400));
    assert_eq!(
        parsed[0].description.as_deref(),
        Some("Atlas & maps -> desc")
    );
    assert_eq!(parsed[1].stars_gained, Some(1));
    assert_eq!(parsed[1].forks, None);
    assert_eq!(parsed[2].id, "acme/comet");
    assert_eq!(parsed[2].stars_gained, None);
    assert_eq!(parsed[2].stars, 1200);
    assert_eq!(parsed[2].forks, Some(60));
    assert_eq!(parsed[2].description, None);
}

#[test]
fn parses_doforce_and_github_search_and_sorts_boards() {
    let doforce = r#"{
      "items": [
        { "repo": "/acme/atlas", "desc": "Atlas", "stars": 12000, "forks": 5000, "change": 300 },
        { "repo": "/acme/dune", "desc": "Dune", "stars": 9000, "forks": 100, "change": 2500 },
        { "repo": "/acme/str", "stars": 800, "forks": 30, "change": "1,234" },
        { "repo": "/acme/ghost", "stars": 50, "forks": 2 }
      ]
    }"#;
    let mut items = parse_doforce_json(doforce).unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[2].stars_gained, Some(1234));
    assert_eq!(items[3].stars_gained, None);

    sort_rising(&mut items);
    let rising_ids: Vec<&str> = items.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        rising_ids,
        vec!["acme/dune", "acme/str", "acme/atlas", "acme/ghost"]
    );

    assert_eq!(healthy_score(&items[0]), 2600);
    sort_healthy(&mut items);
    let healthy_ids: Vec<&str> = items.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        healthy_ids,
        vec!["acme/atlas", "acme/dune", "acme/str", "acme/ghost"]
    );

    let search_json = r#"{
      "items": [
        { "full_name": "acme/nova", "stargazers_count": 320, "forks_count": 12, "description": "fresh" }
      ]
    }"#;
    let search_items = parse_github_search_json(search_json).unwrap();
    assert_eq!(search_items.len(), 1);
    assert_eq!(search_items[0].stars_gained, None);
    assert_eq!(
        search_items[0].url.as_deref(),
        Some("https://github.com/acme/nova")
    );
}

#[test]
fn retry_after_parses_seconds_http_date_and_caps() {
    assert_eq!(
        yezi_net::executor::parse_retry_after_ms(Some("30")),
        Some(30_000)
    );
    assert_eq!(yezi_net::executor::parse_retry_after_ms(Some("0")), Some(0));
    assert_eq!(yezi_net::executor::parse_retry_after_ms(Some("nope")), None);
    assert_eq!(yezi_net::executor::parse_retry_after_ms(None), None);
    assert_eq!(
        resolve_retry_after_delay_ms(None),
        Some(DOFORCE_RETRY_DEFAULT_WAIT_MS)
    );
    assert_eq!(resolve_retry_after_delay_ms(Some("3600")), None);

    let future = (time::OffsetDateTime::now_utc() + time::Duration::seconds(20))
        .format(&time::format_description::well_known::Rfc2822)
        .unwrap();
    let ms = yezi_net::executor::parse_retry_after_ms(Some(&future)).unwrap();
    assert!(ms > 0 && ms <= 21_000);
}

#[test]
fn url_and_cache_key_helpers_and_l2_codec() {
    assert_eq!(
        build_trending_url(TrendBoardId::Weekly, Some("Python")),
        "https://github.com/trending/Python?since=weekly"
    );
    assert_eq!(
        build_trending_url(TrendBoardId::Daily, Some("all")),
        "https://github.com/trending?since=daily"
    );
    assert_eq!(
        build_trends_cache_key(TrendBoardId::Weekly, Some(" Python "), Some(" Media ")),
        "weekly|python|media"
    );
    assert_eq!(build_doforce_cache_key(Some(" CLI ")), "doforce||cli");
    assert_eq!(
        trend_db_ttl_secs(TrendCacheTarget::Board(TrendBoardId::Daily)),
        3600
    );
    assert_eq!(
        trend_db_ttl_secs(TrendCacheTarget::Board(TrendBoardId::Weekly)),
        12 * 3600
    );
    assert_eq!(trend_db_ttl_secs(TrendCacheTarget::Doforce), 12 * 3600);

    let j = trend_l2_jitter_secs("weekly|python|");
    assert!(j < 30);
    assert_eq!(
        trend_l2_effective_ttl_secs(12 * 3600, "weekly|python|"),
        12 * 3600 - j as i64
    );
    assert!(!check_l2_freshness(1000, 900, 3600, "weekly||", false));
    assert!(check_l2_freshness(1000, 90000, 3600, "weekly||", true));

    // 兼容历史 camelCase starsGained 与当前 snake_case stars_gained
    let legacy = r#"{"v":2,"items":[{"id":"Test/Repo","stars":100,"starsGained":12,"forks":10},{"id":"bad id"}]}"#;
    let decoded = decode_trend_l2_payload(legacy).unwrap();
    assert!(decoded.languages_missing);
    let decoded = decoded.repos;
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].id, "test/repo");
    assert_eq!(decoded[0].stars_gained, Some(12));

    let encoded = encode_trend_l2_payload(&decoded).unwrap();
    assert!(encoded.len() <= TREND_DB_PAYLOAD_MAX_BYTES);
    let roundtrip = decode_trend_l2_payload(&encoded).unwrap();
    assert_eq!(roundtrip.repos, decoded);

    // 超 32 KiB 跳过
    let huge: Vec<TrendRepoItem> = (0..1500)
        .map(|i| TrendRepoItem {
            id: format!("owner-{}/repository-name-{}", i, i),
            name: String::new(),
            owner: format!("owner-{}", i),
            repo: format!("repository-name-{}", i),
            stars: i as u64,
            stars_gained: None,
            forks: None,
            description: None,
            url: None,
            language: None,
        })
        .collect();
    assert!(encode_trend_l2_payload(&huge).is_none());
}

#[test]
fn trend_board_response_serializes_kebab_case_enums() {
    let board = TrendBoardId::Rising;
    let ok_json = serde_json::to_value(TrendBoardResponse::ok(board, vec![], true)).unwrap();
    assert_eq!(ok_json["growth_period"], "today");
    assert_eq!(ok_json["status"], "ok");
    assert_eq!(ok_json["stale"], true);
    assert!(ok_json.get("error_kind").is_none());

    let empty_json =
        serde_json::to_value(TrendBoardResponse::from_rows(board, Default::default())).unwrap();
    assert_eq!(empty_json["status"], "empty");

    let err_json = serde_json::to_value(TrendBoardResponse::error(
        board,
        FetchErrorKind::RateLimited,
    ))
    .unwrap();
    assert_eq!(err_json["status"], "error");
    assert_eq!(err_json["error_kind"], "rate-limited");
}

#[test]
fn board_languages_reach_the_query_or_the_row_and_reject_query_syntax() {
    assert_eq!(board_language(Some(" C++ ")).unwrap(), Some("C++"));
    assert_eq!(board_language(Some("ALL")).unwrap(), None);
    assert_eq!(board_language(None).unwrap(), None);
    for bad in ["go\" is:private", "a:b", "x%7Cy", &"a".repeat(41)] {
        assert!(board_language(Some(bad)).is_err(), "{bad}");
    }
    let html = r#"<article class="Box-row"><a href="/Acme/Atlas">a</a>
        <span itemprop="programmingLanguage">C#</span></article>"#;
    assert_eq!(parse_trending_html(html)[0].language.as_deref(), Some("C#"));
    let rows = parse_doforce_json(r#"[{"repo":"a/b","lang":"Rust"},{"repo":"a/c","lang":""}]"#);
    let rows = rows.unwrap();
    assert_eq!(rows[0].language.as_deref(), Some("Rust"));
    assert_eq!(rows[1].language, None);
    let stored = decode_trend_l2_payload(&encode_trend_l2_payload(&rows).unwrap()).unwrap();
    assert!(!stored.languages_missing);
    assert_eq!(stored.repos[0].language.as_deref(), Some("Rust"));
}

#[tokio::test]
async fn cached_boards_report_their_time_and_filter_one_document_by_language() {
    let host = crate::TestCatalogHost::test_with(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
    );
    let rows = parse_doforce_json(
        r#"[{"repo":"a/old","lang":"Rust","change":"3"},{"repo":"a/go","lang":"Go","change":"9"},
            {"repo":"a/new","lang":"rust","change":"7"}]"#,
    )
    .unwrap();
    let before = crate::now_secs();
    crate::CatalogHost::db(&host)
        .unwrap()
        .save_trend_board_cache(
            "doforce||",
            "doforce",
            &encode_trend_l2_payload(&rows).unwrap(),
        )
        .unwrap();
    let board = |language| super::get_trend_board(&host, "rising", language, None, false);
    let ids = |reply: &TrendBoardResponse| {
        let ids = reply.repos.iter().map(|repo| repo.id.clone());
        ids.collect::<Vec<_>>()
    };
    let all = board(None).await.unwrap();
    assert_eq!(ids(&all), ["a/go", "a/new", "a/old"]);
    assert!(all.cached_at.unwrap() >= before && !all.stale);
    assert_eq!(ids(&board(Some("RUST")).await.unwrap()), ["a/new", "a/old"]);
    let none = board(Some("Zig")).await.unwrap();
    assert_eq!(none.status, super::models::TrendBoardStatus::Empty);
    assert_eq!(none.cached_at, all.cached_at);
    assert!(board(Some("go\"")).await.is_err());
}

/// 上游一个语言也没给时，按语言筛选得到空榜，不为此每次重取。
#[tokio::test]
async fn a_document_without_languages_is_not_fetched_again_for_each_language() {
    let host = crate::TestCatalogHost::test_with(
        crate::db::Database::open_in_memory().unwrap(),
        crate::github::CatalogService::new_empty(),
    );
    let rows = parse_doforce_json(r#"[{"repo":"a/one","change":"3"}]"#).unwrap();
    let payload = encode_trend_l2_payload(&rows).unwrap();
    let at = crate::now_secs() - 100;
    {
        let db = crate::CatalogHost::db(&host).unwrap();
        db.save_trend_board_cache("doforce||", "doforce", &payload)
            .unwrap();
        db.exec_write("UPDATE trend_board_cache SET cached_at=?1", [at])
            .unwrap();
    }
    let reply = super::get_trend_board(&host, "rising", Some("Rust"), None, false);
    let reply = reply.await.unwrap();
    assert_eq!(reply.status, super::models::TrendBoardStatus::Empty);
    assert_eq!((reply.stale, reply.cached_at), (false, Some(at)));
}

#[test]
fn growth_covers_the_period_the_source_reports() {
    use super::models::GrowthPeriod::*;
    for (board, period) in [
        (TrendBoardId::Daily, Today),
        (TrendBoardId::Weekly, Week),
        (TrendBoardId::Monthly, Month),
        (TrendBoardId::Rising, Today),
        (TrendBoardId::Healthy, Today),
    ] {
        assert_eq!(board.growth_period(), period, "{board:?}");
    }
}

#[test]
fn parsers_normalize_ids_via_canonical_app_id() {
    let html = r#"<article class="Box-row"><a href="/Acme/Atlas">a</a></article>"#;
    let html_items = parse_trending_html(html);
    assert_eq!(html_items.len(), 1);
    assert_eq!(html_items[0].id, "acme/atlas");
    assert_eq!(html_items[0].name, "Acme/Atlas");

    let doforce =
        r#"{"items":[{"repo":"Foo/Bar","stars":10},{"repo":"codeberg:org/baz","stars":5}]}"#;
    let doforce_items = parse_doforce_json(doforce).unwrap();
    assert_eq!(doforce_items.len(), 1);
    assert_eq!(doforce_items[0].id, "foo/bar");
    assert_eq!(doforce_items[0].name, "Foo/Bar");

    let search = r#"{"items":[{"full_name":"Org/Nova","stargazers_count":20}]}"#;
    let search_items = parse_github_search_json(search).unwrap();
    assert_eq!(search_items.len(), 1);
    assert_eq!(search_items[0].id, "org/nova");
    assert_eq!(search_items[0].name, "Org/Nova");
}

#[tokio::test]
async fn shared_trend_result_retains_stale_status_and_business_failure() {
    use yezi_net::singleflight::Flights;
    let flights = Flights::default();
    let (a, b) = tokio::join!(
        flights.run("doforce", || async {
            tokio::task::yield_now().await;
            TrendBoardResponse::ok(TrendBoardId::Rising, vec![], true)
        }),
        flights.run("doforce", || async {
            panic!("a second loader must not run");
        }),
    );
    assert!(a.stale && b.stale);
    let next = flights
        .run("doforce", || async {
            TrendBoardResponse::error(TrendBoardId::Rising, FetchErrorKind::Unavailable)
        })
        .await;
    assert_eq!(next.error_kind, Some(FetchErrorKind::Unavailable));
}
