//! 仅在整页成功后发布探路游标。网络等待期间不持锁，同一列表以后启动的请求为准。
use super::{CursorKey, GqlError, ListGeneration, ListPage};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const MAX_STREAMS: usize = 128;
const MAX_CHECKPOINTS: usize = 8;
const MAX_PAGES: usize = 64;

#[derive(Clone)]
struct Checkpoint {
    offset: u64,
    cursor: String,
}

#[derive(Default)]
struct Stream {
    generation: Arc<()>,
    marks: VecDeque<Checkpoint>,
}

#[derive(Default)]
struct History {
    streams: VecDeque<(CursorKey, Stream)>,
    pages: VecDeque<(CursorKey, u32, ListPage)>,
}

#[derive(Default)]
pub(crate) struct ListCursors(Mutex<History>);

pub(super) struct Attempt {
    generation: Arc<()>,
    marks: VecDeque<Checkpoint>,
    pub offset: u64,
    pub after: Option<String>,
}

impl Attempt {
    pub fn advance(&mut self, count: u32, cursor: &str) {
        self.offset += u64::from(count);
        self.after = Some(cursor.to_owned());
        if self.marks.len() == MAX_CHECKPOINTS {
            self.marks.pop_front();
        }
        self.marks.push_back(Checkpoint {
            offset: self.offset,
            cursor: cursor.to_owned(),
        });
    }
}

impl ListCursors {
    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = History::default();
    }

    pub(super) fn begin(&self, key: &CursorKey, target: u64) -> Attempt {
        let mut history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let streams = &mut history.streams;
        let mut stream = streams
            .iter()
            .position(|(k, _)| k == key)
            .and_then(|i| streams.remove(i))
            .map(|(_, s)| s)
            .unwrap_or_default();
        if target == 0 {
            stream.marks.clear();
        }
        stream.generation = Arc::new(());
        let marks: VecDeque<_> = stream
            .marks
            .iter()
            .take_while(|m| m.offset <= target)
            .cloned()
            .collect();
        let last = marks.back();
        let attempt = Attempt {
            generation: stream.generation.clone(),
            offset: last.map_or(0, |m| m.offset),
            after: last.map(|m| m.cursor.clone()),
            marks,
        };
        if streams.len() == MAX_STREAMS {
            streams.pop_front();
        }
        streams.push_back((key.clone(), stream));
        attempt
    }

    pub(super) fn finish(
        &self,
        key: CursorKey,
        page: u32,
        attempt: Attempt,
        result: Result<ListPage, GqlError>,
    ) -> Result<ListPage, GqlError> {
        let mut history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !key.auth.is_current() {
            return Err(GqlError::Unauthorized);
        }
        let History { streams, pages } = &mut *history;
        let current = streams
            .iter_mut()
            .find(|(_, s)| Arc::ptr_eq(&s.generation, &attempt.generation));
        match result {
            Ok(mut fresh) => {
                let Some((_, stream)) = current else {
                    fresh.stale = true;
                    fresh.generation = Default::default();
                    return Ok(fresh);
                };
                fresh.generation = ListGeneration(Some(Arc::downgrade(&stream.generation)));
                stream.marks = attempt.marks;
                pages.retain(|(k, p, _)| k != &key || *p < page);
                if pages.len() == MAX_PAGES {
                    pages.pop_front();
                }
                // 回退页只用于展示，不授予写入权限。
                pages.push_back((
                    key,
                    page,
                    ListPage {
                        rows: fresh.rows.clone(),
                        has_more: fresh.has_more,
                        stale: true,
                        failure: None,
                        generation: Default::default(),
                    },
                ));
                Ok(fresh)
            }
            Err(
                err @ (GqlError::HttpStatus(404)
                | GqlError::Unauthorized
                | GqlError::InsufficientScopes
                | GqlError::Forbidden(_)),
            ) => {
                if let Some((_, stream)) = current {
                    stream.marks.clear();
                    pages.retain(|(k, _, _)| k != &key);
                }
                Err(err)
            }
            Err(err) => match pages.iter().find(|(k, p, _)| k == &key && *p == page) {
                Some((_, _, cached)) => Ok(ListPage {
                    failure: Some(err),
                    ..cached.clone()
                }),
                None => Err(err),
            },
        }
    }
}
