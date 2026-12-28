//! How the arrow on the screen looks.

use serde::{Deserialize, Serialize, de::IgnoredAny};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// Settings from before version 0.6 can have a color and a shape. They have no effect any more.
    #[serde(skip_serializing)]
    pub color: IgnoredAny,
    #[serde(skip_serializing)]
    pub shape: IgnoredAny,
    /// 1 is the normal size.
    pub size: f64,
    /// Otherwise the arrow shows only while Lucilius Jr. is in use.
    pub always_visible: bool,
    /// Whether the top bar shows what Lucilius Jr. is doing.
    pub top_bar_icon: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            color: IgnoredAny,
            shape: IgnoredAny,
            size: 1.0,
            always_visible: false,
            top_bar_icon: true,
        }
    }
}
