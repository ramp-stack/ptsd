//! Events shared by editable controls and their controllers.
use prism::Context;
use prism::events::Event;
use uuid::Uuid;

use crate::media::SendEvent;

#[derive(Debug, Clone)]
pub struct ComposerDraft {
    pub id: Uuid,
    pub text: String,
    pub attachments: Vec<(Uuid, SendEvent)>,
    pub preparing: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageBarEvent {Panel(Panel), Hide, Paste, Remove(Uuid), Capture}

impl Event for MessageBarEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(*self);}
    }
}
