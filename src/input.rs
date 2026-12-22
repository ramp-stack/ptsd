//! Events shared by editable controls and their controllers.
use prism::Context;
use prism::events::Event;
use uuid::Uuid;

use std::{any::Any, sync::Arc};

use crate::media::SendEvent;

pub type PreparedAttachment = Arc<dyn Any + Send + Sync>;
pub type PrepareFn = fn(&SendEvent) -> Option<PreparedAttachment>;

#[derive(Debug, Clone)]
pub struct ComposerDraft {
    pub text: String,
    pub attachments: Vec<(SendEvent, Option<PreparedAttachment>)>,
}

pub trait SendFn: FnMut(&mut Context, &mut ComposerDraft) -> Result<(), String> + dyn_clone::DynClone + 'static {}
impl<F: FnMut(&mut Context, &mut ComposerDraft) -> Result<(), String> + Clone + 'static> SendFn for F {}
dyn_clone::clone_trait_object!(SendFn);
impl std::fmt::Debug for dyn SendFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("SendFn")}
}

#[derive(Debug, Clone)]
pub enum TextInputEvent {
    Focus {id: Uuid},
    Blur {id: Uuid},
    Submit {id: Uuid},
    Changed {id: Uuid, value: String},
    Set {id: Uuid, value: String},
    Refresh {id: Uuid},
}

impl Event for TextInputEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {Emoji, Stickers, Gifs}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageBarEvent {
    Panel(Panel), Hide, Paste, Remove(Uuid), Capture,
    Error {id: Uuid, message: String}, DismissError(Uuid),
}

impl Event for MessageBarEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}
