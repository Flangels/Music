use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use super::MusicProvider;
use crate::models::*;

pub struct Deezer {
    client: Client,
}

impl Deezer {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct Resp<T> {
    #[serde(default)]
    data: Vec<T>,
}

#[derive(Deserialize)]
struct DzTrack {
    id: u64,
    title: String,
    link: Option<String>,
    duration: Option<u64>,
    explicit_lyrics: Option<bool>,
    preview: Option<String>,
    artist: Option<DzArtist>,
    album: Option<DzAlbumRef>,
}

#[derive(Deserialize)]
struct DzAlbum {
    id: u64,
    title: String,
    link: Option<String>,
    cover_small: Option<String>,
    cover_medium: Option<String>,
    cover_big: Option<String>,
    cover_xl: Option<String>,
    nb_tracks: Option<u32>,
    record_type: Option<String>,
    artist: Option<DzArtist>,
}

#[derive(Deserialize)]
struct DzArtist {
    id: Option<u64>,
    name: String,
    link: Option<String>,
    picture_medium: Option<String>,
}

#[derive(Deserialize)]
struct DzAlbumTrack {
    id: Option<u64>,
    title: String,
    link: Option<String>,
    duration: Option<u64>,
    explicit_lyrics: Option<bool>,
    track_position: Option<u32>,
    disk_number: Option<u32>,
    artist: Option<DzArtist>,
}

#[derive(Deserialize)]
struct DzAlbumRef {
    id: Option<u64>,
    title: String,
    cover_small: Option<String>,
    cover_medium: Option<String>,
    cover_big: Option<String>,
    cover_xl: Option<String>,
}

fn to_artist(a: DzArtist) -> Artist {
    Artist {
        id: a.id.map(|v| v.to_string()),
        name: a.name,
        url: a.link,
        image_url: a.picture_medium,
    }
}

#[async_trait]
impl MusicProvider for Deezer {
    fn provider(&self) -> Provider {
        Provider::Deezer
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
            .get("https://api.deezer.com/search/track")
            .query(&[("q", query), ("limit", "25")])
            .send()
            .await?
            .error_for_status()?
            .json::<Resp<DzTrack>>()
            .await?;

        Ok(resp
            .data
            .into_iter()
            .map(|x| {
                let artwork = x
                    .album
                    .as_ref()
                    .map(|a| Artwork {
                        small: a.cover_small.clone(),
                        medium: a.cover_medium.clone(),
                        large: a.cover_big.clone(),
                        original: a.cover_xl.clone(),
                    })
                    .unwrap_or_default();

                let album = x.album.map(|a| AlbumRef {
                    id: a.id.map(|v| v.to_string()),
                    title: a.title,
                    url: a.id.map(|v| format!("https://www.deezer.com/album/{}", v)),
                    release_date: None,
                    artwork: Artwork {
                        small: a.cover_small,
                        medium: a.cover_medium,
                        large: a.cover_big,
                        original: a.cover_xl,
                    },
                });

                Track {
                    provider: Provider::Deezer,
                    provider_id: x.id.to_string(),
                    title: x.title,
                    artists: x.artist.into_iter().map(to_artist).collect(),
                    album,
                    release_date: None,
                    duration_ms: x.duration.map(|s| s * 1000),
                    explicit: x.explicit_lyrics,
                    track_number: None,
                    disc_number: None,
                    genres: vec![],
                    isrc: None,
                    url: x
                        .link
                        .unwrap_or_else(|| format!("https://www.deezer.com/track/{}", x.id)),
                    artwork,
                    popularity: None,
                    preview_url: x.preview,
                }
            })
            .collect())
    }

    async fn search_albums(&self, query: &str) -> Result<Vec<Album>> {
        let resp = self
            .client
            .get("https://api.deezer.com/search/album")
            .query(&[("q", query), ("limit", "25")])
            .send()
            .await?
            .error_for_status()?
            .json::<Resp<DzAlbum>>()
            .await?;

        Ok(resp
            .data
            .into_iter()
            .map(|x| Album {
                provider: Provider::Deezer,
                provider_id: x.id.to_string(),
                title: x.title,
                artists: x.artist.into_iter().map(to_artist).collect(),
                release_date: None,
                album_type: x.record_type,
                total_tracks: x.nb_tracks,
                genres: vec![],
                label: None,
                artwork: Artwork {
                    small: x.cover_small,
                    medium: x.cover_medium,
                    large: x.cover_big,
                    original: x.cover_xl,
                },
                tracks: vec![],
                url: x
                    .link
                    .unwrap_or_else(|| format!("https://www.deezer.com/album/{}", x.id)),
                popularity: None,
            })
            .collect())
    }

