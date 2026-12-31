//! User-owned catalog selection. Query and page state stay in this dialog.
use super::*;
use gpui_component::input::InputEvent;

pub(super) struct Catalog {
    pub current: String,
    pub picker: Option<Picker>,
    pub refocus: bool,
    pub result: Option<Receipt>,
}

pub(super) struct Picker {
    pub pinned: CatalogEntry,
    pub min: usize,
    pub max: usize,
    pub command: Command,
    pub input: Entity<InputState>,
    pub index: u32,
    pub selected: Vec<CatalogEntry>,
    pub page: Option<CatalogPage>,
    pub searching: bool,
    search: Option<gpui::Task<()>>,
}

impl Picker {
    pub(super) fn valid(&self) -> bool {
        (self.min..=self.max).contains(&(self.selected.len() + 1))
            && self.page.is_some()
            && !self.searching
    }

    pub(super) fn toggle(&mut self, row: &CatalogEntry) {
        if let Some(index) = self.selected.iter().position(|item| item.id == row.id) {
            self.selected.remove(index);
        } else if row.id != self.pinned.id && self.selected.len() + 1 < self.max {
            self.selected.push(row.clone());
        }
    }
}

impl PluginPanel {
    pub(crate) fn catalog(
        store: Entity<AppStore>,
        current: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut dialog = Self::build(store, cx);
        dialog.catalog = Some(Catalog {
            current,
            picker: None,
            refocus: false,
            result: None,
        });
        dialog.verify(cx);
        dialog
    }

    /// The dialog this controller draws. The page has none.
    pub(super) fn modal(&self) -> Option<OpenModal> {
        self.catalog
            .as_ref()
            .map(|c| OpenModal::CatalogPlugins(c.current.clone()))
            .or_else(|| self.setup.clone().map(OpenModal::PluginSetup))
    }

    pub(crate) fn in_catalog(&self) -> bool {
        self.catalog.is_some()
    }

    pub(super) fn manager(&self) -> bool {
        self.library.is_some()
    }

    pub(super) fn picker(&self) -> Option<&Picker> {
        self.catalog.as_ref()?.picker.as_ref()
    }

    pub(super) fn picker_mut(&mut self) -> Option<&mut Picker> {
        self.catalog.as_mut()?.picker.as_mut()
    }

    pub(super) fn choose_catalog(
        &mut self,
        id: String,
        plugin: &Installed,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Input::Selection { min, max, .. }) = &command.input else {
            return;
        };
        let Some(session) = &mut self.catalog else {
            return;
        };
        self.origin = Some((id.clone(), command.id.clone()));
        self.focus_on_return = true;
        window.focus(&self.focus, cx);
        if !plugin.needs_configuration.is_empty() {
            self.edit(id, window, cx);
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(Locale::current(cx), "plugins.catalog_search"))
        });
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) && matches!(this.page, Page::Picker) && !this.busy {
                this.search_catalog(0, true, cx);
            }
        })
        .detach();
        self.generation = Some((id, plugin.generation.clone()));
        session.picker = Some(Picker {
            min: usize::from(*min),
            max: usize::from(*max),
            command,
            pinned: CatalogEntry {
                id: session.current.clone(),
                name: session.current.clone(),
            },
            selected: vec![],
            input,
            index: 0,
            page: None,
            searching: false,
            search: None,
        });
        self.page = Page::Picker;
        self.search_catalog(0, false, cx);
    }

    pub(super) fn search_catalog(&mut self, index: u32, debounce: bool, cx: &mut Context<Self>) {
        self.epoch += 1;
        let epoch = self.epoch;
        self.error = None;
        let Some(picker) = self.picker_mut() else {
            return;
        };
        picker.searching = true;
        picker.index = index;
        picker.page = None;
        cx.notify();
        let Some(g) = YeziGlobal::try_global(cx) else {
            return;
        };
        let service = g.core.plugins.clone();
        let action = Action::Catalog {
            current: picker.pinned.id.clone(),
            query: picker.input.read(cx).value().to_string(),
            page: index,
        };
        picker.search = Some(spawn_core(
            cx,
            async move {
                if debounce {
                    tokio::time::sleep(std::time::Duration::from_millis(
                        crate::shell::SEARCH_DEBOUNCE_MS,
                    ))
                    .await;
                }
                service.dispatch(action).await
            },
            move |this, result, cx| {
                if this.epoch != epoch
                    || !matches!(this.page, Page::Picker)
                    || this.store.read(cx).navigation.top_modal() != this.modal().as_ref()
                {
                    return;
                }
                if let Some(picker) = this.picker_mut() {
                    picker.searching = false;
                }
                this.receive(result, None);
                cx.notify();
            },
        ));
    }

    pub(super) fn preview_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.picker().filter(|p| p.valid()) else {
            return;
        };
        let Some((id, _)) = &self.generation else {
            return;
        };
        let items = std::iter::once(&p.pinned)
            .chain(&p.selected)
            .map(|item| item.id.clone())
            .collect();
        self.submit(
            Action::Select {
                id: id.clone(),
                current: p.pinned.id.clone(),
                command: p.command.id.clone(),
                items,
                request: request_id(),
                locale: Locale::current(cx).as_str().into(),
            },
            cx,
        );
    }

    pub(super) fn edit_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.catalog.as_mut() {
            c.result = None;
            c.refocus = true;
        }
        self.cancel_request(cx);
        self.page = Page::Picker;
        self.error = None;
        self.copied = Default::default();
        let page = self.picker().map_or(0, |p| p.index);
        self.search_catalog(page, false, cx);
    }

    pub(crate) fn back_in_catalog(&mut self, escape: bool, cx: &mut Context<Self>) {
        match self.page {
            Page::List => self.shut(cx),
            Page::Editor(_) if !escape => self.leave(Exit::Back, cx),
            Page::Permission(_) if escape => self.edit_selection(cx),
            _ => self.reset(cx),
        }
    }
}

