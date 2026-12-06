//! A small data cache in place of react-query: cached results show instantly, refetch when stale or invalidated.

use leptos::prelude::*;
use std::{any::Any, cell::{Cell, RefCell}, collections::HashMap, future::Future, rc::Rc};

const STALE_MS: f64 = 30_000.0;

struct Entry {
    data: Rc<dyn Any>,
    at: f64,
    /// Value of COUNTER when the fetch started; older than the family's last invalidation means stale.
    fetched: u64,
    ver: u64,
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Entry>> = RefCell::new(HashMap::new());
    static INVAL: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
    static COUNTER: Cell<u64> = const { Cell::new(1) };
    static EPOCH: Cell<u64> = const { Cell::new(0) };
    static TICK: Cell<Option<RwSignal<u64>>> = const { Cell::new(None) };
}

fn bump() -> u64 {
    COUNTER.with(|c| {
        c.set(c.get() + 1);
        c.get()
    })
}

/// Call once at the root of the app.
pub fn init() {
    TICK.with(|t| t.set(Some(RwSignal::new(0))));
}

fn tick() -> Option<RwSignal<u64>> {
    TICK.with(|t| t.get())
}

fn notify() {
    if let Some(t) = tick() {
        t.update(|n| *n += 1);
    }
}

/// Marks everything cached under these names as stale; mounted queries refetch.
pub fn invalidate(families: &[&str]) {
    let n = bump();
    INVAL.with(|i| {
        let mut i = i.borrow_mut();
        for f in families {
            i.insert((*f).to_string(), n);
        }
    });
    notify();
}

/// Marks everything stale without forgetting it; mounted queries refetch.
pub fn invalidate_all() {
    EPOCH.with(|e| e.set(bump()));
    notify();
}

/// Forgets everything (switching accounts).
pub fn clear() {
    CACHE.with(|c| c.borrow_mut().clear());
    EPOCH.with(|e| e.set(bump()));
    notify();
}

fn min_fresh(family: &str) -> u64 {
    let f = INVAL.with(|i| i.borrow().get(family).copied().unwrap_or(0));
    f.max(EPOCH.with(|e| e.get()))
}

/// Edits a cached value in place (used for live updates); mounted queries pick it up.
pub fn patch<T: 'static + Clone>(family: &str, key: &str, f: impl FnOnce(&mut T)) {
    let full = format!("{family}|{key}");
    let changed = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let Some(e) = c.get_mut(&full) else { return false };
        let Some(v) = e.data.downcast_ref::<T>() else { return false };
        let mut v = v.clone();
        f(&mut v);
        e.data = Rc::new(v);
        e.ver = bump();
        true
    });
    if changed {
        notify();
    }
}

pub struct Query<T: 'static + Send + Sync> {
    pub data: RwSignal<Option<T>>,
    pub loading: RwSignal<bool>,
    pub error: RwSignal<Option<String>>,
}

impl<T: Send + Sync + 'static> Clone for Query<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Send + Sync + 'static> Copy for Query<T> {}

impl<T: Clone + Send + Sync + 'static> Query<T> {
    pub fn get(&self) -> Option<T> {
        self.data.get()
    }
    pub fn get_untracked(&self) -> Option<T> {
        self.data.get_untracked()
    }
}

/// Fetches `fetch()` whenever `key()` changes (None = don't fetch) or the family is invalidated.
pub fn use_query<T, Fut>(family: &'static str, key: impl Fn() -> Option<String> + 'static, fetch: impl Fn() -> Fut + 'static) -> Query<T>
where
    T: Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<T, String>> + 'static,
{
    let data: RwSignal<Option<T>> = RwSignal::new(None);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(None);
    let shown: StoredValue<(String, u64)> = StoredValue::new((String::new(), 0));
    let run = StoredValue::new(0u64);
    let fetch = Rc::new(fetch);

    Effect::new(move |_| {
        let _ = tick().map(|t| t.get());
        let Some(k) = key() else {
            data.set(None);
            loading.set(false);
            shown.set_value((String::new(), 0));
            return;
        };
        let full = format!("{family}|{k}");
        let now = crate::util::now_ms();
        let (cached, fresh) = CACHE.with(|c| match c.borrow().get(&full) {
            Some(e) => (e.data.downcast_ref::<T>().cloned().map(|v| (v, e.ver)), e.fetched >= min_fresh(family) && now - e.at < STALE_MS),
            None => (None, false),
        });
        let (shown_key, shown_ver) = shown.get_value();
        match cached {
            Some((v, ver)) => {
                if shown_key != full || shown_ver != ver {
                    data.set(Some(v));
                    shown.set_value((full.clone(), ver));
                }
            }
            None => {
                if shown_key != full {
                    data.set(None);
                    shown.set_value((full.clone(), 0));
                }
            }
        }
        if fresh {
            loading.set(false);
            return;
        }
        let id = run.get_value() + 1;
        run.set_value(id);
        loading.set(true);
        let started = bump();
        let f = fetch.clone();
        leptos::task::spawn_local(async move {
            let res = f().await;
            if run.try_get_value() != Some(id) {
                return; // a newer fetch took over (or the component is gone)
            }
            match res {
                Ok(v) => {
                    let ver = bump();
                    CACHE.with(|c| {
                        c.borrow_mut().insert(full.clone(), Entry { data: Rc::new(v.clone()), at: crate::util::now_ms(), fetched: started, ver });
                    });
                    shown.set_value((full, ver));
                    error.set(None);
                    data.set(Some(v));
                }
                Err(e) => error.set(Some(e)),
            }
            loading.set(false);
        });
    });
    Query { data, loading, error }
}
