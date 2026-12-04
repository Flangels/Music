use anyhow::{anyhow, Result};
use async_trait::async_trait;
use reqwest::Client;
use serde::{de::DeserializeOwned, Deserialize};
use tokio::sync::Mutex;

use super::{env_non_empty, MusicProvider};
use crate::models::*;

pub struct SoundCloud {
    client: Client,
    id: Option<String>,
    cached_id: Mutex<Option<String>>,
}

impl SoundCloud {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            id: env_non_empty("SOUNDCLOUD_CLIENT_ID"),
            cached_id: Mutex::new(None),
        }
    }

    async fn resolve_client_id(&self) -> Result<String> {
        if let Some(id) = &self.id {
            return Ok(id.clone());
        }

        let mut guard = self.cached_id.lock().await;
        if let Some(id) = guard.as_ref() {
            return Ok(id.clone());
        }

        let html = self
            .client
            .get("https://soundcloud.com")
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;

        let scripts = extract_script_urls(&html);
        for url in scripts.into_iter().rev().take(12) {
            let Ok(resp) = self.client.get(&url).send().await else {
                continue;
            };
            let Ok(js) = resp.text().await else {
                continue;
            };
            if let Some(cid) = extract_client_id(&js) {
                *guard = Some(cid.clone());
                return Ok(cid);
            }
        }

        Err(anyhow!(
            "Не удалось автоматически получить client_id SoundCloud"
        ))
    }

    async fn search<T: DeserializeOwned>(&self, endpoint: &str, query: &str) -> Result<Vec<T>> {
        let id = self.resolve_client_id().await?;
        let resp = self
            .client
            .get(format!("https://api-v2.soundcloud.com/search/{endpoint}"))
            .query(&[("q", query), ("client_id", id.as_str()), ("limit", "25")])
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;

        Ok(resp
            .get("collection")
            .cloned()
            .map(serde_json::from_value::<Vec<T>>)
            .transpose()?
            .unwrap_or_default())
    }
}

fn extract_script_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for part in html.split("src=\"").skip(1) {
        if let Some(url) = part.split('"').next() {
            if url.starts_with("https://")
                && url.ends_with(".js")
                && url.contains("sndcdn.com/assets/")
            {
                urls.push(url.to_string());
            }
        }
    }
    urls
}

fn extract_client_id(js: &str) -> Option<String> {
    for (idx, _) in js.match_indices("client_id") {
        let rest = js[idx + "client_id".len()..].trim_start();
        let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|&c| c == '"' || c == '\'') else {
            continue;
        };
        let after_quote = &rest[quote.len_utf8()..];
        let Some(end) = after_quote.find(quote) else {
            continue;
        };
        let candidate = &after_quote[..end];
        if (16..=64).contains(&candidate.len())
            && candidate
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Some(candidate.to_string());
        }
    }
    None
}

#[derive(Deserialize)]
struct ScTrackDetail {
    media: Option<ScMedia>,
    track_authorization: Option<String>,
    policy: Option<String>,
}

#[derive(Deserialize)]
struct ScMedia {
    #[serde(default)]
    transcodings: Vec<ScTranscoding>,
}

#[derive(Deserialize)]
struct ScTranscoding {
    url: String,
    format: Option<ScFormat>,
    #[serde(default)]
    snipped: bool,
}

#[derive(Deserialize)]
struct ScFormat {
    protocol: Option<String>,
    mime_type: Option<String>,
}

#[derive(Deserialize)]
struct ScStreamUrl {
    url: String,
}

#[derive(Deserialize)]
struct ScTrack {
    id: u64,
    title: String,
    permalink_url: String,
    artwork_url: Option<String>,
    duration: u64,
    user: ScUser,
    genre: Option<String>,
    playback_count: Option<u32>,
}

#[derive(Deserialize)]
struct ScUser {
    username: String,
    permalink_url: Option<String>,
}

#[derive(Deserialize)]
struct ScPlaylist {
    #[serde(default)]
    tracks: Vec<ScPlaylistTrack>,
}

