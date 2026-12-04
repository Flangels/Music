use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use super::MusicProvider;
use crate::models::*;

pub struct ITunes {
    client: Client,
}

impl ITunes {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[derive(Deserialize)]
struct Resp {
    #[serde(default)]
    results: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    track_id: Option<u64>,
    track_name: Option<String>,
    artist_id: Option<u64>,
    artist_name: Option<String>,
    artist_view_url: Option<String>,
    collection_id: Option<u64>,
    collection_name: Option<String>,
    collection_view_url: Option<String>,
    track_view_url: Option<String>,
    preview_url: Option<String>,
    artwork_url100: Option<String>,
    release_date: Option<String>,
    track_time_millis: Option<u64>,
    track_number: Option<u32>,
    disc_number: Option<u32>,
    track_count: Option<u32>,
    primary_genre_name: Option<String>,
    track_explicitness: Option<String>,
    collection_type: Option<String>,
}

fn art(url: Option<&str>) -> Artwork {
    let replace_size = |s: &str, size: &str| s.replace("100x100", size);
    Artwork {
        small: url.map(|u| replace_size(u, "200x200")),
        medium: url.map(|u| replace_size(u, "600x600")),
        large: url.map(|u| replace_size(u, "1000x1000")),
        original: url.map(|u| replace_size(u, "1000x1000")),
    }
}

fn parse_date(s: Option<&str>) -> Option<ReleaseDate> {
    let date_part = s?.split('T').next()?;
    let mut parts = date_part.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next().and_then(|m| m.parse().ok());
    let day = parts.next().and_then(|d| d.parse().ok());
    Some(ReleaseDate { year, month, day })
}

#[async_trait]
impl MusicProvider for ITunes {
    fn provider(&self) -> Provider {
        Provider::ITunes
    }

    fn configured(&self) -> bool {
        true
    }

    fn status(&self) -> String {
        "готов (без ключа)".into()
    }

    async fn search_tracks(&self, query: &str) -> Result<Vec<Track>> {
        let resp = self
            .client
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", query),
                ("media", "music"),
                ("entity", "song"),
                ("limit", "25"),
            ])
            .send()
            .await?
            .error_for_status()?
            .json::<Resp>()
            .await?;

        Ok(resp
            .results
            .into_iter()
            .filter_map(|x| {
                let id = x.track_id?;
                let title = x.track_name?;
                let url = x
                    .track_view_url
                    .or_else(|| x.collection_view_url.clone())
                    .unwrap_or_default();
                let release_date = parse_date(x.release_date.as_deref());
                let artwork = art(x.artwork_url100.as_deref());
                let artist = Artist {
                    id: x.artist_id.map(|v| v.to_string()),
                    name: x.artist_name.unwrap_or_else(|| "Неизвестный".into()),
                    url: x.artist_view_url,
                    image_url: None,
                };
                let album = x.collection_name.map(|name| AlbumRef {
                    id: x.collection_id.map(|v| v.to_string()),
                    title: name,
                    url: x.collection_view_url,
                    release_date: release_date.clone(),
                    artwork: artwork.clone(),
                });

                Some(Track {
                    provider: Provider::ITunes,
                    provider_id: id.to_string(),
                    title,
                    artists: vec![artist],
                    album,
                    release_date,
                    duration_ms: x.track_time_millis,
                    explicit: x.track_explicitness.map(|e| e == "explicit"),
                    track_number: x.track_number,
                    disc_number: x.disc_number,
                    genres: x.primary_genre_name.into_iter().collect(),
                    isrc: None,
                    url,
                    artwork,
                    popularity: None,
                    preview_url: x.preview_url,
                })
            })
            .collect())
    }

    async fn search_albums(&self, query: &str) -> Result<Vec<Album>> {
        let resp = self
            .client
            .get("https://itunes.apple.com/search")
            .query(&[
                ("term", query),
                ("media", "music"),
                ("entity", "album"),
                ("limit", "25"),
            ])
            .send()
            .await?
            .error_for_status()?
            .json::<Resp>()
            .await?;

        Ok(resp
            .results
            .into_iter()
            .filter_map(|x| {
                let id = x.collection_id?;
                let title = x.collection_name?;
                let url = x.collection_view_url.unwrap_or_default();
                let artist = Artist {
                    id: x.artist_id.map(|v| v.to_string()),
                    name: x.artist_name.unwrap_or_else(|| "Неизвестный".into()),
                    url: x.artist_view_url,
                    image_url: None,
                };

                Some(Album {
                    provider: Provider::ITunes,
                    provider_id: id.to_string(),
                    title,
                    artists: vec![artist],
                    release_date: parse_date(x.release_date.as_deref()),
                    album_type: x.collection_type,
                    total_tracks: x.track_count,
                    genres: x.primary_genre_name.into_iter().collect(),
                    label: None,
                    artwork: art(x.artwork_url100.as_deref()),
                    tracks: vec![],
                    url,
                    popularity: None,
                })
            })
            .collect())
    }

    async fn get_album_tracks(&self, album_id: &str) -> Result<Vec<AlbumTrack>> {
        let resp = self
            .client
            .get("https://itunes.apple.com/lookup")
            .query(&[("id", album_id), ("entity", "song"), ("limit", "200")])
            .send()
            .await?
            .error_for_status()?
            .json::<Resp>()
            .await?;

        Ok(resp
            .results
            .into_iter()
            .filter_map(|x| {
                let title = x.track_name?;
                let position = x.track_number?;
                Some(AlbumTrack {
                    provider_id: x.track_id.map(|v| v.to_string()),
                    position,
                    disc_number: x.disc_number,
                    title,
                    artists: vec![Artist {
                        id: x.artist_id.map(|v| v.to_string()),
                        name: x.artist_name.unwrap_or_else(|| "Неизвестный".into()),
                        url: x.artist_view_url,
                        image_url: None,
                    }],
                    duration_ms: x.track_time_millis,
                    explicit: x.track_explicitness.map(|e| e == "explicit"),
                    url: x.track_view_url,
                })
            })
            .collect())
    }
}
