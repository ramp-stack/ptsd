//! Scrollable content, form validation, and focus handling shared by design systems.
use prism::Context;
use prism::drawable::{Area, Drawable, Component, Item, Layout, LayoutTree, Rect};
use prism::events::{DynEvent, Event, ChildEvent, Timer, OnEvent, on_event, OnChange, on_change};
use uuid::Uuid;

use std::{time::Duration, ops::Range};

use crate::layout::{Column, Stack, Padding, Offset, Size};
use crate::display::Bin;
use crate::emitters::Scrollable;
use crate::navigation::NavigationChanged;
use crate::utils::ValidationFn;

pub type ContentEntry = (usize, Vec<Box<dyn Drawable>>, Option<Box<dyn ContentBuilder>>);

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

/// A deferred item builds the requested range of its logical units.
pub trait ContentBuilder: Fn(&mut Context, Range<usize>) -> Vec<Box<dyn Drawable>> + dyn_clone::DynClone {}
impl<F: Fn(&mut Context, Range<usize>) -> Vec<Box<dyn Drawable>> + Clone> ContentBuilder for F {}
dyn_clone::clone_trait_object!(ContentBuilder);
impl std::fmt::Debug for dyn ContentBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("ContentBuilder")}
}

/// Scrollable content that reveals selected children and focused fields.
#[derive(Debug, Clone)]
pub struct Content {
    inner: ContentInner,
    focused: Option<(Uuid, f32)>,
    last_size: (f32, f32),
    top: std::cell::Cell<f32>,
    last_top: f32,
    reveal_child: Option<usize>,
    content_height: f32,
    scroll_anchor: Option<(f32, f32)>,
}