#[derive(Deserialize)]
struct ScPlaylistTrack {
    id: u64,
    title: Option<String>,
    permalink_url: Option<String>,
    duration: Option<u64>,
    user: Option<ScUser>,
}

#[derive(Deserialize)]
struct ScAlbum {
    id: u64,
    title: String,
    permalink_url: String,
    artwork_url: Option<String>,
    user: ScUser,
    release_year: Option<i32>,
    track_count: Option<u32>,
}

fn art(u: Option<String>) -> Artwork {
    Artwork {
        small: u.as_ref().map(|x| x.replace("-large.", "-t200x200.")),
        medium: u.as_ref().map(|x| x.replace("-large.", "-t500x500.")),
        large: u.as_ref().map(|x| x.replace("-large.", "-t500x500.")),
        original: u.map(|x| x.replace("-large.", "-original.")),
    }
}

fn artist(u: &ScUser) -> Artist {
    Artist {
        id: None,
        name: u.username.clone(),
        url: u.permalink_url.clone(),
        image_url: None,
    }
}

#[async_trait]
impl MusicProvider for SoundCloud {
    fn provider(&self) -> Provider {
        Provider::SoundCloud
    }

    fn configured(&self) -> bool {
        true
    }

    fn status(&self) -> String {
        if self.id.is_some() {
            "готов".into()
        } else {
            "готов (авто-ключ)".into()
        }
    }

    async fn search_tracks(&self, q: &str) -> Result<Vec<Track>> {
        let xs: Vec<ScTrack> = self.search("tracks", q).await?;
        Ok(xs
            .into_iter()
            .map(|x| Track {
                provider: Provider::SoundCloud,
                provider_id: x.id.to_string(),
                title: x.title,
                artists: vec![artist(&x.user)],
                album: None,
                release_date: None,
                duration_ms: Some(x.duration),
                explicit: None,
                track_number: None,
                disc_number: None,
                genres: x.genre.into_iter().collect(),
                isrc: None,
                url: x.permalink_url,
                artwork: art(x.artwork_url),
                popularity: x.playback_count,
                preview_url: None,
            })
            .collect())
    }

    async fn search_albums(&self, q: &str) -> Result<Vec<Album>> {
        self.search_sets("albums", q, None).await
    }

    async fn search_playlists(&self, q: &str) -> Result<Vec<Album>> {
        self.search_sets("playlists", q, Some("Playlist".into())).await
    }

