//! Selector presentation data and requests shared with native list controls.
use crate::avatar::AvatarContent;
use crate::icons::Icons;
use crate::Color;
use prism::Context;
use prism::events::{ChildEvent, Event};
use uuid::Uuid;

/// Presentation data for a selectable row, independent of application actions.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectorItem {
    pub title: String,
    pub subtitle: String,
    pub avatar: Option<AvatarContent>,
    pub secondary: Option<String>,
    pub badge: bool,
    pub flair: Option<(Icons, Color)>,
}
impl SelectorItem {
    pub fn plain(title: &str, subtitle: &str) -> Self {
        Self {title: title.into(), subtitle: subtitle.into(), avatar: None, secondary: None, badge: false, flair: None}
    }
}

#[derive(Clone, Debug)]
pub enum SelectionChange {Toggle(String), Select(SelectorItem, String)}

#[derive(Clone, Debug)]
pub struct SelectionEvent(pub Uuid, pub SelectionChange);
impl Event for SelectionEvent {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}
