//! Scrollable content, form validation, and focus handling shared by design systems.
use prism::Context;
use prism::drawable::{Drawable, Component};
use prism::events::{DynEvent, Event, ChildEvent, Timer, OnEvent, on_event, OnChange, on_change};
use crate::layout::{Column, Stack, Padding, Offset, Size};
use crate::emitters::Scrollable;
use crate::navigation::NavigationChanged;
use crate::utils::ValidationFn;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
pub enum FormEvent {
    Refresh(Uuid), Bind(Uuid), Changed(Uuid),
    Validated { id: Uuid, valid: bool },
}
impl Event for FormEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children { *child.event = Some(*self); }
    }
}

/// Scrollable content that reveals selected children and focused fields.
#[derive(Debug, Clone)]
pub struct Content {
    inner: ContentInner,
    focused: Option<Uuid>,
    last_size: (f32, f32),
    top: std::cell::Cell<f32>,
    last_top: f32,
    reveal: bool,
    reveal_child: Option<usize>,
    content_height: f32,
    scroll_anchor: Option<(f32, f32)>,
}

impl Content {
    pub fn new(offset: Offset, children: Vec<Box<dyn Drawable>>, validation: Box<dyn ValidationFn>) -> Self {
        Self {
            inner: ContentInner::new(offset, children, validation),
            focused: None, last_size: (0.0, 0.0), top: std::cell::Cell::new(0.0), last_top: 0.0,
            reveal: false, reveal_child: None, content_height: 0.0, scroll_anchor: None,
        }
    }

    pub fn reveal_child(&mut self, index: usize) {self.reveal_child = Some(index);}

    pub fn retain_scroll_from(&mut self, old: &Content) {
        let scroll = old.inner.children.scroll();
        self.inner.children.set_scroll(scroll);
        self.last_size = old.last_size;
        self.scroll_anchor = (self.inner.layout.1 == Offset::End && scroll > 0.0)
            .then_some(old.scroll_anchor.unwrap_or((scroll, old.content_height)));
        if old.reveal_child.is_none() {self.reveal_child = None;}
    }

    pub fn focused_input(&self, layout: &prism::drawable::LayoutTree) -> Option<(Uuid, f32, f32)> {
        let (scroll_offset, scroll_tree) = layout.1.first()?;
        let (body_offset, body_tree) = scroll_tree.1.first()?;
        let offset = (scroll_offset.0 + body_offset.0, scroll_offset.1 + body_offset.1);
        // Include off-screen inputs so programmatic focus can reveal them too.
        self.inner.children.1.draw(body_tree, offset, (-1e6, -1e6, 2e6, 2e6))
            .into_iter().find_map(|instruction| match instruction.item {
                prism::drawable::Item::Text(text) if text.focused && text.cursor.is_some() => {
                    let top = instruction.offset.1.max(instruction.bound.1);
                    let bottom = (instruction.offset.1 + text.size().1)
                        .min(instruction.bound.1 + instruction.bound.3);
                    Some((text.id, top, (bottom - top).max(0.0)))
                }
                _ => None,
            })
    }
}

impl std::ops::Deref for Content {
    type Target = ContentInner;
    fn deref(&self) -> &Self::Target {&self.inner}
}
impl std::ops::DerefMut for Content {
    fn deref_mut(&mut self) -> &mut Self::Target {&mut self.inner}
}

