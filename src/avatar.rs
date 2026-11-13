//! Avatar data and changing values shared independently of native rendering.
use media::{Image, ImageFormat, Pixel};
use image::{ImageBuffer, Rgba};
use base64::{engine::general_purpose, Engine as _};
use serde::de::{self, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::hash::{Hash, Hasher};
use crate::icons::Icons;

/// An avatar snapshot or an avatar supplied by a changing source.
#[derive(Clone)]
pub struct AvatarValue {
    content: AvatarContent,
    source: Option<Box<dyn AvatarSource>>,
}

impl AvatarValue {
    pub fn watch<S, L, F>(source: S, listen: L, value: F) -> Self
    where S: Clone + 'static, L: AsyncFnMut(&mut S) + Clone + 'static,
        F: FnMut(&S) -> AvatarContent + Clone + 'static,
    {
        let mut source = WatchedAvatar {source, listen, value};
        Self {content: source.value(), source: Some(Box::new(source))}
    }

    pub fn current(&mut self) -> AvatarContent {
        if let Some(source) = &mut self.source {self.content = source.value();}
        self.content.clone()
    }

    pub fn set_content(&mut self, content: AvatarContent) {self.content = content;}

    pub async fn changed(&mut self) -> AvatarContent {
        let Some(source) = &mut self.source else {return std::future::pending().await};
        loop {
            let content = source.value();
            if content != self.content {return content;}
            source.next().await;
        }
    }
}
impl From<AvatarContent> for AvatarValue {
    fn from(content: AvatarContent) -> Self {Self {content, source: None}}
}
impl fmt::Debug for AvatarValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AvatarValue").field("content", &self.content).finish_non_exhaustive()
    }
}
trait AvatarSource {
    fn value(&mut self) -> AvatarContent;
    fn next(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + '_>>;
    fn clone_box(&self) -> Box<dyn AvatarSource>;
}
impl Clone for Box<dyn AvatarSource> {
    fn clone(&self) -> Self {self.as_ref().clone_box()}
}
#[derive(Clone)]
struct WatchedAvatar<S, L, F> {source: S, listen: L, value: F}
impl<S, L, F> AvatarSource for WatchedAvatar<S, L, F>
where S: Clone + 'static, L: AsyncFnMut(&mut S) + Clone + 'static,
    F: FnMut(&S) -> AvatarContent + Clone + 'static,
{
    fn value(&mut self) -> AvatarContent {(self.value)(&self.source)}
    fn next(&mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin((self.listen)(&mut self.source))
    }
    fn clone_box(&self) -> Box<dyn AvatarSource> {Box::new(self.clone())}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AvatarContent {
    Icon(Icons, AvatarIconStyle),
    Image(Image),
}

impl Hash for AvatarContent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Icon(icon, style) => {icon.hash(state); style.hash(state);}
            Self::Image(image) => {
                // AIR signs before serialization and verifies after decoding.
                // Hash the same thumbnail we transmit, not the original photo.
                let image = Self::thumbnail(image);
                image.dimensions.hash(state);
                image.as_ref().hash(state);
            }
        }
    }
}

impl Default for AvatarContent {
    fn default() -> Self {AvatarContent::Icon(Icons::Profile, AvatarIconStyle::Secondary)}
}

impl AvatarContent {
    pub fn icon(icon: Icons, style: AvatarIconStyle) -> Self {AvatarContent::Icon(icon, style)}

    pub fn image(image: Image) -> Self {AvatarContent::Image(Self::thumbnail(&image))}

    pub fn from_string(s: &str) -> Self {
        match general_purpose::STANDARD.decode(s).ok()
            .and_then(|bytes| Image::read(bytes.as_slice()).ok()) {
            Some(image) => Self::Image(Self::thumbnail(&image)),
            None => Self::Icon(Icons::Profile, AvatarIconStyle::Secondary),
        }
    }

    pub fn get_image(&self) -> Option<String> {
        let AvatarContent::Image(image) = self else { return None };
        let mut bytes = Vec::new();
        Self::thumbnail(image).write(&mut bytes, ImageFormat::Png).unwrap();
        Some(general_purpose::STANDARD.encode(bytes))
    }

    fn thumbnail(image: &Image) -> Image {
        let (width, height) = image.dimensions;
        if width <= 256 && height <= 256 {return image.clone();}
        // imageops::thumbnail uses exact dimensions, so scale both axes together.
        let scale = 256.0 / width.max(height) as f64;
        let dimensions = (
            ((width as f64 * scale).round() as u32).max(1),
            ((height as f64 * scale).round() as u32).max(1),
        );
        let image = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, image.as_ref()).unwrap();
        let image = image::imageops::thumbnail(&image, dimensions.0, dimensions.1);
        let pixels = image.pixels().map(|pixel| {
            let [red, green, blue, alpha] = pixel.0;
            Pixel {red, green, blue, alpha}
        }).collect();
        Image::new(image.dimensions(), pixels)
    }
}

impl Serialize for AvatarContent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            AvatarContent::Icon(icon, style) => map.serialize_entry("Icon", &(icon, style))?,
            AvatarContent::Image(_) => map.serialize_entry("Image", &self.get_image().unwrap())?,
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for AvatarContent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(AvatarContentVisitor)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum AvatarIconStyle {
    Primary,
    Secondary,
    Brand,
    Success,
    Warning,
    Danger,
}

struct AvatarContentVisitor;

impl<'de> Visitor<'de> for AvatarContentVisitor {
    type Value = AvatarContent;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("AvatarContent")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<AvatarContent, M::Error> {
        match map.next_key::<String>()?.as_deref() {
            Some("Icon") => {
                let (icon, style) = map.next_value()?;
                Ok(AvatarContent::Icon(icon, style))
            }
            Some("Image") => {
                let encoded = map.next_value::<String>()?;
                let bytes = general_purpose::STANDARD.decode(encoded).map_err(de::Error::custom)?;
                let image = Image::read(bytes.as_slice()).map_err(de::Error::custom)?;
                Ok(AvatarContent::Image(image))
            }
            Some(other) => Err(de::Error::unknown_field(other, &["Icon", "Image"])),
            None => Err(de::Error::custom("empty AvatarContent")),
        }
    }
}
