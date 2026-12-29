//! How the arrow on the screen looks.

use serde::{Deserialize, Serialize, de::IgnoredAny};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorShape {
    #[default]
    Arrow,
    Pointer,
    Drop,
    Dot,
    Star,
    Heart,
}

impl CursorShape {
    pub const ALL: [Self; 6] =
        [Self::Arrow, Self::Pointer, Self::Drop, Self::Dot, Self::Star, Self::Heart];

    /// The name that the extension knows.
    pub fn name(self) -> &'static str {
        match self {
            Self::Arrow => "arrow",
            Self::Pointer => "pointer",
            Self::Drop => "drop",
            Self::Dot => "dot",
            Self::Star => "star",
            Self::Heart => "heart",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Arrow => "Arrow",
            Self::Pointer => "Mouse pointer",
            Self::Drop => "Drop",
            Self::Dot => "Dot",
            Self::Star => "Star",
            Self::Heart => "Heart",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// Settings from before version 0.6 can have a color. Now it is the accent color of the desktop.
    #[serde(skip_serializing)]
    pub color: IgnoredAny,
    /// 1 is the normal size.
    pub size: f64,
    pub shape: CursorShape,
    /// Otherwise the arrow shows only while Linux Buddy is in use.
    pub always_visible: bool,
    /// Whether the top bar shows what Linux Buddy is doing.
    pub top_bar_icon: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            color: IgnoredAny,
            size: 1.0,
            shape: CursorShape::Arrow,
            always_visible: false,
            top_bar_icon: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_the_same_names_in_the_settings_file_and_in_the_extension() {
        let extension = include_str!("../extension/look.js");
        for shape in CursorShape::ALL {
            let stored = serde_json::to_string(&shape).unwrap();
            assert_eq!(stored.trim_matches('"'), shape.name());
            assert!(extension.contains(&format!("    {}(", shape.name())), "{shape:?}");
        }
    }
}