impl Drawable for Content {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}

    fn layout(&mut self, size: (f32, f32)) -> prism::drawable::LayoutTree {
        let scroll = self.inner.children.scroll();
        let resize = if self.inner.layout.1 == Offset::End && scroll > 0.0 && self.last_size.1 > 0.0 {
            self.last_size.1 - size.1
        } else {0.0};
        let mut layout = Drawable::layout(&mut self.inner, size);
        self.content_height = layout.1.first().and_then(|(_, scroll)| scroll.1.first())
            .map_or(0.0, |(_, body)| body.0.1);
        let (scroll, growth) = self.scroll_anchor.take().map_or((scroll, 0.0), |(scroll, height)| {
            (scroll, (self.content_height - height).max(0.0))
        });
        let adjustment = growth + resize;
        if adjustment.is_finite() && adjustment != 0.0 {
            self.inner.children.set_scroll(scroll + adjustment);
            layout = Drawable::layout(&mut self.inner, size);
        }
        if let Some(index) = self.reveal_child.take()
            && let Some((_, viewport)) = layout.1.first()
            && let Some((body_offset, body)) = viewport.1.first()
            && let Some((offset, child)) = body.1.get(index)
        {
            let delta = body_offset.1 + offset.1 - ((viewport.0.1 - child.0.1) / 2.0).max(0.0);
            if delta.is_finite() && delta != 0.0 {
                self.inner.children.adjust_scroll(delta);
                layout = Drawable::layout(&mut self.inner, size);
            }
        }
        let id = self.focused_input(&layout).map(|(id, ..)| id);
        let reposition = id != self.focused || size != self.last_size || self.top.get() != self.last_top;
        self.focused = id;
        self.last_size = size;
        self.last_top = self.top.get();
        if reposition {self.reveal = id.is_some();}
        layout
    }

    fn draw(&self, layout: &prism::drawable::LayoutTree, offset: (f32, f32), bound: prism::drawable::Rect) -> Vec<prism::drawable::Instruction> {
        self.top.set(offset.1);
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &prism::drawable::LayoutTree, event: Box<dyn DynEvent>) {
        if let Some(RevealFocusedInput(id)) = event.downcast_ref() && *id == self.id() {
            if let Some((_, y, height)) = self.focused_input(layout) {
                let target = (128.0 - self.top.get())
                    .clamp(16.0, (layout.0.1 - height - 16.0).max(16.0));
                self.event(ctx, layout, Box::new(AdjustScrollEvent::Vertical(y - target)));
            }
            return;
        }
        if let Some(AdjustScrollEvent::Vertical(delta)) = event.downcast_ref() {
            // The scroll layout clamps this to the real content bounds. Never
            // enlarge the content just to reach the preferred focus position.
            if delta.is_finite() {self.inner.children.adjust_scroll(*delta);}
            return;
        }
        self.inner.event(ctx, layout, event);
    }
    fn changed(&mut self) -> prism::events::ListenFuture<'_> {
        Box::pin(async move {
            if self.reveal {
                return Box::new(|target: &mut dyn std::any::Any, ctx: &mut Context| {
                    let target = target.downcast_mut::<Self>().unwrap();
                    target.reveal = false;
                    // Scope focus adjustments to this form, rather than
                    // scrolling every content area receiving a global event.
                    ctx.emit(RevealFocusedInput(target.id()));
                }) as prism::events::ListenCallback;
            }
            let callback = self.inner.changed().await;
            Box::new(move |target: &mut dyn std::any::Any, ctx: &mut Context| {
                let target = target.downcast_mut::<Self>().unwrap();
                callback(&mut target.inner, ctx);
            }) as prism::events::ListenCallback
        })
    }
}

#[derive(Debug, Clone)]
struct RevealFocusedInput(Uuid);

