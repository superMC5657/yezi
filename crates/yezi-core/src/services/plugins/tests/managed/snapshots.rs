//! Host-side simulation only. No new events or query methods are exposed to plugins.
use super::*;
use crate::github::CatalogItem;
use std::time::Instant;
use tokio::sync::broadcast::Receiver;
use yezi_plugins::{CatalogResult, Policy};

async fn preview(rt: &CoreRuntime, id: &str, items: &[String], request: &str) -> Result<Prompt> {
    let Reply::Prompt(p) = rt
        .plugins
        .dispatch(Action::Select {
            id: id.into(),
            command: "group".into(),
            current: ID.into(),
            items: items.to_owned(),
            request: request.into(),
            locale: "en".into(),
        })
        .await?
    else {
        panic!()
    };
    Ok(*p)
}

async fn confirm(rt: &CoreRuntime, p: Prompt) -> CatalogResult {
    assert!(!p.granted);
    let Reply::Selection(result) = rt
        .plugins
        .dispatch(Action::Run {
            permit: p.permit,
            access: Access::Once,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    result
}

/// Model a native view's dirty flag. There is no listener in the plugin or Worker.
#[derive(Default)]
struct ActiveView {
    dirty: bool,
    refreshes: usize,
}

impl ActiveView {
    fn publish_changes(&mut self, rt: &CoreRuntime, feed: &mut Receiver<CoreEvent>, count: usize) {
        assert!(count < EventHub::DEFAULT_CAPACITY);
        for _ in 0..count {
            rt.events.emit(CoreEvent::CatalogSynced);
        }
        let mut events = 0;
        while let Ok(event) = feed.try_recv() {
            if matches!(event, CoreEvent::CatalogSynced) {
                events += 1;
                self.dirty = true;
            }
        }
        assert_eq!(events, count);
    }

    fn user_refresh(&mut self) -> bool {
        if !std::mem::take(&mut self.dirty) {
            return false;
        }
        self.refreshes += 1;
        true
    }
}

fn sample(count: usize) -> Vec<CatalogItem> {
    let mut rows = vec![sample_item(ID)];
    for i in 0..count {
        let mut row = sample_item(&format!("public/project-{i}"));
        row.name = format!(
            "Synthetic developer tool {i} for a large offline desktop application catalog sample"
        );
        if i % 100 == 0 {
            row.aliases.push("selected tools".into());
        }
        rows.push(row);
    }
    rows
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "use the pinned YEZI_TEST_BUN_EXE and an isolated database for the public catalog trial"]
async fn active_view_coalesces_changes_and_only_users_send_a_new_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let (rt, _, _) = inventory_fixture(dir.path(), dir.path(), "portable_zip");
    fixtures::provision_runtime(&rt);
    let pkg = dir.path().join("group.zip");
    write_package(
        &pkg,
        include_str!("../../../../../../../tests/fixtures/plugins/licenses-v2.json"),
        r#"
        let calls=0
        export default {commands:{group({input}){
            if (input.items.length!==4 || input.items.some(row=>Object.keys(row).sort().join()!=='license,name,ref')) throw Error()
            return {type:'text', content:JSON.stringify([++calls,input.items.filter(x=>x.license==='MIT').length])}
        }}}
        "#,
    );
    let Reply::Preview(pre) = rt
        .plugins
        .dispatch(Action::Preview { path: pkg })
        .await
        .unwrap()
    else {
        panic!()
    };
    println!("FIXTURE group.zip {}", pre.package.digest);
    rt.plugins
        .dispatch(Action::Install {
            token: pre.token,
            enable: true,
        })
        .await
        .unwrap();
    let policy = Policy::default();
    let mut rows = sample(4096);
    let bytes = rows[1..]
        .iter()
        .map(|row| {
            json!({"ref":"x".repeat(32),"name":row.name,"license":row.license})
                .to_string()
                .len()
        })
        .sum::<usize>();
    assert!(bytes > policy.input_bytes);
    selection::publish(&rt, rows.clone());
    let mut events = rt.events.subscribe();
    let mut view = ActiveView::default();
    view.publish_changes(&rt, &mut events, 128);
    assert_eq!(view.refreshes, 0);
    assert!(view.user_refresh());
    assert!(!view.user_refresh());
    assert!(rt.plugins.snapshot().runtime.pid.is_none());

    // User narrows the query in the native picker and selects across three pages.
    let started = Instant::now();
    let mut ids = vec![ID.to_owned()];
    let mut candidates = 0;
    let mut pages = 0;
    loop {
        let Reply::Catalog(page) = rt
            .plugins
            .dispatch(Action::Catalog {
                current: ID.into(),
                query: "selected tools".into(),
                page: pages,
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(page.items.len() <= policy.catalog_page_size);
        if ids.len() < 4 {
            ids.push(page.items[0].id.clone());
        }
        candidates += page.items.len();
        pages += 1;
        if !page.has_more {
            break;
        }
        assert!(pages < 100);
    }
    let elapsed = started.elapsed();
    assert_eq!(candidates, 41);
    assert_eq!(pages as usize, 41usize.div_ceil(policy.catalog_page_size));
    assert_eq!(ids.len(), 4);
    let mut too_many = ids.clone();
    too_many.push("public/project-4000".into());
    assert!(matches!(
        preview(&rt, &pre.id, &too_many, "all").await,
        Err(Error::Denied)
    ));
    let first = preview(&rt, &pre.id, &ids, "first").await.unwrap();
    assert!(rt.plugins.snapshot().runtime.pid.is_none());
    let first_ref = first.selection[0].reference.clone();
    let result = confirm(&rt, first).await;
    assert_eq!(result.output["content"], "[1,4]");
    let pid = rt.plugins.snapshot().runtime.pid.unwrap();

    // A burst while viewing the result only marks the view dirty.
    rows[0].license = "MPL-2.0".into();
    selection::publish(&rt, rows);
    view.publish_changes(&rt, &mut events, 256);
    assert_eq!(view.refreshes, 1);
    assert!(view.user_refresh());
    assert!(!view.user_refresh());
    assert_eq!(view.refreshes, 2);
    let inspect = Action::Inspect {
        request: "first".into(),
        receipt: result.receipt,
        reference: Some(first_ref.clone()),
    };
    assert!(matches!(
        rt.plugins.dispatch(inspect).await,
        Err(Error::Stale)
    ));
    // One explicit refresh, one new preview and one consent for the whole burst.
    let second = preview(&rt, &pre.id, &ids, "second").await.unwrap();
    assert_ne!(first_ref, second.selection[0].reference);
    assert_eq!(second.selection[0].values["license"], "MPL-2.0");
    let updated = confirm(&rt, second).await;
    assert_eq!(updated.output["content"], "[2,3]");
    assert_eq!(rt.plugins.snapshot().runtime.pid, Some(pid));
    rt.plugins
        .dispatch(Action::Cancel {
            request: "second".into(),
        })
        .await
        .unwrap();
    assert!(rt
        .plugins
        .dispatch(Action::Inspect {
            request: "second".into(),
            receipt: updated.receipt,
            reference: None
        })
        .await
        .is_err());
    println!("snapshot trial: {bytes} bytes before filtering, {pages} pages, {candidates} items, {} ms, 384 notifications, 2 user commands",elapsed.as_millis());
    assert!(rt.shutdown().await);
}