pub(super) struct Receipt {
    token: String,
    valid_ms: u64,
    pub rows: Vec<SelectionRow>,
    child: Option<Box<PublicApp>>,
    pending: bool,
    _expiry: Option<gpui::Task<()>>,
}

impl PluginPanel {
    pub(super) fn result(&self) -> Option<&Receipt> {
        self.catalog.as_ref()?.result.as_ref()
    }
    fn result_mut(&mut self) -> Option<&mut Receipt> {
        self.catalog.as_mut()?.result.as_mut()
    }

    pub(super) fn catalog_result(&mut self, result: CatalogResult) {
        let CatalogResult {
            receipt: token,
            valid_ms,
            output: value,
        } = result;
        let Page::Permission(prompt) = &self.page else {
            self.error = Some(Error::Protocol);
            self.page = Page::Picker;
            return;
        };
        let Ok(output) = serde_json::from_value(value) else {
            self.error = Some(Error::Protocol);
            self.page = Page::Picker;
            return;
        };
        if let Some(c) = self.catalog.as_mut() {
            c.result = Some(Receipt {
                token,
                valid_ms,
                rows: prompt.selection.clone(),
                child: None,
                pending: false,
                _expiry: None,
            });
            self.page = Page::Output(output);
        }
    }

    pub(super) fn arm_result_timer(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.request.clone() else {
            return;
        };
        let Some(r) = self.result_mut() else {
            return;
        };
        let duration = std::time::Duration::from_millis(r.valid_ms);
        let token = r.token.clone();
        r._expiry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |d, cx| {
                if d.request.as_ref() == Some(&request)
                    && matches!(d.page, Page::Output(_))
                    && d.result().is_some_and(|r| r.token == token)
                {
                    d.expire_catalog(Error::Expired, cx);
                }
            });
        }));
    }

    pub(super) fn child(&self) -> Option<&PublicApp> {
        self.result()?.child.as_deref()
    }

    pub(super) fn owns_child(&self, top: Option<&OpenModal>, cx: &Context<Self>) -> bool {
        matches!(top,Some(OpenModal::CatalogDetail{parent,request})
            if self.request.as_ref()==Some(request) && parent==&cx.weak_entity() && self.child().is_some())
    }

    pub(super) fn dismiss_child(&mut self, cx: &mut Context<Self>) {
        if let (Some(_), Some(request)) = (self.child(), self.request.clone()) {
            let parent = cx.weak_entity();
            self.store.update(cx, |s, cx| {
                s.close_modal(&OpenModal::CatalogDetail { parent, request }, cx);
            });
        }
        if let Some(r) = self.result_mut() {
            r.child = None;
        }
    }

    fn expire_catalog(&mut self, error: Error, cx: &mut Context<Self>) {
        self.dismiss_child(cx);
        self.cancel_request(cx);
        if let Some(c) = self.catalog.as_mut() {
            c.result = None;
            c.refocus = true;
        }
        self.page = Page::Picker;
        self.error = Some(error);
        cx.notify();
    }

    /// Keep the native parent mounted until the host validates the return.
    pub(super) fn inspect(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(request) = self.request.clone() else {
            return;
        };
        let Some(r) = self.result_mut() else { return };
        if r.pending || r.child.is_some() != index.is_none() {
            return;
        }
        let reference = match index {
            Some(i) => {
                let Some(row) = r.rows.get(i) else {
                    return;
                };
                Some(row.reference.clone())
            }
            None => None,
        };
        let action = Action::Inspect {
            request: request.clone(),
            receipt: r.token.clone(),
            reference,
        };
        let Some(g) = YeziGlobal::try_global(cx) else {
            return;
        };
        let service = g.core.plugins.clone();
        r.pending = true;
        let epoch = self.epoch;
        spawn_core(
            cx,
            async move { service.dispatch(action).await },
            move |d, res, cx| {
                if !d.result().is_some_and(|r| r.pending)
                    || d.epoch != epoch
                    || d.request.as_ref() != Some(&request)
                {
                    return;
                }
                let top = d.store.read(cx).navigation.top_modal();
                if index.is_some() && top != d.modal().as_ref()
                    || index.is_none() && !d.owns_child(top, cx)
                {
                    return;
                }
                if let Some(r) = d.result_mut() {
                    r.pending = false;
                }
                match (index, res) {
                    (Some(_), Ok(Reply::Detail(item))) => {
                        if let Some(r) = d.result_mut() {
                            r.child = Some(item);
                        }
                        let parent = cx.weak_entity();
                        d.store.update(cx, |s, cx| {
                            s.open_modal(OpenModal::CatalogDetail { request, parent }, cx)
                        });
                    }
                    (None, Ok(Reply::Done)) => d.dismiss_child(cx),
                    (_, Err(error)) => d.expire_catalog(error, cx),
                    _ => d.expire_catalog(Error::Protocol, cx),
                }
                cx.notify();
            },
        )
        .detach();
    }
}