impl Event for RevealFocusedInput {
    fn pass(&self, _ctx: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

/// Public as the dereference target of `Content`.
#[derive(Debug, Component, Clone)]
pub struct ContentInner {
    layout: Stack,
    pub children: Scrollable<ContentChildren>,
    #[skip]
    validation: Box<dyn ValidationFn>,
    #[skip]
    id: Uuid,
    #[skip]
    valid: Option<bool>,
    #[skip]
    dirty: Timer,
}

impl ContentInner {
    pub fn new(offset: Offset, children: Vec<Box<dyn Drawable>>, validation: Box<dyn ValidationFn>) -> Self {
        let width = Size::custom(move |widths: Vec<(f32, f32)>| (widths[0].0.min(375.0), 375.0));
        let children = if offset == Offset::End {
            Scrollable::end(ContentChildren::new(children))
        } else {
            Scrollable::new(ContentChildren::new(children))
        };
        ContentInner {
            layout: Stack::new(
                Offset::Center, offset, width, Size::Fill, Padding(24.0, 0.0, 24.0, 0.0),
            ), children, validation,
            id: Uuid::new_v4(),
            valid: None,
            dirty: Timer::new(Duration::ZERO),
        }
    }

    pub fn id(&self) -> Uuid { self.id }
    pub fn refresh(&self, ctx: &mut Context) { ctx.emit(FormEvent::Refresh(self.id)); }

    fn invalidate(&mut self) { self.dirty.reset(Duration::ZERO); }

    pub fn find<T: std::any::Any>(&mut self) -> Option<&mut T> {
        self.invalidate();
        self.children
            .1
            .inner()
            .iter_mut()
            .find_map(|item| (**item).as_any_mut().downcast_mut::<T>())
    }

    pub fn find_at<T: std::any::Any>(&mut self, i: usize) -> Option<&mut T> {
        self.invalidate();
        self.children
            .1
            .inner()
            .get_mut(i)
            .and_then(|item| (**item).as_any_mut().downcast_mut::<T>())
    }

    pub fn remove<T: std::any::Any>(&mut self) -> Option<T> {
        if let Some(pos) =
            self.children.1.inner().iter().position(|item| (**item).as_any().is::<T>()) {
            let boxed = self.children.1.inner().remove(pos);
            self.invalidate();
            boxed.into_any().downcast::<T>().ok().map(|b| *b)
        } else {
            None
        }
    }

    pub fn children(&self) -> &Vec<Box<dyn Drawable>> { &self.children.1.1 }
    pub fn children_mut(&mut self) -> &mut Vec<Box<dyn Drawable>> {
        self.invalidate();
        &mut self.children.1.1
    }
}

#[on_event]
impl OnEvent<FormEvent> for ContentInner {
    fn on(&mut self, ctx: &mut Context, event: FormEvent) -> Vec<Box<dyn DynEvent>> {
        if let FormEvent::Refresh(id) = event && id == self.id {
            self.dirty.cancel();
            let valid = self.validation.validate(ctx, self.children.1.inner().iter_mut().collect());
            ctx.emit(FormEvent::Changed(self.id));
            if self.valid != Some(valid) {
                self.valid = Some(valid);
                ctx.emit(FormEvent::Validated { id: self.id, valid });
            }
            return prism::events![FormEvent::Bind(self.id)];
        } else if matches!(event, FormEvent::Bind(_)) {
            // A nested form owns its controls independently of the surrounding form.
            return vec![];
        }
        prism::events![event]
    }
}

#[on_event]
impl OnEvent<NavigationChanged> for ContentInner {
    fn on(&mut self, _ctx: &mut Context, event: NavigationChanged) -> Vec<Box<dyn DynEvent>> {
        self.invalidate();
        prism::events![event]
    }
}

#[on_change(self.dirty.next())]
impl OnChange<()> for ContentInner {
    fn on_change(&mut self, ctx: &mut Context, _: ()) { self.refresh(ctx); }
}
#[on_change(async {
    if self.validation.change().await.is_none() {std::future::pending::<()>().await;}
})]
impl OnChange<()> for ContentInner {
    fn on_change(&mut self, ctx: &mut Context, _: ()) { self.refresh(ctx); }
}

#[derive(Debug, Component, Clone)]
pub struct ContentChildren(Column, Vec<Box<dyn Drawable>>);
impl ContentChildren {
    pub fn new(children: Vec<Box<dyn Drawable>>) -> Self {
        let layout = Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None);
        ContentChildren(layout, children)
    }

    pub fn inner(&mut self) -> &mut Vec<Box<dyn Drawable>> { &mut self.1 }
    pub fn column(&mut self) -> &mut Column { &mut self.0 }
}

#[derive(Debug, Clone)]
pub enum AdjustScrollEvent { Vertical(f32), Horizontal(f32) }

impl prism::events::Event for AdjustScrollEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children { *child.event = Some(self.clone()); }
    }
}

