use crate::Database;
use rusqlite::{limits::Limit, params};

#[test]
fn batch_lookups_and_prune_observe_entire_input_at_999_bind_limit() {
    let db = Database::open_in_memory().unwrap();
    db.conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 999);
    let ids: Vec<_> = (0..1201).map(|i| format!("o/r{i}")).collect();
    let urls: Vec<_> = ids
        .iter()
        .map(|id| format!("https://api.github.com/repos/{id}"))
        .collect();
    let keys: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, _)| ("O/Hub".to_owned(), i as u64 + 1))
        .collect();
    db.with_immediate_transaction(|| {
        for (i,id) in ids.iter().enumerate() {
            db.save_etag(&urls[i],"tag","{}",i as i64)?;
            db.exec_write("INSERT INTO launchpad_discussion_cache(discussion_repo, discussion_number,synced_at) VALUES ('o/hub',?1,1)",[i as i64+1])?;
            db.exec_write("INSERT INTO update_results(app_id,app_name,installed_version,latest_version,checked_at) VALUES (?1,'n','1','2',0)",[id])?;
        }
        db.exec_write("INSERT INTO launchpad_discussion_cache(discussion_repo,discussion_number,synced_at) VALUES('o/hub',2222,1)",[])?;
        Ok(())
    }).unwrap();
    assert_eq!(
        db.get_detail_etag_rows(&urls.iter().map(String::as_str).collect::<Vec<_>>())
            .unwrap()
            .len(),
        1201
    );
    let states = db.get_launchpad_discussion_states_batch(&keys).unwrap();
    assert_eq!(states.len(), 1201);
    assert!(!states.contains_key(&("o/hub".into(), 2222)));
    assert_eq!(db.prune_update_results_not_in(&[]).unwrap(), 0);
    assert_eq!(db.prune_update_results_not_in(&ids[1..]).unwrap(), 1);
    assert!(db.get_cached_update_version(&ids[0]).unwrap().is_none());
    for id in [&ids[1], &ids[400], &ids[1200]] {
        assert!(db.get_cached_update_version(id).unwrap().is_some());
    }
    assert_eq!(
        db.delete_repo_etags_for_ids(
            &ids[..1200]
                .iter()
                .map(|v| v.to_uppercase())
                .collect::<Vec<_>>()
        )
        .unwrap(),
        1200
    );
    assert!(db.has_etag_entry(&urls[1200]).unwrap());
}

#[test]
fn nested_dao_writes_reuse_outer_transaction_and_failed_followup_rolls_back() {
    let db = Database::open_in_memory().unwrap();
    db.set_skip_version("o/r", Some("1")).unwrap();
    db.conn.execute_batch("CREATE TRIGGER reject_clear BEFORE UPDATE OF skipped_version ON update_rules BEGIN SELECT RAISE(ABORT,'fail'); END").unwrap();
    assert!(db.set_frozen_status("o/r", true).is_err());
    let rule = db.get_rule("o/r").unwrap().unwrap();
    assert!(!rule.is_frozen);
    assert_eq!(rule.skipped_version.as_deref(), Some("1"));
    let result: rusqlite::Result<()> = db.with_immediate_transaction(|| {
        assert!(db.toggle_favorite("o/r", true)?);
        Err(rusqlite::Error::InvalidQuery)
    });
    assert!(result.is_err());
    assert!(db.get_favorite_entries().unwrap().is_empty());
}

#[test]
fn affinity_reads_one_snapshot_across_interleaved_commit() {
    use std::cell::RefCell;
    thread_local! {static WRITER:RefCell<Option<rusqlite::Connection>>=const{RefCell::new(None)};}
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("affinity.db");
    let mut db = Database::open(&path).unwrap();
    WRITER.with_borrow_mut(|slot| *slot = Some(rusqlite::Connection::open(&path).unwrap()));
    db.conn.trace(Some(|sql| {
        if sql.contains("FROM user_stars") {
            WRITER.with_borrow_mut(|slot| {
                if let Some(writer) = slot.take() {
                    writer
                        .execute(
                            "INSERT INTO user_favorites(app_id,favorited_at) VALUES (?1,5)",
                            params!["o/r"],
                        )
                        .unwrap();
                }
            });
        }
    }));
    assert!(db.load_raw_affinity_signals().unwrap().favorites.is_empty());
    db.conn.trace(None);
    assert!(WRITER.take().is_none());
    assert_eq!(db.load_raw_affinity_signals().unwrap().favorites.len(), 1);
}

#[test]
fn simultaneous_toggles_observe_each_others_committed_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("favorites.db");
    let first = Database::open(&path).unwrap();
    let second = Database::open(&path).unwrap();
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let barrier = &start;
        let a = s.spawn(move || {
            barrier.wait();
            first.toggle_favorite("o/r", true).unwrap()
        });
        let b = s.spawn(move || {
            barrier.wait();
            second.toggle_favorite("o/r", true).unwrap()
        });
        assert_ne!(a.join().unwrap(), b.join().unwrap());
    });
    assert!(Database::open(path)
        .unwrap()
        .get_favorite_entries()
        .unwrap()
        .is_empty());
}
