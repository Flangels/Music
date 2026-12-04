use std::path::PathBuf;

use anyhow::Result;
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub track_naming: FileNaming,
    pub album_naming: FileNaming,
    pub album_dir_naming: AlbumDirNaming,
    pub number_album_tracks: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            track_naming: FileNaming::SongArtist,
            album_naming: FileNaming::SongArtist,
            album_dir_naming: AlbumDirNaming::AlbumArtist,
            number_album_tracks: false,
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
