use anyhow::Result;
use async_trait::async_trait;
use crate::models::{Album, AlbumTrack, Provider, SearchItem, Track};

#[async_trait]
pub trait MusicProvider: Send + Sync {
    fn provider(&self) -> Provider;
    fn configured(&self) -> bool;
    fn status(&self) -> String;
    async fn search_tracks(&self, query: &str) -> Result<Vec<Track>>;
    async fn search_albums(&self, query: &str) -> Result<Vec<Album>>;
    async fn search_playlists(&self, _query: &str) -> Result<Vec<Album>> {
        Ok(vec![])
    }
    async fn get_album_tracks(&self, _album_id: &str) -> Result<Vec<AlbumTrack>> {
        Ok(vec![])
    }
    async fn download_track(&self, _track_id: &str) -> Result<(Vec<u8>, &'static str)> {
        Err(anyhow::anyhow!(
            "Скачивание поддерживается только для SoundCloud"
        ))
    }
    async fn resolve_url(&self, _url: &str) -> Result<Option<SearchItem>> {
        Ok(None)
    }
}

pub(crate) fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

pub mod spotify;
pub mod apple_music;
pub mod soundcloud;
pub mod yandex;
pub mod itunes;
pub mod deezer;
pub mod youtube_music;
