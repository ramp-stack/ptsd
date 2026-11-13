use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

/// Runs work on a thread and shares one consumable result between its handles.
pub struct Task<T>(Arc<Mutex<TaskState<T>>>);
struct TaskState<T> {
    complete: bool,
    result: Option<T>,
    waiters: Vec<Weak<Waiter>>,
}
struct Waiter(Mutex<Option<Waker>>);
struct Worker<T>(Arc<Mutex<TaskState<T>>>);
struct Next<T> {
    state: Arc<Mutex<TaskState<T>>>,
    waiter: Arc<Waiter>,
    registered: bool,
}

impl<T: Send + 'static> Task<T> {
    pub fn spawn(work: impl FnOnce() -> T + Send + 'static) -> Self {
        let state = Arc::new(Mutex::new(TaskState {complete: false, result: None, waiters: Vec::new()}));
        let worker = Worker(state.clone());
        std::thread::spawn(move || {
            let mut worker = worker;
            worker.complete(Some(work()));
        });
        Self(state)
    }
}
impl<T> Task<T> {
    pub async fn next(&mut self) -> Option<T> {
        Next {state: self.0.clone(), waiter: Arc::new(Waiter(Mutex::new(None))), registered: false}.await
    }
}
impl<T> Clone for Task<T> {
    fn clone(&self) -> Self {Self(self.0.clone())}
}
impl<T> std::fmt::Debug for Task<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("Task")}
}

impl<T> Worker<T> {
    fn complete(&mut self, result: Option<T>) {
        let waiters = {
            let mut state = self.0.lock().unwrap();
            if state.complete {return;}
            state.complete = true;
            state.result = result;
            std::mem::take(&mut state.waiters)
        };
        for waiter in waiters.into_iter().filter_map(|waiter| waiter.upgrade()) {
            let waker = waiter.0.lock().unwrap().take();
            if let Some(waker) = waker {waker.wake();}
        }
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {self.complete(None);}
}

impl<T> Future for Next<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        let caller = cx.waker().clone();
        let mut state = this.state.lock().unwrap();
        if state.complete {return Poll::Ready(state.result.take());}
        let previous = this.waiter.0.lock().unwrap().replace(caller);
        if !this.registered {
            state.waiters.retain(|waiter| waiter.strong_count() > 0);
            state.waiters.push(Arc::downgrade(&this.waiter));
            this.registered = true;
        }
        drop(state);
        drop(previous);
        Poll::Pending
    }
}