    async fn get_album_tracks(&self, album_id: &str) -> Result<Vec<AlbumTrack>> {
        let resp = self
            .client
            .get(format!("https://api.deezer.com/album/{album_id}/tracks"))
            .query(&[("limit", "200")])
            .send()
            .await?
            .error_for_status()?
            .json::<Resp<DzAlbumTrack>>()
            .await?;

        Ok(resp
            .data
            .into_iter()
            .enumerate()
            .map(|(idx, x)| AlbumTrack {
                provider_id: x.id.map(|v| v.to_string()),
                position: x.track_position.unwrap_or((idx + 1) as u32),
                disc_number: x.disk_number,
                title: x.title,
                artists: x.artist.into_iter().map(to_artist).collect(),
                duration_ms: x.duration.map(|s| s * 1000),
                explicit: x.explicit_lyrics,
                url: x.link,
            })
            .collect())
    }

    async fn resolve_url(&self, raw_url: &str) -> Result<Option<SearchItem>> {
        if !raw_url.contains("deezer.com") {
            return Ok(None);
        }
        let parsed = reqwest::Url::parse(raw_url)?;
        let segs: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|p| !p.is_empty()).collect())
            .unwrap_or_default();

        for win in segs.windows(2) {
            match (win[0], win[1]) {
                ("track", id) if id.chars().all(|c| c.is_ascii_digit()) => {
                    let x = self
                        .client
                        .get(format!("https://api.deezer.com/track/{id}"))
                        .send()
                        .await?
                        .error_for_status()?
                        .json::<DzTrack>()
                        .await?;
                    let artwork = x
                        .album
                        .as_ref()
                        .map(|a| Artwork {
                            small: a.cover_small.clone(),
                            medium: a.cover_medium.clone(),
                            large: a.cover_big.clone(),
                            original: a.cover_xl.clone(),
                        })
                        .unwrap_or_default();
                    let album = x.album.map(|a| AlbumRef {
                        id: a.id.map(|v| v.to_string()),
                        title: a.title,
                        url: a.id.map(|v| format!("https://www.deezer.com/album/{v}")),
                        release_date: None,
                        artwork: Artwork {
                            small: a.cover_small,
                            medium: a.cover_medium,
                            large: a.cover_big,
                            original: a.cover_xl,
                        },
                    });
                    return Ok(Some(SearchItem::Track(Track {
                        provider: Provider::Deezer,
                        provider_id: x.id.to_string(),
                        title: x.title,
                        artists: x.artist.into_iter().map(to_artist).collect(),
                        album,
                        release_date: None,
                        duration_ms: x.duration.map(|s| s * 1000),
                        explicit: x.explicit_lyrics,
                        track_number: None,
                        disc_number: None,
                        genres: vec![],
                        isrc: None,
                        url: x
                            .link
                            .unwrap_or_else(|| format!("https://www.deezer.com/track/{}", x.id)),
                        artwork,
                        popularity: None,
                        preview_url: x.preview,
                    })));
                }
                ("album", id) if id.chars().all(|c| c.is_ascii_digit()) => {
                    let x = self
                        .client
                        .get(format!("https://api.deezer.com/album/{id}"))
                        .send()
                        .await?
                        .error_for_status()?
                        .json::<DzAlbum>()
                        .await?;
                    return Ok(Some(SearchItem::Album(Album {
                        provider: Provider::Deezer,
                        provider_id: x.id.to_string(),
                        title: x.title,
                        artists: x.artist.into_iter().map(to_artist).collect(),
                        release_date: None,
                        album_type: x.record_type,
                        total_tracks: x.nb_tracks,
                        genres: vec![],
                        label: None,
                        artwork: Artwork {
                            small: x.cover_small,
                            medium: x.cover_medium,
                            large: x.cover_big,
                            original: x.cover_xl,
                        },
                        tracks: vec![],
                        url: x
                            .link
                            .unwrap_or_else(|| format!("https://www.deezer.com/album/{}", x.id)),
                        popularity: None,
                    })));
                }
                _ => {}
            }
        }
        Ok(None)
    }
}
