use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::{json, Value};

use super::MusicProvider;
use crate::models::*;

pub struct YouTubeMusic {
    client: Client,
}

impl YouTubeMusic {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    fn context() -> Value {
        json!({
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20241120.01.00",
                "hl": "en",
                "gl": "US"
            }
        })
    }

    async fn search_raw(&self, query: &str, params: &str) -> Result<Value> {
        let body = json!({
            "context": Self::context(),
            "query": query,
            "params": params
        });

        Ok(self
            .client
            .post("https://music.youtube.com/youtubei/v1/search?prettyPrint=false")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?)
    }
}

fn shelf_items(root: &Value) -> Vec<&Value> {
    let mut items = Vec::new();
    let Some(tabs) = root
        .pointer("/contents/tabbedSearchResultsRenderer/tabs")
        .and_then(|v| v.as_array())
    else {
        return items;
    };

    for tab in tabs {
        let Some(sections) = tab
            .pointer("/tabRenderer/content/sectionListRenderer/contents")
            .and_then(|v| v.as_array())
        else {
            continue;
        };
        for section in sections {
            if let Some(contents) = section
                .pointer("/musicShelfRenderer/contents")
                .and_then(|v| v.as_array())
            {
                for item in contents {
                    if let Some(renderer) = item.get("musicResponsiveListItemRenderer") {
                        items.push(renderer);
                    }
                }
            }
        }
    }
    items
}

fn run_page_type(run: &Value) -> Option<&str> {
    run.pointer(
        "/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType",
    )
    .and_then(|v| v.as_str())
}

fn parse_duration_ms(s: &str) -> Option<u64> {
    let parts: Vec<u64> = s
        .trim()
        .split(':')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [m, sec] => Some((m * 60 + sec) * 1000),
        [h, m, sec] => Some((h * 3600 + m * 60 + sec) * 1000),
        _ => None,
    }
}

fn extract_artwork(renderer: &Value) -> Artwork {
    let thumbs = renderer
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(|v| v.as_array());

    let best = thumbs
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(str::to_string);

    let small = thumbs
        .and_then(|arr| arr.first())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(str::to_string);

    let hd = best.as_deref().map(upscale_ytm_thumb);
    Artwork {
        small,
        medium: best,
        large: hd.clone(),
        original: hd,
    }
}

fn upscale_ytm_thumb(url: &str) -> String {
    if let Some(eq_idx) = url.rfind("=w") {
        if url.contains("googleusercontent.com") {
            return format!("{}=w1200-h1200-l90-rj", &url[..eq_idx]);
        }
    }
    url.to_string()
}

fn flex_runs(renderer: &Value, col_idx: usize) -> Vec<&Value> {
    renderer
        .get("flexColumns")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.get(col_idx))
        .and_then(|c| {
            c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                .and_then(|r| r.as_array())
        })
        .map(|arr| arr.iter().collect())
        .unwrap_or_default()
}

#[async_trait]
impl MusicProvider for YouTubeMusic {
    fn provider(&self) -> Provider {
        Provider::YouTubeMusic
    }

    fn configured(&self) -> bool {
        true
    }

    fn status(&self) -> String {
        "готов (без ключа)".into()
    }

    async fn search_tracks(&self, query: &str) -> Result<Vec<Track>> {
        let root = self
            .search_raw(query, "EgWKAQIIAWoKEAkQBRAKEAMQBA==")
            .await?;

        let mut tracks = Vec::new();
        for renderer in shelf_items(&root) {
            let Some(video_id) = renderer
                .pointer("/playlistItemData/videoId")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let Some(title) = flex_runs(renderer, 0)
                .first()
                .and_then(|r| r.get("text"))
                .and_then(|t| t.as_str())
                .map(str::to_string)
            else {
                continue;
            };

            let mut artists = Vec::new();
            let mut album_ref: Option<AlbumRef> = None;
            let mut duration_ms: Option<u64> = None;
            let artwork = extract_artwork(renderer);

            for run in flex_runs(renderer, 1) {
                let text = run.get("text").and_then(|t| t.as_str()).unwrap_or("");
                if text.trim().is_empty() || text == " • " || text == " & " || text == ", " {
                    continue;
                }
                match run_page_type(run) {
                    Some("MUSIC_PAGE_TYPE_ARTIST") => {
                        let id = run
                            .pointer("/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        artists.push(Artist {
                            id: id.clone(),
                            name: text.to_string(),
                            url: id.map(|b| format!("https://music.youtube.com/channel/{b}")),
                            image_url: None,
                        });
                    }
                    Some("MUSIC_PAGE_TYPE_ALBUM") => {
                        let id = run
                            .pointer("/navigationEndpoint/browseEndpoint/browseId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        album_ref = Some(AlbumRef {
                            id: id.clone(),
                            title: text.to_string(),
                            url: id.map(|b| format!("https://music.youtube.com/browse/{b}")),
                            release_date: None,
                            artwork: artwork.clone(),
                        });
                    }
                    _ => {
                        if let Some(ms) = parse_duration_ms(text) {
                            duration_ms = Some(ms);
                        }
                    }
                }
            }

