//! Values supplied directly or by a changing source.
use std::rc::Rc;
use std::pin::Pin;
use std::cell::RefCell;

use crate::task::Task;

pub type Number = Value<f64>;

/// A fixed value or a value calculated from a changing source.
#[derive(Clone)]
pub struct Value<T> {
    value: T,
    source: Option<Box<dyn ValueSource<T>>>,
}
impl<T: Clone + PartialEq + 'static> Value<T> {
    pub fn shared(value: T) -> Value<T> {
        let changes = Task::pending();
        Value {
            value: value.clone(),
            source: Some(Box::new(SharedValue {
                state: Rc::new(RefCell::new((value, changes.clone()))), changes,
            })),
        }
    }

    /// Shared values update every observer. Setting a watched value replaces that handle's source.
    pub fn set(&mut self, value: T) {
        if !self.source.as_mut().is_some_and(|source| source.set(value.clone())) {
            self.source = None;
        }
        self.value = value;
    }

    /// `value` runs initially and after `listen` completes. `latest` is initially `None`.
    pub fn watch<
        S: Clone + 'static, U: 'static, L: AsyncFnMut(&mut S) -> U + Clone + 'static,
        F: FnMut(&S, Option<&U>) -> T + Clone + 'static,
    >(source: S, listen: L, value: F) -> Self {
        let mut source = WatchedValue {source, latest: None, listen, value};
        Value {value: source.value(), source: Some(Box::new(source))}
    }

    pub fn value(&mut self) -> T {
        if let Some(source) = &mut self.source {self.value = source.value();}
        self.value.clone()
    }

    pub async fn next(&mut self) -> T {
        match &mut self.source {
            Some(source) => source.next().await,
            None => std::future::pending().await,
        }
        self.value()
    }

    pub async fn changed(&mut self) -> T {
        let previous = self.value.clone();
        loop {
            let current = self.value();
            if current != previous {return current;}
            self.next().await;
        }
    }
}
impl<T> From<T> for Value<T> {
    fn from(value: T) -> Self {Value {value, source: None}}
}
impl<T: std::fmt::Debug> std::fmt::Debug for Value<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Value").field("value", &self.value).finish_non_exhaustive()
    }
}

trait ValueSource<T> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>>;
    fn value(&mut self) -> T;
    fn clone_box(&self) -> Box<dyn ValueSource<T>>;
    fn set(&mut self, _value: T) -> bool {false}
}

impl<
    T: 'static, S: Clone + 'static, U: 'static, L: AsyncFnMut(&mut S) -> U + Clone + 'static,
    F: FnMut(&S, Option<&U>) -> T + Clone + 'static,
> ValueSource<T> for WatchedValue<S, U, L, F> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin(async {self.latest = Some(Rc::new((self.listen)(&mut self.source).await));})
    }
    fn value(&mut self) -> T {(self.value)(&self.source, self.latest.as_deref())}
    fn clone_box(&self) -> Box<dyn ValueSource<T>> {Box::new(self.clone())}
}
impl<T> Clone for Box<dyn ValueSource<T>> {
    fn clone(&self) -> Self {self.as_ref().clone_box()}
}

struct WatchedValue<S, U, L, F> {
    source: S,
    latest: Option<Rc<U>>,
    listen: L,
    value: F,
}
impl<S: Clone, U, L: Clone, F: Clone> Clone for WatchedValue<S, U, L, F> {
    fn clone(&self) -> Self {
        WatchedValue {
            source: self.source.clone(), latest: self.latest.clone(),
            listen: self.listen.clone(), value: self.value.clone(),
        }
    }
}

#[derive(Clone)]
struct SharedValue<T> {
    state: Rc<RefCell<(T, Task<()>)>>,
    changes: Task<()>,
}
impl<T: Clone + 'static> ValueSource<T> for SharedValue<T> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin(async {self.changes.clone().await;})
    }
    fn value(&mut self) -> T {
        let state = self.state.borrow();
        self.changes = state.1.clone();
        state.0.clone()
    }
    fn clone_box(&self) -> Box<dyn ValueSource<T>> {Box::new(self.clone())}
    fn set(&mut self, value: T) -> bool {
        let changes = {
            let mut state = self.state.borrow_mut();
            state.0 = value;
            std::mem::replace(&mut state.1, Task::pending())
        };
        changes.finish(());
        true
    }
}
