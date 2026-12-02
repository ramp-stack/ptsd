//! Numeric values supplied directly or by a changing source.
use std::rc::Rc;
use std::pin::Pin;

/// A fixed number or a number calculated from a changing source.
#[derive(Clone)]
pub struct Number {
    value: f64,
    source: Option<Box<dyn NumberSource>>,
}
impl Number {
    /// `value` runs initially and after `listen` completes. `latest` is initially `None`.
    pub fn watch<
        S: Clone + 'static, U: 'static, L: AsyncFnMut(&mut S) -> U + Clone + 'static,
        F: FnMut(&S, Option<&U>) -> f64 + Clone + 'static,
    >(source: S, listen: L, value: F) -> Self {
        let mut source = WatchedNumber {source, latest: None, listen, value};
        Self {value: source.value(), source: Some(Box::new(source))}
    }

    pub fn value(&mut self) -> f64 {
        if let Some(source) = &mut self.source {self.value = source.value();}
        self.value
    }

    pub async fn next(&mut self) -> f64 {
        match &mut self.source {
            Some(source) => source.next().await,
            None => std::future::pending().await,
        }
        self.value()
    }

    pub async fn changed(&mut self) -> f64 {
        let previous = self.value;
        loop {
            let current = self.value();
            if current != previous {return current;}
            self.next().await;
        }
    }
}
impl From<f64> for Number {
    fn from(value: f64) -> Self {Self {value, source: None}}
}
impl std::fmt::Debug for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Number").field("value", &self.value).finish_non_exhaustive()
    }
}

trait NumberSource {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>>;
    fn value(&mut self) -> f64;
    fn clone_box(&self) -> Box<dyn NumberSource>;
}
impl<
    S: Clone + 'static, U: 'static, L: AsyncFnMut(&mut S) -> U + Clone + 'static,
    F: FnMut(&S, Option<&U>) -> f64 + Clone + 'static,
> NumberSource for WatchedNumber<S, U, L, F> {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin(async {self.latest = Some(Rc::new((self.listen)(&mut self.source).await));})
    }
    fn value(&mut self) -> f64 {(self.value)(&self.source, self.latest.as_deref())}
    fn clone_box(&self) -> Box<dyn NumberSource> {Box::new(self.clone())}
}
impl Clone for Box<dyn NumberSource> {
    fn clone(&self) -> Self {self.as_ref().clone_box()}
}

struct WatchedNumber<S, U, L, F> {
    source: S,
    latest: Option<Rc<U>>,
    listen: L,
    value: F,
}
impl<S: Clone, U, L: Clone, F: Clone> Clone for WatchedNumber<S, U, L, F> {
    fn clone(&self) -> Self {
        Self {
            source: self.source.clone(), latest: self.latest.clone(),
            listen: self.listen.clone(), value: self.value.clone(),
        }
    }
}
