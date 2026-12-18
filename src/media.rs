pub use maverick_os::{Data, Image, Media};
use prism::{Context, events::Event};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Gif {
    pub id: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub preview: String,
}

impl Gif {
    pub fn pasted_url(text: &str) -> Option<String> {
        let text = text.trim();
        if text.chars().any(char::is_whitespace) {return None;}
        let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"))?;
        let (host, path) = rest.split_once('/')?;
        let path = path.split(['?', '#']).next()?;
        if path.to_ascii_lowercase().ends_with(".gif") {return Some(text.into());}
        if matches!(host.to_ascii_lowercase().as_str(), "giphy.com" | "www.giphy.com" | "i.giphy.com" | "media.giphy.com") {
            let id = if path.starts_with("media/") {path.split('/').nth(1)?}
                else {path.trim_end_matches('/').rsplit('/').next()?.rsplit('-').next()?};
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Some(format!("https://media.giphy.com/media/{id}/giphy.gif"));
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
pub enum SendEvent {Data(Data), Gif(Gif)}

/// A picked attachment is a local draft until the composer emits `SendEvent`.
#[derive(Debug, Clone)]
pub struct AttachmentEvent(pub SendEvent);

impl Event for AttachmentEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

impl Event for SendEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [prism::events::ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}
