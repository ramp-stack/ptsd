//! Values supplied directly or by a changing source.
use std::rc::Rc;
use std::pin::Pin;
use std::cell::RefCell;

use futures::channel::oneshot;

pub type Number = Watch<f64>;

/// A fixed value or a value calculated from a changing source.
#[derive(Clone)]
pub struct Watch<T> {
    value: T,
    source: Option<Box<dyn WatchSource<T>>>,
}
impl<T: Clone + PartialEq + 'static> Watch<T> {
    pub fn shared(value: T) -> Watch<T> {
        Watch {
            value: value.clone(),
            source: Some(Box::new(SharedWatch {
                state: Rc::new(RefCell::new((value, 0, Vec::new()))), revision: 0,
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

    pub fn new<
        S: Clone + 'static, L: AsyncFnMut(&mut S) + Clone + 'static,
        F: FnMut(&S) -> T + Clone + 'static,
    >(source: S, listen: L, snapshot: F) -> Self {
        let mut source = WatchedSource {source, listen, snapshot};
        Watch {value: source.value(), source: Some(Box::new(source))}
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
        while self.value() == previous {self.next().await;}
        self.value.clone()
    }
}
impl<T> From<T> for Watch<T> {
    fn from(value: T) -> Self {Watch {value, source: None}}
}
impl<T: std::fmt::Debug> std::fmt::Debug for Watch<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch").field("value", &self.value).finish_non_exhaustive()
    }
}

trait WatchSource<T> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>>;
    fn value(&mut self) -> T;
    fn clone_box(&self) -> Box<dyn WatchSource<T>>;
    fn set(&mut self, _value: T) -> bool {false}
}

impl<
    T: 'static, S: Clone + 'static, L: AsyncFnMut(&mut S) + Clone + 'static,
    F: FnMut(&S) -> T + Clone + 'static,
> WatchSource<T> for WatchedSource<S, L, F> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin((self.listen)(&mut self.source))
    }
    fn value(&mut self) -> T {(self.snapshot)(&self.source)}
    fn clone_box(&self) -> Box<dyn WatchSource<T>> {Box::new(self.clone())}
}
impl<T> Clone for Box<dyn WatchSource<T>> {
    fn clone(&self) -> Self {self.as_ref().clone_box()}
}

#[derive(Clone)]
struct WatchedSource<S, L, F> {
    source: S,
    listen: L,
    snapshot: F,
}

#[derive(Clone)]
struct SharedWatch<T> {
    state: Rc<RefCell<(T, u64, Vec<oneshot::Sender<()>>)>>,
    revision: u64,
}
impl<T: Clone + 'static> WatchSource<T> for SharedWatch<T> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin(async {
            let receiver = {
                let mut state = self.state.borrow_mut();
                if state.1 != self.revision {return;}
                state.2.retain(|sender| !sender.is_canceled());
                let (sender, receiver) = oneshot::channel();
                state.2.push(sender);
                receiver
            };
            let _ = receiver.await;
        })
    }
    fn value(&mut self) -> T {
        let state = self.state.borrow();
        self.revision = state.1;
        state.0.clone()
    }
    fn clone_box(&self) -> Box<dyn WatchSource<T>> {Box::new(self.clone())}
    fn set(&mut self, value: T) -> bool {
        let waiting = {
            let mut state = self.state.borrow_mut();
            state.0 = value;
            state.1 = state.1.wrapping_add(1);
            std::mem::take(&mut state.2)
        };
        for sender in waiting {let _ = sender.send(());}
        true
    }
}
