use prism::Context;
use prism::drawable::{Drawable, Instruction, LayoutTree, Rect};
use prism::events::{ChangeHandler, DynEvent, ListenCallback, ListenFuture};
use prism::hardware::Hardware;

use std::{any::Any, cell::RefCell, collections::{HashSet, VecDeque}, fmt, rc::Rc};

use crate::Watch;

type InvitationParser<T> = Rc<dyn Fn(&str) -> Option<T>>;
type InvitationAction<T> = Rc<dyn Fn(&mut Context, T)>;

#[derive(Clone)]
pub struct Invitations<T> {
    url: Rc<dyn Fn(T) -> String>,
    parse: InvitationParser<T>,
    on_open: InvitationAction<T>,
    inbox: Rc<RefCell<InvitationInbox<T>>>,
}

impl<T: Clone + fmt::Debug + 'static> Invitations<T> {
    pub fn new(
        url: impl Fn(T) -> String + 'static, parse: impl Fn(&str) -> Option<T> + 'static,
        on_open: impl Fn(&mut Context, T) + 'static,
    ) -> Invitations<T> {
        Invitations {
            url: Rc::new(url), parse: Rc::new(parse), on_open: Rc::new(on_open),
            inbox: Rc::new(RefCell::new(InvitationInbox {
                queue: VecDeque::new(), pending: HashSet::new(), changed: Watch::shared(()),
            })),
        }
    }

    pub fn url(&self, payload: T) -> String {(self.url)(payload)}
    pub fn parse_invite(&self, input: &str) -> Option<T> {(self.parse)(input.trim())}

    pub fn receive(&self, url: &str) -> bool {
        let url = url.trim();
        let Some(payload) = self.parse_invite(url) else {return false;};
        let mut inbox = self.inbox.borrow_mut();
        if inbox.pending.contains(url) {return true;}
        if inbox.queue.len() == 16 {return false;}
        inbox.queue.push_back((url.to_owned(), payload));
        inbox.pending.insert(url.to_owned());
        inbox.changed.set(());
        true
    }

    pub fn attach(&self, hardware: &Hardware) -> bool {
        let invitations = self.clone();
        hardware.listen_app_links(move |url| invitations.receive(url))
    }

    pub fn changed(&mut self) -> ListenFuture<'_, Invitations<T>> {
        Box::pin(async move {
            let mut changed = self.inbox.borrow().changed.clone();
            while self.inbox.borrow().queue.is_empty() {changed.next().await;}
            Box::new(|target: &mut Invitations<T>, ctx: &mut Context| {
                let payload = {
                    let mut inbox = target.inbox.borrow_mut();
                    let (url, payload) = inbox.queue.pop_front().unwrap();
                    inbox.pending.remove(&url);
                    payload
                };
                (target.on_open)(ctx, payload);
            }) as ListenCallback<Invitations<T>>
        })
    }
}

impl<T> fmt::Debug for Invitations<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Invitations").finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct InvitationLinks<T> {
    inner: Box<dyn Drawable>,
    invitations: Invitations<T>,
}

impl<T> InvitationLinks<T> {
    pub fn new(inner: impl Drawable, invitations: Invitations<T>) -> InvitationLinks<T> {
        InvitationLinks {inner: Box::new(inner), invitations}
    }
}

impl<T> fmt::Debug for InvitationLinks<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InvitationLinks").field("inner", &self.inner).finish_non_exhaustive()
    }
}

impl<T: Clone + fmt::Debug + 'static> Drawable for InvitationLinks<T> {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        self.inner.viewport(layout, offset, bound);
    }
    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        self.inner.event(ctx, layout, event);
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
        if let Some(old) = old.downcast_ref::<InvitationLinks<T>>() {
            self.inner.retain(ctx, old.inner.as_ref());
        }
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            let (invitations, inner) = (&mut self.invitations, &mut self.inner);
            let mut waits: Vec<ListenFuture<'_>> = vec![
                Box::pin(async move {
                    let callback = invitations.changed().await;
                    Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                        callback(&mut target.downcast_mut::<InvitationLinks<T>>().unwrap().invitations, ctx);
                    }) as ListenCallback
                }),
                Box::pin(async move {
                    let callback = inner.as_mut().changed().await;
                    Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                        callback(target.downcast_mut::<InvitationLinks<T>>().unwrap().inner.as_mut().as_any_mut(), ctx);
                    }) as ListenCallback
                }),
            ];
            ChangeHandler::wait(&mut waits).await.unwrap()
        })
    }
}

struct InvitationInbox<T> {
    queue: VecDeque<(String, T)>,
    pending: HashSet<String>,
    changed: Watch<()>,
}

