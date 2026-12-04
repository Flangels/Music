use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub enum Provider { Spotify, SoundCloud, AppleMusic, YandexMusic, ITunes, Deezer, YouTubeMusic }
impl Provider { pub fn label(&self) -> &'static str { match self { Self::Spotify => "Spotify", Self::SoundCloud => "SoundCloud", Self::AppleMusic => "Apple Music", Self::YandexMusic => "Яндекс Музыка", Self::ITunes => "iTunes", Self::Deezer => "Deezer", Self::YouTubeMusic => "YT Music" } } }

#[derive(Clone, Debug, Serialize)]
pub struct Artist { pub id: Option<String>, pub name: String, pub url: Option<String>, pub image_url: Option<String> }
#[derive(Clone, Debug, Serialize)]
pub struct Artwork { pub small: Option<String>, pub medium: Option<String>, pub large: Option<String>, pub original: Option<String> }
impl Default for Artwork { fn default() -> Self { Self { small: None, medium: None, large: None, original: None } } }
impl Artwork { pub fn urls(&self) -> Vec<String> { let mut out = Vec::new(); for u in [&self.original, &self.large, &self.medium, &self.small].into_iter().flatten() { if !out.contains(u) { out.push(u.clone()); } } out } }
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseDate { pub year: i32, pub month: Option<u8>, pub day: Option<u8> }
impl ReleaseDate { pub fn display(&self) -> String { match (self.month, self.day) { (Some(m), Some(d)) => format!("{:02}.{:02}.{}", d, m, self.year), (Some(m), None) => format!("{:02}.{}", m, self.year), _ => self.year.to_string() } } }
#[derive(Clone, Debug, Serialize)]
pub struct AlbumRef { pub id: Option<String>, pub title: String, pub url: Option<String>, pub release_date: Option<ReleaseDate>, pub artwork: Artwork }
#[derive(Clone, Debug, Serialize)]
pub struct Track { pub provider: Provider, pub provider_id: String, pub title: String, pub artists: Vec<Artist>, pub album: Option<AlbumRef>, pub release_date: Option<ReleaseDate>, pub duration_ms: Option<u64>, pub explicit: Option<bool>, pub track_number: Option<u32>, pub disc_number: Option<u32>, pub genres: Vec<String>, pub isrc: Option<String>, pub url: String, pub artwork: Artwork, pub popularity: Option<u32>, pub preview_url: Option<String> }
#[derive(Clone, Debug, Serialize)]
pub struct AlbumTrack { pub provider_id: Option<String>, pub position: u32, pub disc_number: Option<u32>, pub title: String, pub artists: Vec<Artist>, pub duration_ms: Option<u64>, pub explicit: Option<bool>, pub url: Option<String> }
#[derive(Clone, Debug, Serialize)]
pub struct Album { pub provider: Provider, pub provider_id: String, pub title: String, pub artists: Vec<Artist>, pub release_date: Option<ReleaseDate>, pub album_type: Option<String>, pub total_tracks: Option<u32>, pub genres: Vec<String>, pub label: Option<String>, pub artwork: Artwork, pub tracks: Vec<AlbumTrack>, pub url: String, pub popularity: Option<u32> }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchMode { Tracks, Albums, Playlists }
#[derive(Clone, Debug)]
pub enum SearchItem { Track(Track), Album(Album) }
impl SearchItem { pub fn provider(&self) -> &Provider { match self { Self::Track(v) => &v.provider, Self::Album(v) => &v.provider } } pub fn title(&self) -> &str { match self { Self::Track(v) => &v.title, Self::Album(v) => &v.title } } pub fn subtitle(&self) -> String { match self { Self::Track(v) => format!("{} · {}", v.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "), v.album.as_ref().map(|a| a.title.as_str()).unwrap_or("Без альбома")), Self::Album(v) => format!("{} · {} треков", v.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "), v.total_tracks.map(|n| n.to_string()).unwrap_or_else(|| "?".into())) } } pub fn matches_artist(&self, needle_lower: &str) -> bool { let artists = match self { Self::Track(v) => &v.artists, Self::Album(v) => &v.artists }; artists.iter().any(|a| a.name.to_lowercase().contains(needle_lower)) } pub fn url(&self) -> &str { match self { Self::Track(v) => &v.url, Self::Album(v) => &v.url } } pub fn artwork_urls(&self) -> Vec<String> { match self { Self::Track(v) => v.artwork.urls(), Self::Album(v) => v.artwork.urls() } } }