    async fn download_track(&self, track_id: &str) -> Result<(Vec<u8>, &'static str)> {
        let id = self.resolve_client_id().await?;
        let detail = self
            .client
            .get(format!("https://api-v2.soundcloud.com/tracks/{track_id}"))
            .query(&[("client_id", id.as_str())])
            .send()
            .await?
            .error_for_status()?
            .json::<ScTrackDetail>()
            .await?;

        let track_auth = detail.track_authorization.as_deref();
        let is_snip_policy = detail.policy.as_deref() == Some("SNIP");
        let transcodings = detail.media.map(|m| m.transcodings).unwrap_or_default();

        if is_snip_policy || (!transcodings.is_empty() && transcodings.iter().all(|t| t.snipped)) {
            return Err(anyhow!("GO_PLUS_SNIPPED: Трек SoundCloud Go+ (только 30с превью)"));
        }

        let mut progressives: Vec<&ScTranscoding> = transcodings
            .iter()
            .filter(|t| {
                !t.snipped
                    && t.format
                        .as_ref()
                        .and_then(|f| f.protocol.as_deref())
                        == Some("progressive")
            })
            .collect();
        progressives.sort_by_key(|t| {
            let mime = t
                .format
                .as_ref()
                .and_then(|f| f.mime_type.as_deref())
                .unwrap_or("");
            if mime.contains("mpeg") { 0 } else { 1 }
        });

        let mut last_err: Option<anyhow::Error> = None;

        for tr in progressives {
            let ext = ext_from_mime(tr.format.as_ref().and_then(|f| f.mime_type.as_deref()));
            match self.fetch_stream_url(&tr.url, &id, track_auth).await {
                Ok(stream_url) => {
                    match self.client.get(&stream_url).send().await {
                        Ok(r) => match r.error_for_status() {
                            Ok(ok) => {
                                if let Ok(bytes) = ok.bytes().await {
                                    return Ok((bytes.to_vec(), ext));
                                }
                            }
                            Err(e) => last_err = Some(e.into()),
                        },
                        Err(e) => last_err = Some(e.into()),
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }

        let mut hls_list: Vec<&ScTranscoding> = transcodings
            .iter()
            .filter(|t| {
                !t.snipped
                    && t.format
                        .as_ref()
                        .and_then(|f| f.protocol.as_deref())
                        == Some("hls")
            })
            .collect();
        hls_list.sort_by_key(|t| {
            let mime = t
                .format
                .as_ref()
                .and_then(|f| f.mime_type.as_deref())
                .unwrap_or("");
            if mime.contains("mpeg") {
                0
            } else if mime.contains("mp4") {
                1
            } else {
                2
            }
        });

        for hls in hls_list {
            let ext = ext_from_mime(hls.format.as_ref().and_then(|f| f.mime_type.as_deref()));
            let stream_url = match self.fetch_stream_url(&hls.url, &id, track_auth).await {
                Ok(u) => u,
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };

            let m3u8 = match self.client.get(&stream_url).send().await {
                Ok(r) => match r.error_for_status() {
                    Ok(ok) => match ok.text().await {
                        Ok(t) => t,
                        Err(e) => {
                            last_err = Some(e.into());
                            continue;
                        }
                    },
                    Err(e) => {
                        last_err = Some(e.into());
                        continue;
                    }
                },
                Err(e) => {
                    last_err = Some(e.into());
                    continue;
                }
            };

            let base_url = reqwest::Url::parse(&stream_url)?;
            let mut segment_urls = Vec::new();
            for raw_line in m3u8.lines() {
                let line = raw_line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Some(rest) = line.strip_prefix("#EXT-X-MAP:URI=\"") {
                    if let Some(uri) = rest.split('"').next() {
                        if let Ok(u) = base_url.join(uri) {
                            segment_urls.push(u.to_string());
                        }
                    }
                    continue;
                }
                if line.starts_with('#') {
                    continue;
                }
                if let Ok(u) = base_url.join(line) {
                    segment_urls.push(u.to_string());
                }
            }

            if segment_urls.is_empty() {
                last_err = Some(anyhow!("Пустой HLS-плейлист SoundCloud"));
                continue;
            }

            let mut out = Vec::new();
            for seg_url in segment_urls {
                let seg = self
                    .client
                    .get(&seg_url)
                    .send()
                    .await?
                    .error_for_status()?
                    .bytes()
                    .await?;
                out.extend_from_slice(&seg);
            }

            return Ok((out, ext));
        }

        Err(last_err.unwrap_or_else(|| {
            anyhow!("У этого трека нет доступного аудиопотока (возможно Go+)")
        }))
    }

    async fn get_album_tracks(&self, album_id: &str) -> Result<Vec<AlbumTrack>> {
        let id = self.resolve_client_id().await?;
        let playlist = self
            .client
            .get(format!("https://api-v2.soundcloud.com/playlists/{album_id}"))
            .query(&[("client_id", id.as_str())])
            .send()
            .await?
            .error_for_status()?
            .json::<ScPlaylist>()
            .await?;

        let mut by_id: std::collections::HashMap<u64, ScPlaylistTrack> =
            std::collections::HashMap::new();
        let mut missing_ids = Vec::new();
        let ordered_ids: Vec<u64> = playlist.tracks.iter().map(|t| t.id).collect();

        for t in playlist.tracks {
            if t.title.is_some() {
                by_id.insert(t.id, t);
            } else {
                missing_ids.push(t.id);
            }
        }

        for chunk in missing_ids.chunks(50) {
            let ids_param = chunk
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",");
            if let Ok(resp) = self
                .client
                .get("https://api-v2.soundcloud.com/tracks")
                .query(&[("ids", ids_param.as_str()), ("client_id", id.as_str())])
                .send()
                .await
            {
                if let Ok(ok) = resp.error_for_status() {
                    if let Ok(more) = ok.json::<Vec<ScPlaylistTrack>>().await {
                        for t in more {
                            by_id.insert(t.id, t);
                        }
                    }
                }
            }
        }

        Ok(ordered_ids
            .into_iter()
            .enumerate()
            .filter_map(|(i, tid)| {
                let t = by_id.remove(&tid)?;
                let title = t.title?;
                Some(AlbumTrack {
                    provider_id: Some(tid.to_string()),
                    position: (i + 1) as u32,
                    disc_number: None,
                    title,
                    artists: t.user.map(|u| vec![artist(&u)]).unwrap_or_default(),
                    duration_ms: t.duration,
                    explicit: None,
                    url: t.permalink_url,
                })
            })
            .collect())
    }

    async fn resolve_url(&self, raw_url: &str) -> Result<Option<SearchItem>> {
        if !raw_url.contains("soundcloud.com") {
            return Ok(None);
        }
        let id = self.resolve_client_id().await?;
        let val = self
            .client
            .get("https://api-v2.soundcloud.com/resolve")
            .query(&[("url", raw_url), ("client_id", id.as_str())])
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;

        let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "track" => {
                let x: ScTrack = serde_json::from_value(val)?;
                Ok(Some(SearchItem::Track(Track {
                    provider: Provider::SoundCloud,
                    provider_id: x.id.to_string(),
                    title: x.title,
                    artists: vec![artist(&x.user)],
                    album: None,
                    release_date: None,
                    duration_ms: Some(x.duration),
                    explicit: None,
                    track_number: None,
                    disc_number: None,
                    genres: x.genre.into_iter().collect(),
                    isrc: None,
                    url: x.permalink_url,
                    artwork: art(x.artwork_url),
                    popularity: x.playback_count,
                    preview_url: None,
                })))
            }
            "playlist" => {
                let x: ScAlbum = serde_json::from_value(val)?;
                Ok(Some(SearchItem::Album(Album {
                    provider: Provider::SoundCloud,
                    provider_id: x.id.to_string(),
                    title: x.title,
                    artists: vec![artist(&x.user)],
                    release_date: x.release_year.map(|year| ReleaseDate {
                        year,
                        month: None,
                        day: None,
                    }),
                    album_type: Some("Playlist".into()),
                    total_tracks: x.track_count,
                    genres: vec![],
                    label: None,
                    artwork: art(x.artwork_url),
                    tracks: vec![],
                    url: x.permalink_url,
                    popularity: None,
                })))
            }
            _ => Ok(None),
        }
    }
}

impl SoundCloud {
    async fn search_sets(
        &self,
        endpoint: &str,
        q: &str,
        album_type: Option<String>,
    ) -> Result<Vec<Album>> {
        let xs: Vec<ScAlbum> = self.search(endpoint, q).await?;
        Ok(xs
            .into_iter()
            .map(|x| Album {
                provider: Provider::SoundCloud,
                provider_id: x.id.to_string(),
                title: x.title,
                artists: vec![artist(&x.user)],
                release_date: x.release_year.map(|year| ReleaseDate {
                    year,
                    month: None,
                    day: None,
                }),
                album_type: album_type.clone(),
                total_tracks: x.track_count,
                genres: vec![],
                label: None,
                artwork: art(x.artwork_url),
                tracks: vec![],
                url: x.permalink_url,
                popularity: None,
            })
            .collect())
    }

    async fn fetch_stream_url(
        &self,
        transcoding_url: &str,
        client_id: &str,
        track_auth: Option<&str>,
    ) -> Result<String> {
        let mut req = self
            .client
            .get(transcoding_url)
            .query(&[("client_id", client_id)]);
        if let Some(auth) = track_auth {
            req = req.query(&[("track_authorization", auth)]);
        }
        let stream = req
            .send()
            .await?
            .error_for_status()?
            .json::<ScStreamUrl>()
            .await?;
        Ok(stream.url)
    }
}

fn ext_from_mime(mime: Option<&str>) -> &'static str {
    let m = mime.unwrap_or("");
    if m.contains("mp4") {
        "m4a"
    } else if m.contains("ogg") {
        "ogg"
    } else {
        "mp3"
    }
}