impl Content {
    pub fn new(offset: Offset, children: Vec<Box<dyn Drawable>>, validation: Box<dyn ValidationFn>) -> Self {
        let count = children.len();
        let children = ContentChildren::ready(offset, children,
            (0..count).map(|i| i..i + 1).collect(),
            Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None));
        Content {
            inner: ContentInner::new(offset, children, validation),
            focused: None, last_size: (0.0, 0.0), top: std::cell::Cell::new(0.0), last_top: 0.0,
            reveal_child: None, content_height: 0.0, scroll_anchor: None,
        }
    }

    pub fn with_children(
        offset: Offset, children: ContentChildren, validation: Box<dyn ValidationFn>,
        reveal_child: Option<usize>,
    ) -> Self {
        let children = ContentChildren {
            reveal: reveal_child.filter(|index| children.child_index(*index).is_none()).or(children.reveal),
            ..children
        };
        Content {
            inner: ContentInner::new(offset, children, validation),
            focused: None, last_size: (0.0, 0.0), top: std::cell::Cell::new(0.0), last_top: 0.0,
            reveal_child, content_height: 0.0, scroll_anchor: None,
        }
    }

    pub fn reveal_child(&mut self, index: usize) {
        self.reveal_child = Some(index);
        if self.inner.children.1.child_index(index).is_none() {self.inner.children.1.reveal = Some(index);}
    }

    pub fn replace(&mut self, ctx: &mut Context, mut children: ContentChildren, retain: bool) {
        if retain {Component::retain(&mut children, ctx, &self.inner.children.1);}
        self.inner.children.1 = children;
        self.inner.invalidate();
    }

    pub fn replace_after(&mut self, ctx: &mut Context, count: usize, mut children: ContentChildren, retain: bool) {
        children.prepend(self.inner.children.1.children[..count].to_vec());
        if retain {Component::retain(&mut children, ctx, &self.inner.children.1);}
        for index in 0..count {
            std::mem::swap(&mut children.children[index], &mut self.inner.children.1.children[index]);
        }
        self.inner.children.1 = children;
        self.inner.invalidate();
    }

    pub fn retain_scroll_from(&mut self, ctx: &mut Context, old: &Content) {
        Component::retain(&mut self.inner.children.1, ctx, &old.inner.children.1);
        let scroll = old.inner.children.scroll();
        self.inner.children.set_scroll(scroll);
        self.last_size = old.last_size;
        self.scroll_anchor = (self.inner.layout.1 == Offset::End && scroll > 0.0)
            .then_some(old.scroll_anchor.unwrap_or((scroll, old.content_height)));
        if old.reveal_child.is_none() {self.reveal_child = None;}
    }

    pub fn retain_identity(&mut self, old: &Content) {
        self.inner.id = old.inner.id;
        self.inner.invalidate();
    }

    pub fn focused_input(&self, layout: &LayoutTree) -> Option<(Uuid, f32, f32)> {
        let (scroll_offset, scroll_tree) = layout.1.first()?;
        let (body_offset, body_tree) = scroll_tree.1.first()?;
        let offset = (scroll_offset.0 + body_offset.0, scroll_offset.1 + body_offset.1);
        // Include off-screen inputs so programmatic focus can reveal them too.
        self.inner.children.1.draw(body_tree, offset, (-1e6, -1e6, 2e6, 2e6))
            .into_iter().find_map(|instruction| match instruction.item {
                Item::Text(text) if text.focused && text.cursor.is_some() => {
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

    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {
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
        if let Some(index) = self.reveal_child
            && let Some(index) = self.inner.children.1.child_index(index)
            && let Some((_, viewport)) = layout.1.first()
            && let Some((body_offset, body)) = viewport.1.first()
            && let Some((offset, child)) = body.1.get(index)
        {
            self.reveal_child = None;
            let delta = body_offset.1 + offset.1 - ((viewport.0.1 - child.0.1) / 2.0).max(0.0);
            if delta.is_finite() && delta != 0.0 {
                self.inner.children.adjust_scroll(delta);
                layout = Drawable::layout(&mut self.inner, size);
            }
        }
        let focused = self.focused_input(&layout);
        let field = focused.map(|(id, _, height)| (id, height));
        let reposition = field != self.focused || size != self.last_size || self.top.get() != self.last_top;
        self.focused = field;
        self.last_size = size;
        self.last_top = self.top.get();
        if reposition && let Some((_, y, height)) = focused {
            let margin = 16.0_f32.min((layout.0.1 - height).max(0.0) / 2.0);
            let target = y.clamp(margin, (layout.0.1 - height - margin).max(margin));
            let delta = y - target;
            if delta.is_finite() && delta != 0.0 {
                // Reveal before drawing: the keyboard can shrink this viewport
                // before an async callback runs. A clipped native editor would
                // otherwise disappear from the frame and lose its responder.
                self.inner.children.adjust_scroll(delta);
                layout = Drawable::layout(&mut self.inner, size);
            }
        }
        Drawable::viewport(&mut self.inner, &layout, (0.0, 0.0), (0.0, 0.0, size.0, size.1));
        let (start, end) = std::mem::take(&mut self.inner.children.1.adjustment);
        let adjustment = if self.inner.layout.1 == Offset::End {end} else {start};
        if adjustment.abs() > 0.1 {
            self.inner.children.adjust_scroll(adjustment);
            layout = Drawable::layout(&mut self.inner, size);
            Drawable::viewport(&mut self.inner, &layout, (0.0, 0.0), (0.0, 0.0, size.0, size.1));
        }
        layout
    }

    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<prism::drawable::Instruction> {
        self.top.set(offset.1);
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        if let Some(AdjustScrollEvent::Vertical {start, end}) = event.downcast_ref() {
            let delta = if self.inner.layout.1 == Offset::End {*end} else {*start};
            // The scroll layout clamps this to the real content bounds. Never
            // enlarge the content just to reach the preferred focus position.
            if delta.is_finite() {self.inner.children.adjust_scroll(delta);}
            return;
        }
        self.inner.event(ctx, layout, event);
    }
    fn changed(&mut self) -> prism::events::ListenFuture<'_> {
        Box::pin(async move {
            let callback = self.inner.changed().await;
            Box::new(move |target: &mut dyn std::any::Any, ctx: &mut Context| {
                let target = target.downcast_mut::<Content>().unwrap();
                callback(&mut target.inner, ctx);
            }) as prism::events::ListenCallback
        })
    }
}

/// Public as the dereference target of `Content`.
#[derive(Debug, Component, Clone)]
pub struct ContentInner {
    layout: Stack,
    pub children: Scrollable<ContentChildren>,
    #[skip] validation: Box<dyn ValidationFn>,
    #[skip] id: Uuid,
    #[skip] valid: Option<bool>,
    #[skip] dirty: Timer,
}

impl ContentInner {
    pub fn new(offset: Offset, children: ContentChildren, validation: Box<dyn ValidationFn>) -> Self {
        let children = if offset == Offset::End {Scrollable::end(children)}
            else {Scrollable::new(children)};
        ContentInner {
            layout: Stack::new(
                Offset::Center, offset, Size::Fill, Size::Fill, Padding::default(),
            ), children, validation, id: Uuid::new_v4(), valid: None,
            dirty: Timer::new(Duration::ZERO),
        }
    }

    pub fn id(&self) -> Uuid {self.id}
    pub fn refresh(&self, ctx: &mut Context) {ctx.emit(FormEvent::Refresh(self.id));}
    pub fn invalidate(&mut self) {self.dirty.reset(Duration::ZERO);}

    pub fn find<T: std::any::Any>(&mut self) -> Option<&mut T> {
        self.invalidate();
        self.children.1.iter_mut().find_map(|item| item.as_mut().as_any_mut().downcast_mut::<T>())
    }

    pub fn find_at<T: std::any::Any>(&mut self, i: usize) -> Option<&mut T> {
        self.invalidate();
        self.children.1.get_mut(i).and_then(|item| item.as_mut().as_any_mut().downcast_mut::<T>())
    }

    pub fn remove<T: std::any::Any>(&mut self) -> Option<T> {
        let pos = self.children.1.iter().position(|item| item.as_ref().as_any().is::<T>())?;
        let boxed = self.children.1.remove(pos);
        self.invalidate();
        boxed.into_any().downcast::<T>().ok().map(|b| *b)
    }

    pub fn children(&self) -> &Vec<Box<dyn Drawable>> { &self.children.1.children }
    pub fn children_mut(&mut self) -> &mut Vec<Box<dyn Drawable>> {
        self.invalidate();
        &mut self.children.1.children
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

/// A bounded scroll window. Stored controls keep their state; deferred rows rebuild on demand.
#[derive(Debug, Clone)]
pub struct ContentChildren {
    layout: Column,
    children: Vec<Box<dyn Drawable>>,
    groups: Vec<Range<usize>>,
    builders: Vec<(usize, Option<Box<dyn ContentBuilder>>)>,
    selected: Vec<Option<Range<usize>>>,
    showing: Range<usize>,
    offset: Offset,
    reveal: Option<usize>,
    form: Option<Uuid>,
    spacers: [Bin<Stack, Vec<Box<dyn Drawable>>>; 2],
    heights: Vec<Option<f32>>,
    pending: Option<Range<usize>>,
    spacing: f32,
    anchor: Option<(usize, f32, f32)>,
    adjustment: (f32, f32),
}
impl ContentChildren {
    pub fn new(children: Vec<Box<dyn Drawable>>) -> Self {
        let count = children.len();
        ContentChildren {
            layout: Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None),
            children, groups: (0..count).map(|i| i..i + 1).collect(),
            builders: (0..count).map(|_| (1, None)).collect(), showing: 0..count.min(20),
            selected: (0..count).map(|i| (i < 20).then_some(0..1)).collect(),
            offset: Offset::Start, reveal: None, form: None,
            spacers: std::array::from_fn(|index| Bin(
                Stack::new(Offset::Start, Offset::Start, Size::Static(0.0),
                    Size::Static(if index == 1 {count.saturating_sub(20) as f32 * 80.0} else {0.0}),
                    Padding::default()), vec![],
            )),
            heights: vec![None; count], pending: None, spacing: 0.0,
            anchor: None, adjustment: (0.0, 0.0),
        }
    }
    pub fn ready(offset: Offset, children: Vec<Box<dyn Drawable>>, groups: Vec<Range<usize>>, layout: Column) -> Self {
        let count = groups.len();
        let showing = if offset == Offset::End {count.saturating_sub(20)..count}
            else {0..count.min(20)};
        let selected = (0..count).map(|i| showing.contains(&i).then_some(0..1)).collect();
        ContentChildren {
            layout, children, groups, builders: (0..count).map(|_| (1, None)).collect(),
            selected, showing: showing.clone(), offset, reveal: None, form: None,
            spacers: std::array::from_fn(|index| Bin(
                Stack::new(Offset::Start, Offset::Start, Size::Static(0.0),
                    Size::Static(if index == 0 {showing.start as f32 * 80.0}
                        else {(count - showing.end) as f32 * 80.0}), Padding::default()), vec![],
            )),
            heights: vec![None; count], pending: None, spacing: 0.0,
            anchor: None, adjustment: (0.0, 0.0),
        }
    }
    pub fn deferred(ctx: &mut Context, offset: Offset, items: Vec<ContentEntry>, layout: Column) -> Self {
        let count = items.len();
        let total = items.iter().map(|item| item.0).sum::<usize>();
        let range = if offset == Offset::End {total.saturating_sub(20)..total}
            else {0..total.min(20)};
        let mut children = vec![];
        let mut groups = Vec::with_capacity(count);
        let mut builders = Vec::with_capacity(count);
        for (weight, stored, builder) in items {
            let start = children.len();
            children.extend(stored);
            groups.push(start..children.len());
            builders.push((weight, builder));
        }
        let mut content = ContentChildren {
            layout, children, groups, selected: vec![None; count], builders,
            showing: range.start..range.start, offset, reveal: None, form: None,
            spacers: std::array::from_fn(|_| Bin(
                Stack::new(Offset::Start, Offset::Start, Size::Static(0.0), Size::Static(0.0),
                    Padding::default()), vec![],
            )),
            heights: vec![None; total], pending: None, spacing: 0.0,
            anchor: None, adjustment: (0.0, 0.0),
        };
        content.load(ctx, range);
        content
    }

    /// Starts the same bounded window without requiring a context at construction.
    pub fn recycled(builders: Vec<Box<dyn ContentBuilder>>, layout: Column) -> Self {
        let count = builders.len();
        ContentChildren {
            layout, children: vec![], groups: vec![0..0; count],
            builders: builders.into_iter().map(|builder| (1, Some(builder))).collect(),
            selected: vec![None; count], showing: 0..0, offset: Offset::Start,
            reveal: None, form: None,
            spacers: std::array::from_fn(|_| Bin(
                Stack::new(Offset::Start, Offset::Start, Size::Static(0.0), Size::Static(0.0),
                    Padding::default()), vec![],
            )),
            heights: vec![None; count], pending: (count > 0).then_some(0..count.min(20)),
            spacing: 0.0, anchor: None, adjustment: (0.0, 0.0),
        }
    }

    pub fn prepend(&mut self, children: Vec<Box<dyn Drawable>>) {
        let count = children.len();
        self.children.splice(0..0, children);
        for group in &mut self.groups {group.start += count; group.end += count;}
        self.groups.insert(0, 0..count);
        self.builders.insert(0, (0, None));
        self.selected.insert(0, Some(0..0));
        if let Some(index) = &mut self.reveal {*index += 1;}
    }
    pub fn synchronize(&mut self) {
        if self.groups.last().map_or(0, |group| group.end) == self.children.len() {return;}
        assert!(self.builders.iter().all(|(_, builder)| builder.is_none()),
            "Replace deferred rows through their content builders");
        let count = self.children.len();
        self.groups = (0..count).map(|i| i..i + 1).collect();
        self.builders = (0..count).map(|_| (1, None)).collect();
        self.showing = if self.showing.is_empty() {0..count.min(20)}
            else {self.showing.start.min(count)..self.showing.end.min(count)};
        self.selected = (0..count).map(|i| self.showing.contains(&i).then_some(0..1)).collect();
        self.heights.resize(count, None);
        self.update_spacers();
    }
    pub fn inner(&mut self) -> &mut Vec<Box<dyn Drawable>> {&mut self.children}
    pub fn column(&mut self) -> &mut Column {&mut self.layout}
    pub fn is_empty(&self) -> bool {self.groups.is_empty()}
    pub fn total(&self) -> usize {self.heights.len()}
    pub fn showing(&self) -> Range<usize> {self.showing.clone()}
    pub fn prefix(&self) -> usize {self.builders.iter().take_while(|(weight, _)| *weight == 0).count()}
    pub fn suffix(&self) -> usize {
        self.builders[self.prefix()..].iter().rev().take_while(|(weight, _)| *weight == 0).count()
    }
    pub fn child_index(&self, index: usize) -> Option<usize> {
        self.selected.get(index)?.as_ref()?;
        let before = self.groups[..index].iter().zip(&self.selected)
            .filter(|(_, selected)| selected.is_some()).map(|(group, _)| group.len()).sum::<usize>();
        Some(before + usize::from(index >= self.prefix())
            + usize::from(index >= self.groups.len() - self.suffix()))
    }
    pub fn expand(&mut self, ctx: &mut Context) {
        if let Some(index) = self.reveal.take().filter(|index| *index < self.groups.len()) {
            let row = self.builders[..index].iter().map(|item| item.0).sum::<usize>();
            let start = row.saturating_sub(4).min(self.total().saturating_sub(20));
            self.pending = Some(start..(start + 20).min(self.total()));
        }
        if let Some(range) = self.pending.take() {self.load(ctx, range);}
    }
    pub fn load(&mut self, ctx: &mut Context, range: Range<usize>) {
        assert!(range.start <= range.end && range.end <= self.total() && range.len() <= 20,
            "Content windows must contain at most 20 logical rows");
        let mut position = 0;
        let selected = self.builders.iter().map(|(weight, _)| {
            let start = position.max(range.start);
            let end = (position + weight).min(range.end);
            let selected = if *weight == 0 {Some(0..0)}
                else {(start < end).then(|| start - position..end - position)};
            position += weight;
            selected
        }).collect::<Vec<_>>();
        // Drop departing rows before constructing replacements, including when scrolling backward.
        for (index, selected) in selected.iter().enumerate() {
            if self.selected[index] == *selected || self.builders[index].1.is_none() {continue;}
            let group = self.groups[index].clone();
            self.children.drain(group.clone());
            self.groups[index].end = group.start;
            for later in &mut self.groups[index + 1..] {
                later.start -= group.len();
                later.end -= group.len();
            }
        }
        for (index, selected) in selected.into_iter().enumerate() {
            if self.selected[index] == selected {continue;}
            if let (Some(selected), Some(builder)) = (&selected, &self.builders[index].1) {
                let children = builder(ctx, selected.clone());
                let group = self.groups[index].clone();
                let count = children.len();
                self.children.splice(group.clone(), children);
                self.groups[index].end = group.start + count;
                for later in &mut self.groups[index + 1..] {
                    later.start = later.start - group.len() + count;
                    later.end = later.end - group.len() + count;
                }
            }
            self.selected[index] = selected;
        }
        self.showing = range;
        self.pending = None;
        self.update_spacers();
        if let Some(id) = self.form {ctx.emit(FormEvent::Refresh(id));}
    }
    pub fn height(&self, range: Range<usize>) -> f32 {
        self.heights[range].iter().map(|height| height.unwrap_or(80.0)).sum()
    }
    pub fn update_spacers(&mut self) -> bool {
        let top = (self.height(0..self.showing.start) - self.spacing).max(0.0);
        let bottom = (self.height(self.showing.end..self.total()) - self.spacing).max(0.0);
        let resized = self.spacers.iter().zip([top, bottom]).any(|(spacer, height)| {
            let Size::Static(previous) = &spacer.0.3 else {unreachable!()};
            (*previous - height).abs() > 0.1
        });
        self.spacers[0].0.3 = Size::Static(top);
        self.spacers[1].0.3 = Size::Static(bottom);
        resized
    }
    pub fn recycle_viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        if bound.2 <= 0.0 || bound.3 <= 0.0 || self.showing.is_empty() {return;}
        let prefix = self.prefix();
        let suffix = self.groups.len() - self.suffix();
        let prefix_children = self.groups[..prefix].iter().map(|group| group.len()).sum::<usize>();
        let visible = self.groups.iter().zip(&self.selected)
            .filter(|(_, selected)| selected.is_some()).map(|(group, _)| group.len()).sum::<usize>();
        if layout.1.len() != visible + 2 {return;}
        if let Some(pair) = layout.1.windows(2)
            .find(|pair| pair[0].1.0.1 > 0.0 && pair[1].1.0.1 > 0.0) {
            self.spacing = (pair[1].0.1 - pair[0].0.1 - pair[0].1.0.1).max(0.0);
        }
        let top = bound.1 - offset.1;
        let bottom = top + bound.3;
        let mut position = 0;
        let mut branch = 0;
        let mut anchor = None;
        for index in 0..self.groups.len() {
            if index == prefix {branch += 1;}
            if index == suffix {branch += 1;}
            let weight = self.builders[index].0;
            if let Some(selected) = &self.selected[index] && weight > 0 {
                let branches = &layout.1[branch..branch + self.groups[index].len()];
                let start = position + selected.start;
                let end = position + selected.end;
                if let (Some(first), Some(last)) = (branches.first(), branches.last()) {
                    let height = last.0.1 + last.1.0.1 - first.0.1;
                    let unit = if height > 0.0 {(height + self.spacing) / selected.len() as f32} else {0.0};
                    self.heights[start..end].fill(Some(unit));
                    if self.anchor.is_some_and(|(row, _, _)| (start..end).contains(&row)) {
                        let (row, previous, previous_height) = self.anchor.unwrap();
                        let y = first.0.1 + self.height(start..row);
                        self.adjustment.0 += y - previous;
                        self.adjustment.1 += y - previous - (layout.0.1 - previous_height);
                    }
                    if anchor.is_none() && height > 0.0 && first.0.1 + height >= top {
                        let row = ((top - first.0.1).max(0.0) / unit.max(1.0)) as usize;
                        let row = start + row.min(selected.len() - 1);
                        anchor = Some((row, first.0.1 + self.height(start..row), layout.0.1));
                    }
                } else {self.heights[start..end].fill(Some(0.0));}
            }
            if self.selected[index].is_some() {branch += self.groups[index].len();}
            position += weight;
        }
        self.anchor = anchor;
        let resized = self.update_spacers();
        let origin = layout.1[prefix_children].0.1;
        let mut y = origin;
        let mut range = self.total()..self.total();
        let mut first_visible = None;
        for row in 0..self.total() {
            if y > bottom + 160.0 && first_visible.is_some() {break;}
            let height = self.height(row..row + 1);
            if y + height >= top - 160.0 && y <= bottom + 160.0 {
                range.start = range.start.min(row);
                range.end = row + 1;
            }
            if height > 0.0 && first_visible.is_none() && y + height >= top {first_visible = Some(row);}
            y += height;
        }
        let first = first_visible.unwrap_or(self.total().saturating_sub(1));
        if range.len() > 20 {
            range.start = range.start.max(range.end - 20).min(first);
            range.end = (range.start + 20).min(self.total());
        }
        if range.is_empty() {
            range = first.saturating_sub(4)..(first + 16).min(self.total());
        }
        self.pending = (range != self.showing || resized).then_some(range);
    }
}
impl std::ops::Deref for ContentChildren {
    type Target = Vec<Box<dyn Drawable>>;
    fn deref(&self) -> &Self::Target {&self.children}
}
impl std::ops::DerefMut for ContentChildren {
    fn deref_mut(&mut self) -> &mut Self::Target {&mut self.children}
}
impl Component for ContentChildren {
    fn children_mut(&mut self) -> Vec<&mut dyn Drawable> {
        self.synchronize();
        let prefix = self.prefix();
        let suffix = self.groups.len() - self.suffix();
        let prefix = self.groups[..prefix].iter().map(|group| group.len()).sum::<usize>();
        let suffix = self.groups[suffix..].iter().map(|group| group.len()).sum::<usize>();
        let mut selected = vec![false; self.children.len()];
        for (group, showing) in self.groups.iter().zip(&self.selected) {
            if showing.is_some() {selected[group.clone()].fill(true);}
        }
        let [top, bottom] = &mut self.spacers;
        let mut children = self.children.iter_mut().zip(selected)
            .filter(|(_, selected)| *selected).map(|(child, _)| child.as_mut()).collect::<Vec<_>>();
        children.insert(children.len() - suffix, bottom);
        children.insert(prefix, top);
        children
    }
    fn children(&self) -> Vec<&dyn Drawable> {
        let prefix = self.groups[..self.prefix()].iter().map(|group| group.len()).sum::<usize>();
        let suffix = self.groups[self.groups.len() - self.suffix()..].iter().map(|group| group.len()).sum::<usize>();
        let mut children = self.groups.iter().zip(&self.selected)
            .filter(|(_, selected)| selected.is_some())
            .flat_map(|(group, _)| self.children[group.clone()].iter().map(|child| child.as_ref()))
            .collect::<Vec<_>>();
        children.insert(children.len() - suffix, &self.spacers[1]);
        children.insert(prefix, &self.spacers[0]);
        children
    }
    fn layout(&mut self) -> &mut dyn Layout {&mut self.layout}
    fn listen(&mut self) -> prism::events::ListenFuture<'_, Self> {
        if self.adjustment.0.abs() > 0.1 || self.adjustment.1.abs() > 0.1 {
            return Box::pin(async {
                Box::new(|target: &mut ContentChildren, ctx: &mut Context| {
                    let (start, end) = std::mem::take(&mut target.adjustment);
                    ctx.emit(AdjustScrollEvent::Vertical {start, end});
                }) as prism::events::ListenCallback<ContentChildren>
            });
        }
        if self.reveal.is_some() || self.pending.is_some() {
            return Box::pin(async {
                Box::new(|target: &mut ContentChildren, ctx: &mut Context| target.expand(ctx))
                    as prism::events::ListenCallback<ContentChildren>
            });
        }
        let listeners = self.children.iter_mut().enumerate().map(|(index, child)| {
            Box::pin(async move {
                let callback = child.as_mut().changed().await;
                Box::new(move |target: &mut ContentChildren, ctx: &mut Context| {
                    callback(target.children[index].as_mut().as_any_mut(), ctx);
                }) as prism::events::ListenCallback<ContentChildren>
            }) as prism::events::ListenFuture<'_, ContentChildren>
        }).collect();
        Box::pin(prism::events::ChangeHandler::select(listeners))
    }
    fn dispatch_event(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(FormEvent::Bind(id)) = event.downcast_ref() {self.form = Some(*id);}
        if event.is::<prism::events::MouseEvent>() || event.is::<prism::events::KeyboardEvent>()
            || event.is::<prism::events::CursorEvent>() || event.is::<prism::events::FileEvent>()
            || event.is::<prism::events::MediaEvent>() || event.is::<crate::events::Press>()
            || event.is::<crate::events::Button>() || event.is::<crate::events::Slider>()
            || event.is::<crate::events::TextInput>() || event.is::<crate::events::NumericalInput>()
            || event.is::<crate::events::Scrollable>() {return vec![event];}
        let focus = match event.downcast_ref::<crate::input::TextInputEvent>() {
            Some(crate::input::TextInputEvent::Focus {id}) => Some(*id), _ => None,
        };
        for (index, group) in self.groups.iter().enumerate() {
            if self.selected[index].is_some() {continue;}
            for child in &mut self.children[group.clone()] {
                let area = Area {offset: (-1e6, -1e6), size: (0.0, 0.0)};
                let mut output = None;
                event.pass_dyn(ctx, &mut [ChildEvent {area: &area, event: &mut output}]);
                if let Some(event) = output {child.event(ctx, &LayoutTree::default(), event);}
                if focus.is_none() && !event.is::<crate::events::Selectable>() {continue;}
                child.request_width();
                let height = child.request_height(375.0).0;
                let layout = child.layout((375.0, height));
                if child.draw(&layout, (0.0, 0.0), (0.0, 0.0, 375.0, height)).iter()
                    .any(|instruction| matches!(&instruction.item, Item::Text(text)
                        if focus == Some(text.id) || text.focused && text.cursor.is_some()))
                {self.reveal = Some(index);}
            }
        }
        vec![event]
    }
    fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        self.recycle_viewport(layout, offset, bound);
        for ((position, branch), child) in layout.1.iter().zip(self.children_mut()) {
            let offset = (offset.0 + position.0, offset.1 + position.1);
            let left = bound.0.max(offset.0);
            let top = bound.1.max(offset.1);
            let clip = (left, top, (bound.0 + bound.2).min(offset.0 + branch.0.0) - left,
                (bound.1 + bound.3).min(offset.1 + branch.0.1) - top);
            child.viewport(branch, offset, clip);
        }
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
        let Some(old) = old.downcast_ref::<ContentChildren>() else {return;};
        for (height, previous) in self.heights.iter_mut().zip(&old.heights) {*height = *previous;}
        self.spacing = old.spacing;
        self.anchor = None;
        let total = self.total();
        let range = if self.offset == Offset::End && old.showing.end == old.total() {
            total.saturating_sub(20)..total
        } else if old.showing.is_empty() {0..total.min(20)} else {
            let start = old.showing.start.min(total.saturating_sub(1));
            start..old.showing.end.min(total).max(start)
        };
        self.load(ctx, range);
        for index in 0..self.groups.len().min(old.groups.len()) {
            if self.selected[index] != old.selected[index] {continue;}
            for (child, previous) in self.children[self.groups[index].clone()].iter_mut()
                .zip(&old.children[old.groups[index].clone()]) {
                child.retain(ctx, previous.as_ref());
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum AdjustScrollEvent { Vertical {start: f32, end: f32}, Horizontal(f32) }

impl prism::events::Event for AdjustScrollEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children { *child.event = Some(self.clone()); }
    }
}

