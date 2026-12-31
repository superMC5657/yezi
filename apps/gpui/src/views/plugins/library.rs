//! State the page adds to the shared controller: tabs, the opened plugin, downloads and the
//! package waiting for confirmation.
use super::*;
use crate::{stores::ViewType, views::ViewShell};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Filter {
    All,
    Readme,
    Changelog,
    Compare,
    Ai,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Confirm {
    Remove,
    Rollback,
}

/// A package the user has not trusted yet.
pub(super) struct Review {
    pub preview: Box<Preview>,
    /// The download it came from. The core lists it until the package is installed or withdrawn.
    pub request: Option<String>,
    pub committing: bool,
}

impl Review {
    pub(super) fn local(preview: Box<Preview>) -> Self {
        Self {
            preview,
            request: None,
            committing: false,
        }
    }
}

/// Downloads belong to the plugin and not to what is on screen.
pub(super) struct Download {
    pub request: String,
    pub digest: String,
    pub preview: Option<Box<Preview>>,
}

pub(super) struct Library {
    pub shelf: Shelf,
    pub filter: Filter,
    pub search: Entity<InputState>,
    /// The plugin whose detail page is open.
    pub detail: Option<String>,
    pub confirm: Option<Confirm>,
    pub purge: bool,
    pub back_focus: FocusHandle,
    pub review: Option<Review>,
    pub downloads: BTreeMap<String, Download>,
    /// Only this download may open its review without another click.
    pub awaited: Option<String>,
    failure: Option<(String, Error)>,
    /// The plugin that the last action was about. Empty for the page itself.
    target: String,
    list_scroll: f32,
    on_screen: bool,
}

impl Library {
    pub(super) fn begin(&mut self, action: &Action) {
        self.failure = None;
        self.target = match action {
            Action::Enable { id, .. }
            | Action::Configure { id, .. }
            | Action::ConfigureEndpoint { id, .. }
            | Action::Remove { id, .. }
            | Action::Rollback { id }
            | Action::Revoke { id }
            | Action::Options { id, .. }
            | Action::ProbeModels { id, .. } => id.clone(),
            Action::Bundled { name } => name.clone(),
            _ => String::new(),
        };
        if let (Action::Install { .. }, Some(review)) = (action, &mut self.review) {
            review.committing = true;
        }
    }

    pub(super) fn installed(&mut self) {
        if let Some(review) = self.review.take_if(|r| r.committing) {
            self.downloads.remove(&review.preview.package.manifest.id);
        }
    }
}

impl PluginPanel {
    pub(crate) fn page(
        store: Entity<AppStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t(Locale::current(cx), "plugins.market_search");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let back_focus = cx.focus_handle().tab_stop(true);
        let mut panel = Self::build(store, cx);
        panel.library = Some(Library {
            shelf: Shelf::Builtin,
            filter: Filter::All,
            search,
            detail: None,
            confirm: None,
            purge: false,
            back_focus,
            review: None,
            downloads: BTreeMap::new(),
            awaited: None,
            failure: None,
            target: String::new(),
            list_scroll: 0.,
            on_screen: false,
        });
        panel
    }

    pub(super) fn detail(&self) -> Option<&str> {
        self.library.as_ref()?.detail.as_deref()
    }

    fn on_screen(&self, cx: &App) -> bool {
        self.store.read(cx).current_view() == ViewType::Plugins
    }

    pub(super) fn sync_library(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let visible = self.on_screen(cx);
        let snapshot = store.plugins.clone();
        let reviewing = store
            .navigation
            .modal_stack
            .contains(&OpenModal::PluginReview(cx.weak_entity()));
        let Some(library) = &mut self.library else {
            return;
        };
        if !reviewing && library.review.as_ref().is_some_and(|r| !r.committing) {
            library.review = None;
            self.error = None;
        }
        let left = std::mem::replace(&mut library.on_screen, visible) && !visible;
        if !visible {
            self.settle();
            self.stop_reading(cx);
        }
        if left {
            self.flush(cx);
        }
        if let Some(s) = &snapshot {
            self.follow(s, cx);
        }
        if visible {
            cx.notify();
        }
    }

    /// Drops what the new snapshot made invalid.
    fn follow(&mut self, s: &Snapshot, cx: &mut Context<Self>) {
        if let Page::ConfirmRuntime(action) = &self.page {
            let r = &s.runtime;
            if matches!(r.state, RuntimeState::Preparing | RuntimeState::Unsupported)
                || (*action == Maintenance::Clean && r.disk == 0)
                || (*action == Maintenance::Repair && r.state == RuntimeState::Missing)
            {
                self.dismiss_confirmation(cx);
            }
        }
        if let Some((id, generation)) = &self.generation {
            let shown = s.plugins.get(id);
            let saving = shown.is_some() && self.saves.running();
            if !saving && shown.map(|p| &p.generation) != Some(generation) {
                self.stop_reading(cx);
                let same = matches!(&self.page, Page::Editor(e) if shown
                    .is_some_and(|p| !p.purge_pending && p.package.digest == e.digest));
                if !same {
                    self.page = Page::List;
                }
                self.generation = None;
                if let Some(library) = &mut self.library {
                    library.confirm = None;
                }
            }
        }
        let Some(library) = &mut self.library else {
            return;
        };
        if let Some(id) = &library.detail {
            let known = s.plugins.contains_key(id)
                || s.discovery.iter().any(|o| &o.package.manifest.id == id);
            let restorable = s.plugins.get(id).is_some_and(|p| p.previous.is_some())
                && !s.market.rollback.contains_key(id);
            if library.confirm == Some(Confirm::Rollback) && !restorable && !self.busy {
                library.confirm = None;
            }
            if !known {
                library.detail = None;
                self.page = Page::List;
            }
        }
    }

    /// Reading options or models only matters while the form is on screen.
    pub(super) fn stop_reading(&mut self, cx: &mut Context<Self>) {
        if matches!(self.page, Page::Editor(_)) && self.request.is_some() {
            self.cancel_request(cx);
        }
    }

    /// Called when the user moves on. A running download continues but no longer interrupts them.
    pub(super) fn settle(&mut self) {
        self.guide_setup = None;
        self.error = None;
        if matches!(self.page, Page::ConfirmRuntime(_) | Page::Tools) {
            self.page = Page::List;
        }
        if let Some(library) = &mut self.library {
            library.awaited = None;
            library.failure = None;
            library.target.clear();
            library.confirm = None;
            library.purge = false;
        }
    }

    pub(super) fn show_shelf(&mut self, shelf: Shelf, window: &mut Window, cx: &mut Context<Self>) {
        self.settle();
        if let Some(library) = &mut self.library {
            library.shelf = shelf;
            library
                .search
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(super) fn open_detail(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.settle();
        self.flush(cx);
        self.stop_reading(cx);
        let shell = ViewShell::try_global(cx);
        let top = shell.as_ref().map_or(0., |s| s.read(cx).current_scroll_y());
        let Some(library) = &mut self.library else {
            return;
        };
        if library.detail.is_none() {
            library.list_scroll = top;
            self.origin = Some((id.clone(), String::new()));
        }
        library.detail = Some(id);
        window.focus(&library.back_focus, cx);
        self.page = Page::List;
        self.generation = None;
        if let Some(shell) = shell {
            shell.update(cx, |shell, _| shell.set_scroll_y(0.));
        }
        cx.notify();
    }

    pub(super) fn close_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle();
        self.flush(cx);
        self.stop_reading(cx);
        self.page = Page::List;
        self.generation = None;
        let Some(library) = &mut self.library else {
            return;
        };
        library.detail = None;
        let top = library.list_scroll;
        window.focus(&self.command_focus, cx);
        if let Some(shell) = ViewShell::try_global(cx) {
            shell.update(cx, |shell, cx| shell.restore_scroll_y(top, cx));
        }
        cx.notify();
    }

    /// Fills the form of the opened plugin whenever its registration is new to this page.
    pub(super) fn follow_detail(
        &mut self,
        s: &Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(id) = self.detail().map(str::to_owned) else {
            return;
        };
        let current = s.plugins.get(&id).filter(|p| !p.purge_pending);
        let shown = matches!(&self.page, Page::Editor(e) if e.id == id)
            && (self.saves.running()
                || self.generation.as_ref().map(|(_, g)| g) == current.map(|p| &p.generation));
        match current {
            Some(p)
                if !shown
                    && matches!(&self.page, Page::Editor(e) if e.id == id && e.digest == p.package.digest) =>
            {
                self.renew(p, window, cx)
            }
            Some(_) if !shown => {
                let error = self.error;
                self.edit(id, window, cx);
                self.error = error;
            }
            None if matches!(self.page, Page::Editor(_)) => self.page = Page::List,
            _ => {}
        }
    }

    /// Keeps the confirmation dialog on the stack exactly while there is something to confirm.
    pub(super) fn sync_review(&mut self, cx: &mut Context<Self>) {
        let Some(library) = &mut self.library else {
            return;
        };
        let modal = OpenModal::PluginReview(cx.weak_entity());
        let store = self.store.read(cx);
        let open = store.navigation.modal_stack.contains(&modal);
        let idle = store.current_view() == ViewType::Plugins && !store.navigation.has_open_modal();
        match (library.review.is_some(), open) {
            (true, false) if idle => self.store.update(cx, |s, cx| s.open_modal(modal, cx)),
            (true, false) => library.review = None,
            (false, true) => self.store.update(cx, |s, cx| {
                s.close_modal(&modal, cx);
            }),
            _ => {}
        }
    }

    pub(super) fn dismiss_review(&mut self, cx: &mut Context<Self>) {
        let Some(library) = &mut self.library else {
            return;
        };
        if library.review.take_if(|r| !r.committing).is_some() {
            self.error = None;
            self.sync_review(cx);
            cx.notify();
        }
    }

    pub(super) fn refresh_market(&mut self, cx: &mut Context<Self>) {
        self.settle();
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let service = global.core.plugins.clone();
        spawn_core(
            cx,
            async move { service.dispatch(Action::RefreshMarket).await },
            |this, result, cx| {
                // The market status carries refresh outcomes. Only a refused job has none.
                if let (Err(Error::Busy), Some(library)) = (result, &mut this.library) {
                    library.failure = Some((String::new(), Error::Busy));
                    cx.notify();
                }
            },
        )
        .detach();
    }

    /// A finished download of exactly this version that can still be installed.
    pub(super) fn ready(&self, id: &str, digest: &str, s: &Snapshot) -> Option<&Download> {
        self.library
            .as_ref()?
            .downloads
            .get(id)
            .filter(|d| d.digest == digest && d.preview.is_some())
            .filter(|d| s.market.reviews.contains(&d.request))
    }

    pub(super) fn transferring(&self, id: &str, s: &Snapshot) -> bool {
        s.market.downloads.contains_key(id)
            || self
                .library
                .as_ref()
                .and_then(|l| l.downloads.get(id))
                .is_some_and(|d| d.preview.is_none())
    }

    pub(super) fn download(&mut self, id: String, digest: String, cx: &mut Context<Self>) {
        let Some(s) = self.store.read(cx).plugins.clone() else {
            return;
        };
        if self.busy || self.transferring(&id, &s) {
            return;
        }
        self.dismiss_confirmation(cx);
        self.error = None;
        let known = self.ready(&id, &digest, &s).and_then(|d| {
            Some(Review {
                preview: d.preview.clone()?,
                request: Some(d.request.clone()),
                committing: false,
            })
        });
        let Some(library) = &mut self.library else {
            return;
        };
        library.failure = None;
        library.target.clone_from(&id);
        if known.is_some() {
            library.review = known;
            self.enable_on_install = false;
            self.sync_review(cx);
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let service = global.core.plugins.clone();
        let request = request_id();
        library.awaited = Some(request.clone());
        library.downloads.insert(
            id.clone(),
            Download {
                request: request.clone(),
                digest: digest.clone(),
                preview: None,
            },
        );
        cx.notify();
        let action = Action::Download {
            id: id.clone(),
            digest,
            request: request.clone(),
        };
        spawn_core(
            cx,
            async move { service.dispatch(action).await },
            move |this, result, cx| this.downloaded(id, request, result, cx),
        )
        .detach();
    }

    pub(super) fn downloaded(
        &mut self,
        id: String,
        request: String,
        result: Result<Reply>,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = &mut self.library else {
            return;
        };
        let Some(download) = library
            .downloads
            .get_mut(&id)
            .filter(|d| d.request == request)
        else {
            return;
        };
        let awaited = library.awaited.take_if(|r| *r == request).is_some();
        match result {
            Ok(Reply::Preview(preview)) => {
                download.preview = Some(preview.clone());
                if awaited && !self.busy {
                    library.review = Some(Review {
                        preview,
                        request: Some(request),
                        committing: false,
                    });
                    self.enable_on_install = false;
                    self.sync_review(cx);
                }
            }
            other => {
                library.downloads.remove(&id);
                match other.err().unwrap_or(Error::Protocol) {
                    Error::Cancelled => {}
                    error => library.failure = Some((id, error)),
                }
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_download(&mut self, request: String, cx: &mut Context<Self>) {
        if let Some(library) = &mut self.library {
            library.awaited.take_if(|r| *r == request);
        }
        if let Some(global) = YeziGlobal::try_global(cx) {
            let service = global.core.plugins.clone();
            global.tokio.spawn(async move {
                let _ = service.dispatch(Action::Cancel { request }).await;
            });
        }
    }

    pub(super) fn release_downloads(&mut self, cx: &App) {
        let (Some(library), Some(global)) = (&mut self.library, YeziGlobal::try_global(cx)) else {
            return;
        };
        for (_, Download { request, .. }) in std::mem::take(&mut library.downloads) {
            let service = global.core.plugins.clone();
            global.tokio.spawn(async move {
                let _ = service.dispatch(Action::Cancel { request }).await;
            });
        }
    }

    /// The problem to show next to a plugin, or on the page when `id` is empty.
    pub(super) fn problem(&self, id: &str) -> Option<(Error, bool)> {
        let library = self.library.as_ref()?;
        if library.review.is_some() {
            return None;
        }
        if let Some((_, error)) = library.failure.as_ref().filter(|(at, _)| at == id) {
            return Some((*error, true));
        }
        self.error
            .filter(|_| library.target == id)
            .map(|error| (error, false))
    }
}
