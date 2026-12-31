//! Pass a new, absolute sandbox directory. The optional --fetch-detail enables network IO.
use std::{error::Error, path::PathBuf, sync::Arc};
use yezi_core::{
    event_stream::{BridgedEvent, CoreEventStream},
    events::CoreEvent,
    runtime::{AsyncRuntime, BootstrapOptions, CoreRuntime},
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().ok_or("expected a new sandbox directory")?);
    if !root.is_absolute() {
        return Err("sandbox path must be absolute".into());
    }
    std::fs::create_dir(&root)?;
    let executor = AsyncRuntime::new()?;
    let mut options = BootstrapOptions::new(executor.handle().clone());
    options.data_dir = Some(root.join("data"));
    options.cache_dir = Some(root.join("cache"));
    options.log_dir = Some(root.join("logs"));
    options.background_tasks = false;
    options.init_logger = false;
    let core = CoreRuntime::bootstrap(options)?;
    let result = executor.block_on(exercise(
        &core,
        args.next().is_some_and(|v| v == "--fetch-detail"),
    ));
    if !executor.block_on(core.shutdown()) {
        return Err("runtime did not drain".into());
    }
    result
}

async fn exercise(core: &Arc<CoreRuntime>, fetch: bool) -> Result<(), Box<dyn Error>> {
    let mut stream = CoreEventStream::new(core.clone());
    let snapshot = core.startup_snapshot(None).await?;
    let rows = core.catalog().search_apps("LocalSend", None, None).await?;
    let id = &rows.first().ok_or("missing seed")?.core.id;
    let cached = core
        .detail()
        .get_cached_app_details_batch(vec![id.clone()])
        .await?;
    let summary = cached
        .first()
        .and_then(Option::as_ref)
        .ok_or("missing local details")?;
    println!("startup {}: {}", snapshot.generation, summary.core.id);
    if !core.social().add_favorite(id)? || !core.social().get_favorites()?.contains(id) {
        return Err("favorite was not persisted".into());
    }
    match stream.next(|_| {}).await {
        Some(BridgedEvent::Event(frame)) if matches!(frame.event, CoreEvent::AffinityUpdated) => {}
        _ => return Err("missing favorite event".into()),
    }
    if fetch {
        let detail = core.detail().get_app_details(id, false).await?;
        println!("{}: {} assets", detail.core.id, detail.releases.len());
    }
    Ok(())
}