            tracks.push(Track {
                provider: Provider::YouTubeMusic,
                provider_id: video_id.to_string(),
                title,
                artists,
                album: album_ref,
                release_date: None,
                duration_ms,
                explicit: None,
                track_number: None,
                disc_number: None,
                genres: vec![],
                isrc: None,
                url: format!("https://music.youtube.com/watch?v={video_id}"),
                artwork,
                popularity: None,
                preview_url: None,
            });
        }

        Ok(tracks)
    }

    async fn search_albums(&self, query: &str) -> Result<Vec<Album>> {
        let root = self
            .search_raw(query, "EgWKAQIYAWoKEAkQBRAKEAMQBA==")
            .await?;

        let mut albums = Vec::new();
        for renderer in shelf_items(&root) {
            let Some(browse_id) = renderer
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let Some(title) = flex_runs(renderer, 0)
                .first()
                .and_then(|r| r.get("text"))
                .and_then(|t| t.as_str())
                .map(str::to_string)
            else {
                continue;
            };

            let mut artists = Vec::new();
            let mut album_type: Option<String> = None;
            let mut release_date: Option<ReleaseDate> = None;
            let artwork = extract_artwork(renderer);

            for (idx, run) in flex_runs(renderer, 1).into_iter().enumerate() {
                let text = run.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
                if text.is_empty() || text == "•" || text == "&" || text == "," {
                    continue;
                }
                if run_page_type(run) == Some("MUSIC_PAGE_TYPE_ARTIST") {
                    let id = run
                        .pointer("/navigationEndpoint/browseEndpoint/browseId")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    artists.push(Artist {
                        id: id.clone(),
                        name: text.to_string(),
                        url: id.map(|b| format!("https://music.youtube.com/channel/{b}")),
                        image_url: None,
                    });
                } else if idx == 0 {
                    album_type = Some(text.to_string());
                } else if text.len() == 4 {
                    if let Ok(year) = text.parse::<i32>() {
                        release_date = Some(ReleaseDate {
                            year,
                            month: None,
                            day: None,
                        });
                    }
                }
            }

            albums.push(Album {
                provider: Provider::YouTubeMusic,
                provider_id: browse_id.to_string(),
                title,
                artists,
                release_date,
                album_type,
                total_tracks: None,
                genres: vec![],
                label: None,
                artwork,
                tracks: vec![],
                url: format!("https://music.youtube.com/browse/{browse_id}"),
                popularity: None,
            });
        }

        Ok(albums)
    }

    async fn get_album_tracks(&self, album_id: &str) -> Result<Vec<AlbumTrack>> {
        let body = json!({
            "context": Self::context(),
            "browseId": album_id
        });

        let root = self
            .client
            .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json::<Value>()
            .await?;

        let sections = root
            .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents")
            .or_else(|| {
                root.pointer(
                    "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents",
                )
            })
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut tracks = Vec::new();
        for section in sections {
            let Some(contents) = section
                .pointer("/musicShelfRenderer/contents")
                .and_then(|v| v.as_array())
            else {
                continue;
            };
            for (idx, item) in contents.iter().enumerate() {
                let Some(renderer) = item.get("musicResponsiveListItemRenderer") else {
                    continue;
                };
                let video_id = renderer
                    .pointer("/playlistItemData/videoId")
                    .or_else(|| {
                        renderer.pointer(
                            "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId",
                        )
                    })
                    .and_then(|v| v.as_str());

                let Some(title) = flex_runs(renderer, 0)
                    .first()
                    .and_then(|r| r.get("text"))
                    .and_then(|t| t.as_str())
                    .map(str::to_string)
                else {
                    continue;
                };

                let mut artists = Vec::new();
                for run in flex_runs(renderer, 1) {
                    if run_page_type(run) == Some("MUSIC_PAGE_TYPE_ARTIST") {
                        if let Some(name) = run.get("text").and_then(|t| t.as_str()) {
                            let id = run
                                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                                .and_then(|v| v.as_str())
                                .map(str::to_string);
                            artists.push(Artist {
                                id: id.clone(),
                                name: name.to_string(),
                                url: id.map(|b| format!("https://music.youtube.com/channel/{b}")),
                                image_url: None,
                            });
                        }
                    }
                }

                let duration_ms = renderer
                    .pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text/runs/0/text")
                    .and_then(|v| v.as_str())
                    .and_then(parse_duration_ms);

                let position = renderer
                    .pointer("/index/runs/0/text")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or((idx + 1) as u32);

                tracks.push(AlbumTrack {
                    provider_id: video_id.map(str::to_string),
                    position,
                    disc_number: None,
                    title,
                    artists,
                    duration_ms,
                    explicit: None,
                    url: video_id.map(|vid| format!("https://music.youtube.com/watch?v={vid}")),
                });
            }
        }

        Ok(tracks)
    }

    async fn resolve_url(&self, raw_url: &str) -> Result<Option<SearchItem>> {
        if !raw_url.contains("youtube.com") && !raw_url.contains("youtu.be") {
            return Ok(None);
        }
        let parsed = reqwest::Url::parse(raw_url)?;
        let video_id = if raw_url.contains("youtu.be") {
            parsed
                .path_segments()
                .and_then(|mut s| s.next())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            parsed
                .query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())
        };

        if let Some(vid) = video_id {
            let watch_url = format!("https://music.youtube.com/watch?v={vid}");
            let oembed = self
                .client
                .get("https://www.youtube.com/oembed")
                .query(&[("url", watch_url.as_str()), ("format", "json")])
                .send()
                .await?
                .error_for_status()?
                .json::<Value>()
                .await?;

            let title = oembed
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTube Track")
                .to_string();
            let author = oembed
                .get("author_name")
                .and_then(|v| v.as_str())
                .map(|name| Artist {
                    id: None,
                    name: name.strip_suffix(" - Topic").unwrap_or(name).to_string(),
                    url: None,
                    image_url: None,
                });
            let thumb = oembed
                .get("thumbnail_url")
                .and_then(|v| v.as_str())
                .map(str::to_string);

            return Ok(Some(SearchItem::Track(Track {
                provider: Provider::YouTubeMusic,
                provider_id: vid,
                title,
                artists: author.into_iter().collect(),
                album: None,
                release_date: None,
                duration_ms: None,
                explicit: None,
                track_number: None,
                disc_number: None,
                genres: vec![],
                isrc: None,
                url: watch_url,
                artwork: Artwork {
                    small: thumb.clone(),
                    medium: thumb.clone(),
                    large: thumb.clone(),
                    original: thumb,
                },
                popularity: None,
                preview_url: None,
            })));
        }

        if let Some(browse_id) = parsed
            .path_segments()
            .and_then(|mut s| s.find(|seg| seg.starts_with("MPREb_") || seg.starts_with("OLAK5uy_")))
            .map(str::to_string)
        {
            let tracks = self.get_album_tracks(&browse_id).await.unwrap_or_default();
            return Ok(Some(SearchItem::Album(Album {
                provider: Provider::YouTubeMusic,
                provider_id: browse_id.clone(),
                title: browse_id.clone(),
                artists: vec![],
                release_date: None,
                album_type: Some("Album".into()),
                total_tracks: (!tracks.is_empty()).then_some(tracks.len() as u32),
                genres: vec![],
                label: None,
                artwork: Artwork::default(),
                tracks,
                url: raw_url.to_string(),
                popularity: None,
            })));
        }

        Ok(None)
    }
}
