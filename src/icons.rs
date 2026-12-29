//! Semantic icon identifiers shared by application data and design systems.
use crate::IconResources;
use serde::{Serialize, Deserialize};

macro_rules! icons {
    ($($variant:ident => $name:expr),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Icons {
            $($variant),*
        }

        impl Icons {
            pub fn map(icons: &mut IconResources) { $(icons.insert(Icons::$variant, $name);)* }
        }

        impl std::fmt::Display for Icons {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self { $(Icons::$variant => write!(f, $name),)* }
            }
        }
    };
}

icons! {
    Accounts => "accounts", Add => "add", AddUser => "add_user", AppStore => "app_store",
    Baby => "baby", Back => "back", Backspace => "backspace", Bitcoin => "bitcoin",
    Block => "block", Boot => "boot", Camera => "camera", Cancel => "cancel",
    CapslockOn => "capslock_on", Capslock => "capslock", Check => "check", Checkmark => "checkmark",
    Close => "close", Copy => "copy", Credential => "credential", Delete => "delete",
    Discord => "discord", Door => "door", DownArrow => "down_arrow", Down => "down", Edit => "edit",
    Emoji => "emoji", Error => "error", Explore => "explore", Facebook => "facebook",
    Forward => "forward", Gif => "gif", Group => "group", Heart => "heart", Home => "home",
    Infinite => "infinite", Info => "info", Instagram => "instagram", Keyboard => "keyboard",
    Left => "left", Link => "link", Megaphone => "megaphone", Messages => "messages",
    Microphone => "microphone", Monitor => "monitor", Notification => "notification",
    Paste => "paste", PelicanUI => "pelican_ui", Photos => "photos", Play => "play",
    PlayStore => "play_store", Profile => "profile", QrCode => "qr_code",
    RadioFilled => "radio_filled", Radio => "radio", Right => "right", Scan => "scan",
    Search => "search", Send => "send", Senior => "senior", Settings => "settings",
    Sticker => "sticker", Unblock => "unblock", Unboot => "unboot", Unchecked => "unchecked",
    Up => "up", Wallet => "wallet", Warning => "warning", X => "x",
    Leave => "leave", Capture => "capture",
    Mute => "mute", Unmute => "unmute",
    Report => "report", Envelope => "envelope", ChangeUser => "change_user",
    RemoveUser => "remove_user",
}
