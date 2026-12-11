//! Typed, UI-independent preferences. Persistence remains in the WPF adapter.
use std::{fmt, str::FromStr};

macro_rules! choices {
    ($name:ident, $default:ident, $($variant:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name { $($variant),+ }
        impl Default for $name { fn default() -> Self { Self::$default } }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$variant => stringify!($variant)),+ })
            }
        }
        impl FromStr for $name {
            type Err = PreferenceError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s { $(stringify!($variant) => Ok(Self::$variant)),+, _ => Err(PreferenceError::InvalidChoice) }
            }
        }
    };
}
choices!(Theme, Dark, Dark, Light, System);
choices!(Accent, Blue, Blue, Teal, Purple, Rose);
choices!(DockPosition, Bottom, Top, Bottom);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferenceError { InvalidChoice, InvalidOpacity, InvalidWidth }
impl fmt::Display for PreferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidChoice => "Unknown preference choice",
            Self::InvalidOpacity => "Dock opacity must be 65–100",
            Self::InvalidWidth => "Dock width must be 510–720",
        })
    }
}
impl std::error::Error for PreferenceError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preferences {
    pub theme: Theme,
    pub accent: Accent,
    pub dock_position: DockPosition,
    dock_opacity: u8,
    dock_width: u16,
    pub dock_compact: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self { theme: Theme::Dark, accent: Accent::Blue, dock_position: DockPosition::Bottom,
            dock_opacity: 93, dock_width: 510, dock_compact: false }
    }
}
impl Preferences {
    pub fn dock_opacity(&self) -> u8 { self.dock_opacity }
    pub fn dock_width(&self) -> u16 { self.dock_width }
    pub fn set_dock_opacity(&mut self, value: u8) -> Result<(), PreferenceError> {
        if !(65..=100).contains(&value) { return Err(PreferenceError::InvalidOpacity); }
        self.dock_opacity = value;
        Ok(())
    }
    pub fn set_dock_width(&mut self, value: u16) -> Result<(), PreferenceError> {
        if !(510..=720).contains(&value) { return Err(PreferenceError::InvalidWidth); }
        self.dock_width = value;
        Ok(())
    }
    // All fields are typed and allowlisted; strings originate only from enum variants.
    // Compatible output for the existing PowerShell preference schema.
    pub fn to_json(self) -> String {
        format!(
            "{{\"Theme\":\"{}\",\"Accent\":\"{}\",\"DockPosition\":\"{}\",\"DockOpacity\":{},\"DockWidth\":{},\"DockCompact\":{}}}",
            self.theme, self.accent, self.dock_position, self.dock_opacity, self.dock_width, self.dock_compact
        )
    }
    pub fn reset(&mut self) { *self = Self::default(); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_bounds_without_mutating_on_error() {
        let mut p = Preferences::default();
        assert!(p.set_dock_opacity(64).is_err());
        assert!(p.set_dock_width(721).is_err());
        assert_eq!(p.dock_opacity(), 93);
        assert_eq!(p.dock_width(), 510);
        p.set_dock_opacity(100).unwrap();
        p.set_dock_width(720).unwrap();
        assert_eq!(p.dock_opacity(), 100);
        assert_eq!(p.dock_width(), 720);
        p.reset();
        assert_eq!(p, Preferences::default());
    }
    #[test]
    fn compatible_schema() {
        let mut p = Preferences::default();
        p.theme = "Light".parse().unwrap();
        p.accent = "Teal".parse().unwrap();
        assert!("unexpected".parse::<Theme>().is_err());
        assert_eq!(p.to_json(), r#"{"Theme":"Light","Accent":"Teal","DockPosition":"Bottom","DockOpacity":93,"DockWidth":510,"DockCompact":false}"#);
    }
}
