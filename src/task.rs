use std::future::{Future, Pending, poll_fn};
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Wake, Waker};

pub type LocalTask<T> = Task<T, Pin<Box<dyn Future<Output = T>>>>;

/// Shared work. `next` consumes its result; awaiting a clone retains it for other observers.
pub struct Task<T, F = Pending<T>> {
    state: Arc<Mutex<TaskState<T, F>>>,
    wake: Arc<TaskWake>,
    waiter: Arc<Waiter>,
}
impl<T> Task<T> {
    pub fn pending() -> Task<T> {
        Task {
            state: Arc::new(Mutex::new(TaskState {complete: false, result: None, future: None})),
            wake: Arc::new(TaskWake(Mutex::new(Vec::new()))),
            waiter: Arc::new(Waiter(Mutex::new(None))),
        }
    }

    pub fn defer(future: impl Future<Output = T> + 'static) -> LocalTask<T> {
        Task {
            state: Arc::new(Mutex::new(TaskState {
                complete: false, result: None,
                future: Some(Box::pin(future) as Pin<Box<dyn Future<Output = T>>>),
            })),
            wake: Arc::new(TaskWake(Mutex::new(Vec::new()))),
            waiter: Arc::new(Waiter(Mutex::new(None))),
        }
    }

    /// Removes one completed operation, retaining unfinished work across canceled waits.
    pub async fn select<F: Future<Output = T> + Unpin>(pending: &mut Vec<F>) -> Option<T> {
        poll_fn(|ctx| {
            if pending.is_empty() {return Poll::Ready(None);}
            for index in 0..pending.len() {
                if let Poll::Ready(result) = Pin::new(&mut pending[index]).poll(ctx) {
                    drop(pending.swap_remove(index));
                    return Poll::Ready(Some(result));
                }
            }
            Poll::Pending
        }).await
    }

    pub fn try_poll(future: impl Future<Output = T>) -> Option<T> {
        match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(result) => Some(result), Poll::Pending => None,
        }
    }
}
impl<T: Send + 'static> Task<T> {
    pub fn spawn(work: impl FnOnce() -> T + Send + 'static) -> Task<T> {
        let task = Task {
            state: Arc::new(Mutex::new(TaskState {complete: false, result: None, future: None})),
            wake: Arc::new(TaskWake(Mutex::new(Vec::new()))),
            waiter: Arc::new(Waiter(Mutex::new(None))),
        };
        let worker = Worker {state: task.state.clone(), wake: task.wake.clone()};
        std::thread::spawn(move || {
            let mut worker = worker;
            worker.complete(Some(work()));
        });
        task
    }
}
impl<T, F> Task<T, F> {
    pub fn same(&self, other: &Task<T, F>) -> bool {Arc::ptr_eq(&self.state, &other.state)}

    pub fn finish(&self, result: T) {
        let mut state = self.state.lock().unwrap();
        if state.complete {return;}
        state.result = Some(result);
        state.complete = true;
        state.future = None;
        drop(state);
        self.wake.wake_by_ref();
    }
}
impl<T, F: Future<Output = T> + Unpin> Task<T, F> {
    pub async fn next(&mut self) -> Option<T> {
        poll_fn(|ctx| self.drive(ctx).map(|()| self.state.lock().unwrap().result.take())).await
    }

    pub fn drive(&mut self, ctx: &mut Context<'_>) -> Poll<()> {
        *self.waiter.0.lock().unwrap() = Some(ctx.waker().clone());
        self.wake.register(&self.waiter);
        let mut state = self.state.lock().unwrap();
        if state.complete {return Poll::Ready(());}
        if let Some(future) = &mut state.future {
            let waker = Waker::from(self.wake.clone());
            if let Poll::Ready(result) = Pin::new(future).poll(&mut Context::from_waker(&waker)) {
                state.result = Some(result);
                state.complete = true;
                state.future = None;
                drop(state);
                self.wake.wake_by_ref();
                return Poll::Ready(());
            }
        }
        Poll::Pending
    }
}
impl<T: Clone, F: Future<Output = T> + Unpin> Future for Task<T, F> {
    type Output = Option<T>;
    fn poll(self: Pin<&mut Self>, ctx: &mut Context<'_>) -> Poll<Option<T>> {
        let task = self.get_mut();
        task.drive(ctx).map(|()| task.state.lock().unwrap().result.clone())
    }
}
impl<T, F> Clone for Task<T, F> {
    fn clone(&self) -> Task<T, F> {
        Task {
            state: self.state.clone(), wake: self.wake.clone(),
            waiter: Arc::new(Waiter(Mutex::new(None))),
        }
    }
}
impl<T, F> std::fmt::Debug for Task<T, F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("Task")}
}

struct TaskState<T, F> {
    complete: bool,
    result: Option<T>,
    future: Option<F>,
}
struct Waiter(Mutex<Option<Waker>>);
struct TaskWake(Mutex<Vec<Weak<Waiter>>>);
impl TaskWake {
    pub fn register(&self, waiter: &Arc<Waiter>) {
        let mut waiters = self.0.lock().unwrap();
        waiters.retain(|waiter| waiter.strong_count() > 0);
        let waiter = Arc::downgrade(waiter);
        if !waiters.iter().any(|current| current.ptr_eq(&waiter)) {waiters.push(waiter);}
    }
}
impl Wake for TaskWake {
    fn wake(self: Arc<TaskWake>) {self.wake_by_ref();}
    fn wake_by_ref(self: &Arc<TaskWake>) {
        let waiters = std::mem::take(&mut *self.0.lock().unwrap());
        for waiter in waiters.into_iter().filter_map(|waiter| waiter.upgrade()) {
            let waker = waiter.0.lock().unwrap().take();
            if let Some(waker) = waker {waker.wake();}
        }
    }
}
struct Worker<T> {
    state: Arc<Mutex<TaskState<T, Pending<T>>>>,
    wake: Arc<TaskWake>,
}
impl<T> Worker<T> {
    pub fn complete(&mut self, result: Option<T>) {
        let mut state = self.state.lock().unwrap();
        if state.complete {return;}
        state.result = result;
        state.complete = true;
        drop(state);
        self.wake.wake_by_ref();
    }
}
impl<T> Drop for Worker<T> {
    fn drop(&mut self) {self.complete(None);}
}
