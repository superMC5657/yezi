//! 元素声明本次绘制使用的资源。GPUI 保留缓存区域的元素状态，移除元素时自动解除依赖。
use gpui::{App, EntityId, Window};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

#[derive(Clone, Eq, PartialEq, Hash)]
pub(crate) enum Resource {
    Task(String),
    Icon(String),
    IconUrl(String),
    Asset(String),
    DownloadList,
    UpdateCheck,
    Updates,
    Quotas,
}

impl Resource {
    fn element_id(&self) -> gpui::ElementId {
        match self {
            Self::Task(id) | Self::Icon(id) | Self::IconUrl(id) | Self::Asset(id) => {
                id.clone().into()
            }
            Self::DownloadList => "download-list".into(),
            Self::UpdateCheck => "update-check".into(),
            Self::Updates => "updates".into(),
            Self::Quotas => "quotas".into(),
        }
    }
}

type ReleaseHandler = Box<dyn Fn(&Resource)>;

#[derive(Default)]
struct Readers {
    views: RefCell<HashMap<Resource, HashMap<EntityId, usize>>>,
    on_release: Option<ReleaseHandler>,
}

#[derive(Default)]
pub(super) struct ViewDependencies(Rc<Readers>);

struct Registration {
    readers: Rc<Readers>,
    key: Resource,
    view: EntityId,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut readers = self.readers.views.borrow_mut();
        let views = readers.get_mut(&self.key).unwrap();
        let count = views.get_mut(&self.view).unwrap();
        *count -= 1;
        if *count == 0 {
            views.remove(&self.view);
        }
        if views.is_empty() {
            readers.remove(&self.key);
            drop(readers);
            if let Some(release) = &self.readers.on_release {
                release(&self.key);
            }
        }
    }
}

impl ViewDependencies {
    pub fn with_release(release: impl Fn(&Resource) + 'static) -> Self {
        Self(Rc::new(Readers {
            on_release: Some(Box::new(release)),
            ..Default::default()
        }))
    }

    pub fn is_tracked(&self, key: &Resource) -> bool {
        self.0.views.borrow().contains_key(key)
    }

    pub fn track(&self, key: Resource, window: &mut Window) {
        let view = window.current_view();
        let namespace = match key {
            Resource::Task(_) => "task",
            Resource::Icon(_) => "icon",
            Resource::IconUrl(_) => "icon-url",
            Resource::Asset(_) => "asset",
            _ => "resource",
        };
        window.with_element_namespace((namespace, view), |window| {
            window.with_global_id(key.element_id(), |id, window| {
                window.with_element_state(id, |prev: Option<Registration>, _| {
                    let state = prev
                        .filter(|r| r.view == view && Rc::ptr_eq(&r.readers, &self.0))
                        .unwrap_or_else(|| {
                            *self
                                .0
                                .views
                                .borrow_mut()
                                .entry(key.clone())
                                .or_default()
                                .entry(view)
                                .or_default() += 1;
                            Registration {
                                readers: self.0.clone(),
                                key,
                                view,
                            }
                        });
                    ((), state)
                });
            });
        });
    }

    pub fn notify<'a>(&self, changed: impl IntoIterator<Item = &'a Resource>, cx: &mut App) {
        let readers = self.0.views.borrow();
        let mut targets = HashSet::new();
        for key in changed {
            if let Some(views) = readers.get(key) {
                if matches!(key, Resource::Asset(_)) {
                    crate::frame_trace::count("observe.asset");
                }
                targets.extend(views.keys().copied());
            }
        }
        for view in targets {
            crate::frame_trace::count("notify.consumer");
            cx.notify(view);
        }
    }
}
