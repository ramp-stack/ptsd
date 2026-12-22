use prism::Context;
use prism::drawable::{Area, Component, Drawable, Layout};
use prism::events::{
    DynEvent, Key, KeyboardEvent, KeyboardState, MouseButton, MouseEvent, MouseState, OnEvent,
    OnChange, Timer, WindowEvent, on_change, on_event,
};
use uuid::Uuid;
use std::time::{Duration, Instant};


use crate::events as event;
use crate::layout::{Column, Offset, Padding, ScrollAnchor, Size, Stack};
use crate::navigation::NavigationChanged;

/// Buttons react to presses; scroll containers decide when a press is a tap.
#[derive(Debug, Component, Clone)]
#[events(MouseEvent, WindowEvent, event::Press)]
pub struct Button<D: Drawable + Clone>(Stack, pub D, #[skip] bool, #[skip] Press);
impl<D: Drawable + Clone> Button<D> {
    pub fn new(child: D) -> Self {Self(Stack::default(), child, false, Press::default())}
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<MouseEvent> for Button<D> {
    fn on(&mut self, ctx: &mut Context, mouse: MouseEvent) -> Vec<Box<dyn DynEvent>> {
        match mouse.state {
            MouseState::Pressed(MouseButton::Left) if mouse.position.is_some() => {
                self.3.clear();
                self.2 = true;
                return prism::events![event::Button::Pressed(true)];
            }
            MouseState::Released(MouseButton::Left) => {
                self.3.clear();
                let pressed = std::mem::take(&mut self.2);
                if pressed && mouse.position.is_some() {
                    return prism::events![event::Button::Pressed(false)];
                }
                return prism::events![event::Button::Hover(false)];
            }
            MouseState::ZoomStarted => {
                self.2 = false;
                self.3.clear();
                return prism::events![event::Button::Hover(false), mouse];
            }
            MouseState::Moved if !ctx.window.is_mobile => {
                return prism::events![event::Button::Hover(mouse.position.is_some())];
            }
            _ => {}
        }
        prism::events![mouse]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<WindowEvent> for Button<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: WindowEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(incoming, WindowEvent::Focused(false)) {
            self.2 = false;
            self.3.clear();
            return prism::events![event::Button::Hover(false), incoming];
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Press> for Button<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::Press) -> Vec<Box<dyn DynEvent>> {
        match incoming {
            event::Press::Pending {id, position} => {
                self.3.pending(id, position);
                self.2 = false;
                if position.is_some() {return vec![];}
            }
            event::Press::Cancel(id) if self.3.cancel(id) => {
                self.2 = false;
                return prism::events![event::Button::Hover(false), incoming];
            }
            _ => {}
        }
        prism::events![incoming]
    }
}

#[derive(Debug, Component, Clone)]
#[events(KeyboardEvent)]
pub struct NumericalInput<D: Drawable + Clone>(Stack, pub D);
impl<D: Drawable + Clone> NumericalInput<D> {
    pub fn new(child: D) -> Self {Self(Stack::default(), child)}
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<KeyboardEvent> for NumericalInput<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: KeyboardEvent) -> Vec<Box<dyn DynEvent>> {
        if incoming.state == KeyboardState::Pressed {
            match &incoming.key {
                Key::Delete | Key::Backspace => {
                    return prism::events![event::NumericalInput::Delete];
                }
                Key::Character(text) => {
                    if let Some(ch) = text.chars().next() {
                        if ch.is_ascii_digit() {return prism::events![event::NumericalInput::Digit(ch)]}
                        if matches!(ch, '.' | '/' | ':') {
                            return prism::events![event::NumericalInput::Char(ch)];
                        }
                    }
                }
                _ => {}
            }
        }
        prism::events![incoming]
    }
}

#[derive(Debug, Component, Clone)]
#[events(MouseEvent, WindowEvent, event::Selectable, event::Press)]
pub struct Selectable<D: Drawable + Clone>(
    Stack, pub D, #[skip] Uuid, #[skip] Uuid, #[skip] Press,
);
impl<D: Drawable + Clone> Selectable<D> {
    pub fn new(child: D, group_id: Uuid) -> Self {
        Self(Stack::default(), child, Uuid::new_v4(), group_id, Press::default())
    }

    pub fn select(&self, ctx: &mut Context) {
        ctx.emit(event::Selectable::Pressed(self.2.to_string(), self.3.to_string()));
    }

    pub fn id(&self) -> Uuid {self.2}
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<MouseEvent> for Selectable<D> {
    fn on(&mut self, ctx: &mut Context, incoming: MouseEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(incoming.state, MouseState::Pressed(_) | MouseState::Released(_)) {self.4.clear();}
        if let MouseEvent {position: Some(_), state: MouseState::Pressed(MouseButton::Left)} = incoming {
            self.select(ctx);
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Press> for Selectable<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::Press) -> Vec<Box<dyn DynEvent>> {
        match incoming {
            event::Press::Pending {id, position} => self.4.pending(id, position),
            event::Press::Commit(_) | event::Press::ScrollPending {..} => {},
            event::Press::Claim(_) => {}
            event::Press::Cancel(id) => {self.4.cancel(id);}
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<WindowEvent> for Selectable<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: WindowEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(incoming, WindowEvent::Focused(false)) {self.4.clear();}
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Selectable> for Selectable<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::Selectable) -> Vec<Box<dyn DynEvent>> {
        if let event::Selectable::Pressed(id, group_id) = &incoming && *group_id == self.3.to_string() {
            return prism::events![event::Selectable::Selected(*id == self.2.to_string())];
        }
        prism::events![incoming]
    }
}

#[derive(Debug, Component, Clone)]
#[events(MouseEvent, WindowEvent, event::Press)]
pub struct Slider<D: Drawable + Clone>(Stack, pub D, #[skip] bool, #[skip] Press);
impl<D: Drawable + Clone> Slider<D> {
    pub fn new(child: D) -> Self {Self(Stack::default(), child, false, Press::default())}
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<MouseEvent> for Slider<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: MouseEvent) -> Vec<Box<dyn DynEvent>> {
        match (incoming.state, incoming.position) {
            (MouseState::Pressed(MouseButton::Left), Some((x, _))) => {
                self.3.clear();
                self.2 = true;
                prism::events![event::Slider::Start(x)]
            }
            (MouseState::Released(MouseButton::Left) | MouseState::ZoomStarted, _) => {
                self.2 = false;
                self.3.clear();
                prism::events![incoming]
            }
            (MouseState::Scroll(..) | MouseState::Moved, Some((x, _))) if self.2 => {
                prism::events![event::Slider::Moved(x)]
            }
            _ => prism::events![incoming],
        }
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Press> for Slider<D> {
    fn on(&mut self, ctx: &mut Context, incoming: event::Press) -> Vec<Box<dyn DynEvent>> {
        match incoming {
            event::Press::Pending {id, position} => {
                self.3.pending(id, position);
                if let Some((x, _)) = self.3.commit(id) {
                    self.2 = true;
                    ctx.emit(event::Press::Claim(id));
                    return prism::events![event::Slider::Start(x)];
                }
            }
            event::Press::ScrollPending {position, id} => {
                if position.is_some() {ctx.emit(event::Press::Claim(id));}
            }
            event::Press::Commit(_) | event::Press::Claim(_) => {}
            event::Press::Cancel(id) => if self.3.cancel(id) {self.2 = false;},
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<WindowEvent> for Slider<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: WindowEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(incoming, WindowEvent::Focused(false)) {self.2 = false; self.3.clear();}
        prism::events![incoming]
    }
}

#[derive(Debug, Component, Clone)]
#[events(event::Selectable, event::TextInput, MouseEvent, KeyboardEvent, WindowEvent, event::Press)]
pub struct TextInput<D: Drawable + Clone>(Stack, pub D, #[skip] bool, #[skip] Press);
impl<D: Drawable + Clone> TextInput<D> {
    pub fn new(child: D, focused: bool) -> Selectable<Self> {
        Selectable::new(
            TextInput(Stack::default(), child, focused, Press::default()),
            uuid::uuid!("123e4567-e89b-12d3-a456-426614174000"),
        )
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Selectable> for TextInput<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::Selectable) -> Vec<Box<dyn DynEvent>> {
        if let event::Selectable::Selected(selected) = incoming {
            if self.2 == selected {return prism::events![incoming];}
            self.2 = selected;
            return prism::events![event::TextInput::Focused(selected), incoming];
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::TextInput> for TextInput<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::TextInput) -> Vec<Box<dyn DynEvent>> {
        if let event::TextInput::Focused(focused) = incoming {
            if self.2 == focused {return vec![];}
            self.2 = focused;
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<MouseEvent> for TextInput<D> {
    fn on(&mut self, ctx: &mut Context, mouse: MouseEvent) -> Vec<Box<dyn DynEvent>> {
        let mobile = ctx.window.is_mobile;
        if matches!(mouse.state, MouseState::Pressed(_) | MouseState::Released(_)) {self.3.clear();}
        let mut events: Vec<Box<dyn DynEvent>> = vec![];
        match mouse.state {
            MouseState::Pressed(MouseButton::Left) if mouse.position.is_some() => {
                if !self.2 {
                    self.2 = true;
                    events.push(Box::new(event::TextInput::Focused(true)));
                }
            }
            MouseState::Pressed(MouseButton::Left) if mouse.position.is_none() && !mobile => {
                if self.2 {
                    self.2 = false;
                    events.push(Box::new(event::TextInput::Focused(false)));
                }
            }
            MouseState::Moved | MouseState::Scroll(..) if !mobile && !self.2 => {
                events.push(Box::new(event::TextInput::Hover(mouse.position.is_some())));
            }
            _ => {}
        }
        events.push(Box::new(mouse));
        events
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Press> for TextInput<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::Press) -> Vec<Box<dyn DynEvent>> {
        match incoming {
            event::Press::Pending {id, position} => self.3.pending(id, position),
            event::Press::Commit(_) | event::Press::ScrollPending {..} => {},
            event::Press::Claim(_) => {}
            event::Press::Cancel(id) => {self.3.cancel(id);}
        }
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<WindowEvent> for TextInput<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: WindowEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(incoming, WindowEvent::Focused(false)) {self.3.clear();}
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<KeyboardEvent> for TextInput<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: KeyboardEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(incoming.state, KeyboardState::Pressed | KeyboardState::Repeated) {
            let key = incoming.key.clone();
            if !self.2 {return vec![];}
            return prism::events![incoming, event::TextInput::Edited(key)];
        }
        prism::events![incoming]
    }
}

#[derive(Debug, Component)]
#[events(event::Scrollable, MouseEvent, WindowEvent, event::Press, NavigationChanged)]
pub struct Scrollable<D: Drawable + Clone>(ScrollLayout, pub D, #[skip] DeferredPress, #[skip] Timer);

impl<D: Drawable + Clone> Clone for Scrollable<D> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), self.1.clone(), DeferredPress::default(), Timer::default())
    }
}

impl<D: Drawable + Clone> Scrollable<D> {
    pub fn scroll(&self) -> f32 {self.0.column.scroll()}
    pub fn set_scroll(&mut self, offset: f32) {
        self.stop();
        self.0.column.set_scroll(offset);
    }
    pub fn adjust_scroll(&mut self, delta: f32) {
        self.stop();
        self.0.column.adjust_scroll(delta);
    }

    fn stop(&mut self) {
        self.0.drag.stop();
        self.3.cancel();
    }

    fn schedule(&mut self) {
        if !self.0.drag.down || self.0.drag.pending == 0.0 {self.3.cancel();}
        // Preserve an armed deadline even when touches arrive more frequently.
        else if !self.3.is_active() {self.3.reset(Duration::from_millis(8));}
    }

    pub fn new(child: D) -> Self {
        let layout = Column::new(
            0.0, Offset::Start, Size::Fit, Padding::default(), Some(ScrollAnchor::Start),
        );
        Self(ScrollLayout::new(layout), child, DeferredPress::default(), Timer::default())
    }

    pub fn end(child: D) -> Self {
        let layout = Column::new(
            0.0, Offset::Start, Size::Fit, Padding::default(), Some(ScrollAnchor::End),
        );
        Self(ScrollLayout::new(layout), child, DeferredPress::default(), Timer::default())
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Scrollable> for Scrollable<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: event::Scrollable) -> Vec<Box<dyn DynEvent>> {
        let event::Scrollable::ScrollTo(y) = incoming;
        self.set_scroll(y);
        prism::events![incoming]
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<MouseEvent> for Scrollable<D> {
    fn on(&mut self, ctx: &mut Context, incoming: MouseEvent) -> Vec<Box<dyn DynEvent>> {
        let time = Instant::now();
        self.0.drag.sync(self.0.column.scroll());
        match incoming.state {
            MouseState::Pressed(MouseButton::Left) | MouseState::ScrollStarted => {
                self.stop();
                if ctx.window.is_mobile && incoming.position.is_some() {self.0.drag.begin();}
            }
            MouseState::Released(MouseButton::Left) | MouseState::ScrollEnded => {
                // Finish at the visible offset; never snap to the finger on release.
                self.stop();
            }
            MouseState::ZoomStarted | MouseState::Zoom(_) | MouseState::ZoomEnded => self.stop(),
            _ => if incoming.position.is_none() {self.stop();},
        }
        let mut events = self.2.mouse(ctx.window.is_mobile, incoming);
        for incoming in &events {
            if let Some(event::Press::Cancel(id)) = incoming.downcast_ref() {
                ctx.emit(event::Press::Cancel(*id));
            }
        }
        if !self.2.claimed() {
            for incoming in &events {
                if let Some(MouseEvent {state: MouseState::Scroll(_, y), position: Some(_)}) =
                    incoming.downcast_ref() {
                    let delta = if self.0.drag.down {self.0.drag.follow(*y, time)} else {*y};
                    self.0.column.adjust_scroll(delta);
                    self.0.drag.applied(self.0.column.scroll());
                }
            }
            events.retain(|event| !matches!(event.downcast_ref::<MouseEvent>(),
                Some(MouseEvent {state: MouseState::Scroll(..), ..})));
        }
        self.schedule();
        events
    }
}

#[on_change(self.3.next())]
impl<D: Drawable + Clone> OnChange<()> for Scrollable<D> {
    fn on_change(&mut self, _ctx: &mut Context, _: ()) {
        // Wake the existing redraw path. Layout samples the motion at the time
        // it is actually used, avoiding an 8 ms timer / display refresh beat.
        self.schedule();
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<event::Press> for Scrollable<D> {
    fn on(&mut self, ctx: &mut Context, incoming: event::Press) -> Vec<Box<dyn DynEvent>> {
        match &incoming {
            event::Press::Pending {position, ..} => {
                self.stop();
                if ctx.window.is_mobile && position.is_some() {self.0.drag.begin();}
            }
            event::Press::ScrollPending {..} => self.stop(),
            event::Press::Commit(_) => self.stop(),
            _ => {}
        }
        let events = self.2.press(incoming);
        // A child's claim owns the raw gesture. A Cancel emitted by our own
        // scroll recognition must not discard the newly accumulated distance.
        if self.2.claimed() {self.stop();}
        events
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<WindowEvent> for Scrollable<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: WindowEvent) -> Vec<Box<dyn DynEvent>> {
        let mut events = Vec::new();
        if matches!(incoming, WindowEvent::Focused(false) | WindowEvent::Resized(_)) {self.stop();}
        if matches!(incoming, WindowEvent::Focused(false) | WindowEvent::Resized(_))
            && let Some(cancel) = self.2.cancel() {
            events.push(Box::new(cancel) as Box<dyn DynEvent>);
        }
        events.push(Box::new(incoming));
        events
    }
}

#[on_event]
impl<D: Drawable + Clone> OnEvent<NavigationChanged> for Scrollable<D> {
    fn on(&mut self, _ctx: &mut Context, incoming: NavigationChanged) -> Vec<Box<dyn DynEvent>> {
        let mut events = Vec::new();
        self.stop();
        if let Some(cancel) = self.2.cancel() {events.push(Box::new(cancel) as Box<dyn DynEvent>);}
        events.push(Box::new(incoming));
        events
    }
}

#[derive(Debug, Clone)]
struct ScrollLayout {
    column: Column,
    drag: DragScroll,
}

impl ScrollLayout {
    fn new(column: Column) -> Self {Self {column, drag: DragScroll::default()}}
}

impl Layout for ScrollLayout {
    fn request_width(&mut self, children: Vec<(f32, f32)>) -> (f32, f32) {
        self.column.request_width(children)
    }
    fn assign_width(&mut self, width: f32) -> Vec<f32> {self.column.assign_width(width)}
    fn request_height(&mut self, width: f32, children: Vec<(f32, f32)>) -> (f32, f32) {
        self.column.request_height(width, children)
    }
    fn layout(&mut self, size: (f32, f32)) -> Vec<Area> {
        self.drag.sync(self.column.scroll());
        let delta = self.drag.advance(Instant::now());
        if delta != 0.0 {
            self.column.adjust_scroll(delta);
            self.drag.applied(self.column.scroll());
        }
        let areas = self.column.layout(size);
        self.drag.sync(self.column.scroll());
        areas
    }
}

/// Ease toward the drag target between touch callbacks, after tap arbitration.
#[derive(Debug, Default)]
struct DragScroll {
    down: bool,
    pending: f32,
    velocity: f32,
    updated: Option<Instant>,
    expected: Option<f32>,
}

impl Clone for DragScroll {
    fn clone(&self) -> Self {Self::default()}
}

impl DragScroll {
    fn stop(&mut self) {*self = Self::default();}
    fn begin(&mut self) {self.stop(); self.down = true;}

    fn sync(&mut self, scroll: f32) {
        // Column clamps during layout. Do not keep an invisible backlog at an
        // edge: reversing the finger should move the content immediately.
        if self.expected.take().is_some_and(|expected| expected != scroll) {
            self.pending = 0.0;
            self.velocity = 0.0;
            self.updated = None;
        }
    }

    fn applied(&mut self, scroll: f32) {self.expected = Some(scroll);}

    fn follow(&mut self, delta: f32, time: Instant) -> f32 {
        if !self.down || !delta.is_finite() {return 0.0;}
        // Advance the old target first. A newly arrived sample cannot move the
        // content instantly or borrow time from an idle pause.
        let step = self.advance(time);
        self.pending += delta;
        if self.pending * self.velocity < 0.0 {self.velocity = 0.0;}
        step
    }

    fn advance(&mut self, time: Instant) -> f32 {
        if !self.down {return 0.0;}
        let elapsed = self.updated.map(|previous| time.saturating_duration_since(previous).as_secs_f32())
            .unwrap_or(0.0);
        if self.updated.is_none_or(|previous| time >= previous) {self.updated = Some(time);}
        let before = self.pending;
        if before.abs() <= 0.02 {
            self.pending = 0.0;
            self.velocity = 0.0;
        } else if elapsed > 0.0 {
            // Exact critically damped motion toward the current target. Speed
            // remains continuous when input arrives in uneven batches. Cap a
            // stalled update so resuming never flushes the entire lag at once.
            let elapsed = elapsed.min(0.032);
            let response = 54.0;
            let decay = (-response * elapsed).exp();
            let carry = response * before - self.velocity;
            let remaining = (before + carry * elapsed) * decay;
            self.velocity = (self.velocity + response * carry * elapsed) * decay;
            if before * remaining <= 0.0 || remaining.abs() <= 0.02 {
                self.pending = 0.0;
                self.velocity = 0.0;
            } else {self.pending = remaining;}
        }
        before - self.pending
    }
}

#[derive(Debug, Default, Clone)]
pub struct Press {
    captured: Option<(Uuid, Option<(f32, f32)>)>,
}

impl Press {
    pub fn pending(&mut self, id: Uuid, position: Option<(f32, f32)>) {
        self.captured = position.map(|position| (id, Some(position)));
    }

    pub fn commit(&mut self, id: Uuid) -> Option<(f32, f32)> {
        let (captured, position) = self.captured.as_mut()?;
        if *captured != id {return None}
        position.take()
    }

    pub fn cancel(&mut self, id: Uuid) -> bool {
        if self.captured.is_some_and(|(captured, _)| captured == id) {
            self.clear();
            true
        } else {false}
    }

    pub fn clear(&mut self) {self.captured = None;}
}

/// Gesture arbitration shared by vertical lists and horizontal media pickers.
/// No timeout can prove a tap: an unclaimed gesture commits only when it ends.
#[derive(Debug, Default)]
pub struct DeferredPress {
    target: Option<(Uuid, bool)>,
    gesture: Option<Gesture>,
    confirmed: bool,
    claimed_momentum: bool,
}

impl Clone for DeferredPress {
    // A cloned page is not participating in the original page's touch sequence.
    fn clone(&self) -> Self {Self::default()}
}

#[derive(Debug, Clone)]
struct Gesture {
    origin: (f32, f32),
    travel: (f32, f32),
    scroll: (f32, f32),
}

impl DeferredPress {
    const TAP_SLOP: f32 = 6.0;

    pub fn mouse(&mut self, mobile: bool, mut mouse: MouseEvent) -> Vec<Box<dyn DynEvent>> {
        let mut events: Vec<Box<dyn DynEvent>> = Vec::new();
        if let MouseState::ScrollMomentum(x, y) = mouse.state {
            if self.claimed_momentum {return events;}
            mouse.state = MouseState::Scroll(x, y);
        }
        if mouse.state == MouseState::ScrollStarted {self.claimed_momentum = false;}
        if matches!(mouse.state, MouseState::ZoomStarted | MouseState::Zoom(_) | MouseState::ZoomEnded) {
            if let Some(cancel) = self.cancel() {events.push(Box::new(cancel));}
            events.push(Box::new(mouse));
            return events;
        }
        // An ancestor already resolved this gesture. Bypass only its replayed
        // press, not later hardware input if a page changes before release.
        if std::mem::take(&mut self.confirmed)
            && mouse.state == MouseState::Pressed(MouseButton::Left)
        {
            return prism::events![mouse];
        }
        if mouse.state == MouseState::Pressed(MouseButton::Left) {
            if let Some(cancel) = self.cancel() {events.push(Box::new(cancel));}
            if let Some(position) = mouse.position {
                let id = Uuid::new_v4();
                self.begin(id, position);
                events.push(Box::new(event::Press::Pending {id, position: Some(position)}));
                return events;
            }
        }

        // A slider can explicitly claim a pending gesture. Ordinary buttons,
        // fields and rows cannot steal a gesture while scrolling is undecided.
        if self.claimed() {
            if mouse.state == MouseState::Released(MouseButton::Left) {
                // Releasing the control must not transfer its inertial tail to the page.
                self.claimed_momentum = mobile;
                self.target = None;
                self.gesture = None;
            }
            return prism::events![mouse];
        }

        if matches!(mouse.state, MouseState::Moved | MouseState::Scroll(..)
            | MouseState::Released(MouseButton::Left))
            && let Some(gesture) = &mut self.gesture
        {
            if let Some((x, y)) = mouse.position {
                gesture.travel = (x - gesture.origin.0, y - gesture.origin.1);
            }
            let wheel = if let MouseState::Scroll(x, y) = mouse.state {
                gesture.scroll.0 += x;
                gesture.scroll.1 += y;
                x != 0.0 || y != 0.0
            } else {false};
            let slop = if mobile {8.0} else {Self::TAP_SLOP};
            let moved = gesture.travel.0.hypot(gesture.travel.1) > slop
                || gesture.scroll.0.hypot(gesture.scroll.1) > slop;
            // iOS reports even subpixel finger movement as Scroll. Accumulate it
            // without moving the list or activating a row until intent is clear.
            if (mouse.position.is_none() || moved || (!mobile && wheel))
                && let Some((id, _)) = self.target.take()
            {
                // Cancellation is sticky, even if the pointer returns to its origin.
                events.push(Box::new(event::Press::Cancel(id)));
                if matches!(mouse.state, MouseState::Scroll(..)) {
                    let (x, y) = gesture.scroll;
                    let distance = x.hypot(y);
                    // Consume the mobile recognition distance instead of replaying
                    // that withheld movement as a jump when scrolling first starts.
                    let scale = if mobile && distance > 0.0 {
                        ((distance - slop) / distance).max(0.0)
                    } else {1.0};
                    mouse.state = MouseState::Scroll(x * scale, y * scale);
                }
            }
            if mouse.state == MouseState::Released(MouseButton::Left) {
                if let Some((id, _)) = self.target.take() {
                    events.push(Box::new(event::Press::Commit(id)));
                    events.push(Box::new(MouseEvent {
                        position: Some(gesture.origin), state: MouseState::Pressed(MouseButton::Left),
                    }));
                    events.push(Box::new(mouse));
                }
                self.gesture = None;
            } else if self.target.is_none() && matches!(mouse.state, MouseState::Scroll(..)) {
                // Only the owning scroll container consumes this, not its controls.
                events.push(Box::new(mouse));
            }
            return events;
        }
        events.push(Box::new(mouse));
        events
    }

    fn begin(&mut self, id: Uuid, position: (f32, f32)) {
        self.target = Some((id, false));
        self.gesture = Some(Gesture {origin: position, travel: (0.0, 0.0), scroll: (0.0, 0.0)});
    }

    pub fn press(&mut self, incoming: event::Press) -> Vec<Box<dyn DynEvent>> {
        let mut events: Vec<Box<dyn DynEvent>> = Vec::new();
        match incoming {
            event::Press::Pending {id, position} | event::Press::ScrollPending {id, position} => {
                if let Some(cancel) = self.cancel() {events.push(Box::new(cancel));}
                if let Some(position) = position {self.begin(id, position);}
            }
            event::Press::Commit(id) | event::Press::Cancel(id) => {
                if self.target.is_some_and(|(target, _)| target == id) {
                    self.target = None;
                    self.gesture = None;
                    self.confirmed = matches!(incoming, event::Press::Commit(_));
                }
            }
            event::Press::Claim(id) => {
                if let Some((target, claimed)) = self.target.as_mut() && *target == id {
                    *claimed = true;
                }
            }
        }
        events.push(Box::new(incoming));
        events
    }

    pub fn cancel(&mut self) -> Option<event::Press> {
        self.confirmed = false;
        self.claimed_momentum = false;
        self.gesture = None;
        self.target.take().map(|(id, _)| event::Press::Cancel(id))
    }

    pub fn travel(&self) -> Option<(f32, f32)> {self.gesture.as_ref().map(|gesture| gesture.travel)}
    pub fn claimed(&self) -> bool {self.target.is_some_and(|(_, claimed)| claimed)}
}
