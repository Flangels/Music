use std::path::PathBuf;

use anyhow::Result;
use ratatui::style::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileNaming {
    SongArtist,
    SongOnly,
}

impl FileNaming {
    pub fn label(self) -> &'static str {
        match self {
            Self::SongArtist => "Song - Artist",
            Self::SongOnly => "Song",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::SongArtist => Self::SongOnly,
            Self::SongOnly => Self::SongArtist,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlbumDirNaming {
    AlbumArtist,
    AlbumOnly,
}

impl AlbumDirNaming {
    pub fn label(self) -> &'static str {
        match self {
            Self::AlbumArtist => "Album - Artist",
            Self::AlbumOnly => "Album",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::AlbumArtist => Self::AlbumOnly,
            Self::AlbumOnly => Self::AlbumArtist,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiTheme {
    Cyan,
    Green,
    Magenta,
    Yellow,
    Blue,
    Red,
    White,
}

impl UiTheme {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cyan => "Голубой (Cyan)",
            Self::Green => "Зелёный (Green)",
            Self::Magenta => "Фиолетовый (Magenta)",
            Self::Yellow => "Жёлтый (Yellow)",
            Self::Blue => "Синий (Blue)",
            Self::Red => "Красный (Red)",
            Self::White => "Белый (White)",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Self::Cyan => Color::Cyan,
            Self::Green => Color::Green,
            Self::Magenta => Color::Magenta,
            Self::Yellow => Color::Yellow,
            Self::Blue => Color::Blue,
            Self::Red => Color::Red,
            Self::White => Color::White,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Cyan => Self::Green,
            Self::Green => Self::Magenta,
            Self::Magenta => Self::Yellow,
            Self::Yellow => Self::Blue,
            Self::Blue => Self::Red,
            Self::Red => Self::White,
            Self::White => Self::Cyan,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Cyan => Self::White,
            Self::Green => Self::Cyan,
            Self::Magenta => Self::Green,
            Self::Yellow => Self::Magenta,
            Self::Blue => Self::Yellow,
            Self::Red => Self::Blue,
            Self::White => Self::Red,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLang {
    Ru,
    En,
}

impl UiLang {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ru => "Русский",
            Self::En => "English",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Ru => Self::En,
            Self::En => Self::Ru,
        }
    }

    pub fn is_en(self) -> bool {
        matches!(self, Self::En)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub track_naming: FileNaming,
    pub album_naming: FileNaming,
    pub album_dir_naming: AlbumDirNaming,
    pub number_album_tracks: bool,
    pub theme: UiTheme,
    pub lang: UiLang,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            track_naming: FileNaming::SongArtist,
            album_naming: FileNaming::SongArtist,
            album_dir_naming: AlbumDirNaming::AlbumArtist,
            number_album_tracks: false,
            theme: UiTheme::Cyan,
            lang: UiLang::Ru,
        }
    }
}

impl AppConfig {
    pub fn path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        let base = std::env::var_os("APPDATA").map(PathBuf::from);
        #[cfg(not(target_os = "windows"))]
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));

        base.map(|dir| dir.join("music-search").join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_string_pretty(self)?;
        std::fs::write(path, data)?;
        Ok(())
    }
}
