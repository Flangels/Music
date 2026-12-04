use std::{
    collections::HashSet,
    io::Cursor,
    path::{Path, PathBuf},
};

use anyhow::Result;
use lofty::{
    config::WriteOptions,
    picture::{Picture, PictureType},
    prelude::*,
    probe::Probe,
    tag::Tag,
};

use crate::{
    config::FileNaming,
    models::{Album, AlbumRef, AlbumTrack, SearchItem, Track},
};

pub struct AlbumWriteSummary {
    pub updated_paths: Vec<PathBuf>,
    pub matched: usize,
    pub total: usize,
}

pub fn initial_query_from_file(path: &Path) -> String {
    if let Ok(tagged) = Probe::open(path).and_then(|p| p.read()) {
        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            let artist = tag.artist().unwrap_or_default();
            let title = tag.title().unwrap_or_default();
            let combined = format!("{} {}", artist.trim(), title.trim())
                .trim()
                .to_string();
            if !combined.is_empty() {
                return combined;
            }
        }
    }

    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.replace('_', " ").trim().to_string())
        .unwrap_or_default()
}

pub fn initial_album_query(paths: &[PathBuf], source_dir: Option<&Path>) -> String {
    if let Some(dir) = source_dir {
        if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
            let cleaned = name.replace('_', " ").trim().to_string();
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }

    if let Some(first) = paths.first() {
        if let Ok(tagged) = Probe::open(first).and_then(|p| p.read()) {
            if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
                let artist = tag.artist().unwrap_or_default();
                let album = tag.album().unwrap_or_default();
                let combined = format!("{} {}", artist.trim(), album.trim())
                    .trim()
                    .to_string();
                if !combined.is_empty() {
                    return combined;
                }
            }
        }
    }

    String::new()
}

pub fn is_audio_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "wav" | "m4a" | "mp4" | "aac" | "ogg" | "opus" | "aiff" | "aif" | "ape"
            | "wv" | "wma"
    )
}

pub fn write_metadata(
    path: &Path,
    item: &SearchItem,
    cover_bytes: Option<&[u8]>,
    naming: FileNaming,
    number_prefix: Option<u32>,
) -> Result<PathBuf> {
    write_metadata_with_total(path, item, cover_bytes, None, naming, number_prefix)
}

fn write_metadata_with_total(
    path: &Path,
    item: &SearchItem,
    cover_bytes: Option<&[u8]>,
    track_total_override: Option<u32>,
    naming: FileNaming,
    number_prefix: Option<u32>,
) -> Result<PathBuf> {
    let mut tagged_file = Probe::open(path)?.read()?;
    let tag_type = tagged_file.primary_tag_type();

    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(Tag::new(tag_type));
    }

    let tag = tagged_file
        .primary_tag_mut()
        .ok_or_else(|| anyhow::anyhow!("Не удалось создать тег для файла"))?;

    match item {
        SearchItem::Track(t) => {
            tag.set_title(t.title.clone());
            if !t.artists.is_empty() {
                let artists = t
                    .artists
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                tag.set_artist(artists);
            }
            if let Some(album) = &t.album {
                tag.set_album(album.title.clone());
            }
            let date = t
                .release_date
                .as_ref()
                .or_else(|| t.album.as_ref().and_then(|a| a.release_date.as_ref()));
            if let Some(d) = date {
                if d.year > 0 {
                    tag.set_year(d.year as u32);
                }
            }
            if let Some(n) = t.track_number {
                tag.set_track(n);
            }
            if let Some(total) = track_total_override {
                tag.set_track_total(total);
            }
            if let Some(d) = t.disc_number {
                tag.set_disk(d);
            }
            if !t.genres.is_empty() {
                tag.set_genre(t.genres.join(", "));
            }
        }
        SearchItem::Album(a) => {
            tag.set_album(a.title.clone());
            if !a.artists.is_empty() {
                let artists = a
                    .artists
                    .iter()
                    .map(|x| x.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                tag.set_artist(artists);
            }
            if let Some(d) = &a.release_date {
                if d.year > 0 {
                    tag.set_year(d.year as u32);
                }
            }
            if let Some(total) = a.total_tracks {
                tag.set_track_total(total);
            }
            if !a.genres.is_empty() {
                tag.set_genre(a.genres.join(", "));
            }
        }
    }

    if let Some(bytes) = cover_bytes {
        let mut cursor = Cursor::new(bytes);
        let mut pic = Picture::from_reader(&mut cursor)?;
        pic.set_pic_type(PictureType::CoverFront);
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(pic);
    }

    tagged_file.save_to_path(path, WriteOptions::default())?;
    rename_with_naming(path, item, naming, number_prefix)
}

pub fn write_album_metadata(
    paths: &[PathBuf],
    album: &Album,
    cover_bytes: Option<&[u8]>,
    naming: FileNaming,
    number_tracks: bool,
) -> Result<AlbumWriteSummary> {
    let mut used_tracks = HashSet::new();
    let mut updated_paths = Vec::with_capacity(paths.len());
    let mut matched = 0usize;

    let album_ref = AlbumRef {
        id: Some(album.provider_id.clone()),
        title: album.title.clone(),
        url: Some(album.url.clone()),
        release_date: album.release_date.clone(),
        artwork: album.artwork.clone(),
    };

    for path in paths {
        let raw_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .replace('_', " ");

        let matched_track = find_best_track(&raw_stem, &album.tracks, &used_tracks);
        let track_item = if let Some((idx, tr)) = matched_track {
            used_tracks.insert(idx);
            matched += 1;
            let artists = if tr.artists.is_empty() {
                album.artists.clone()
            } else {
                tr.artists.clone()
            };
            Track {
                provider: album.provider.clone(),
                provider_id: album.provider_id.clone(),
                title: tr.title.clone(),
                artists,
                album: Some(album_ref.clone()),
                release_date: album.release_date.clone(),
                duration_ms: tr.duration_ms,
                explicit: tr.explicit,
                track_number: Some(tr.position),
                disc_number: tr.disc_number,
                genres: album.genres.clone(),
                isrc: None,
                url: tr.url.clone().unwrap_or_else(|| album.url.clone()),
                artwork: album.artwork.clone(),
                popularity: album.popularity,
                preview_url: None,
            }
        } else {
            let fallback_title = strip_leading_track_number(&raw_stem);
            Track {
                provider: album.provider.clone(),
                provider_id: album.provider_id.clone(),
                title: if fallback_title.is_empty() {
                    raw_stem.trim().to_string()
                } else {
                    fallback_title
                },
                artists: album.artists.clone(),
                album: Some(album_ref.clone()),
                release_date: album.release_date.clone(),
                duration_ms: None,
                explicit: None,
                track_number: None,
                disc_number: None,
                genres: album.genres.clone(),
                isrc: None,
                url: album.url.clone(),
                artwork: album.artwork.clone(),
                popularity: album.popularity,
                preview_url: None,
            }
        };

        let number_prefix = if number_tracks {
            track_item.track_number
        } else {
            None
        };
        let new_path = write_metadata_with_total(
            path,
            &SearchItem::Track(track_item),
            cover_bytes,
            album.total_tracks,
            naming,
            number_prefix,
        )?;
        updated_paths.push(new_path);
    }

    Ok(AlbumWriteSummary {
        updated_paths,
        matched,
        total: paths.len(),
    })
}

fn strip_leading_track_number(s: &str) -> String {
    let trimmed = s.trim();
    let digits_end = trimmed
        .char_indices()
        .take_while(|(_, c)| c.is_ascii_digit())
        .last()
        .map(|(i, c)| i + c.len_utf8());

    if let Some(end) = digits_end {
        let rest = &trimmed[end..];
        let rest_trimmed = rest.trim_start();
        if let Some(after) = rest_trimmed
            .strip_prefix('-')
            .or_else(|| rest_trimmed.strip_prefix('.'))
        {
            let candidate = after.trim();
            if !candidate.is_empty() {
                return candidate.to_string();
            }
        } else if rest.starts_with(' ') && !rest_trimmed.is_empty() {
            return rest_trimmed.to_string();
        }
    }
    trimmed.to_string()
}

fn normalize_for_match(s: &str) -> String {
    let stripped = strip_leading_track_number(s);
    stripped
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn find_best_track<'a>(
    raw_stem: &str,
    tracks: &'a [AlbumTrack],
    used: &HashSet<usize>,
) -> Option<(usize, &'a AlbumTrack)> {
    let norm_stem = normalize_for_match(raw_stem);
    if norm_stem.is_empty() || tracks.is_empty() {
        return None;
    }

    let stem_words: HashSet<&str> = norm_stem.split_whitespace().collect();
    let mut best: Option<(usize, u32, &'a AlbumTrack)> = None;

    for (idx, tr) in tracks.iter().enumerate() {
        if used.contains(&idx) {
            continue;
        }
        let norm_title = normalize_for_match(&tr.title);
        if norm_title.is_empty() {
            continue;
        }

        let score = if norm_stem == norm_title {
            1000
        } else if norm_title.contains(&norm_stem) || norm_stem.contains(&norm_title) {
            500 + norm_stem.len().min(norm_title.len()) as u32
        } else {
            let title_words: HashSet<&str> = norm_title.split_whitespace().collect();
            let shared = stem_words.intersection(&title_words).count();
            let total = stem_words.len().max(title_words.len()).max(1);
            if shared == 0 {
                0
            } else {
                ((shared * 100) / total) as u32
            }
        };

        if score >= 50 && best.map_or(true, |(_, bscore, _)| score > bscore) {
            best = Some((idx, score, tr));
        }
    }

    best.map(|(idx, _, tr)| (idx, tr))
}

pub fn sanitize_filename_part(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            _ => c,
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn formatted_base(item: &SearchItem, naming: FileNaming, number_prefix: Option<u32>) -> Option<String> {
    let (title, artists) = match item {
        SearchItem::Track(t) => (
            t.title.as_str(),
            t.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        SearchItem::Album(a) => (
            a.title.as_str(),
            a.artists
                .iter()
                .map(|x| x.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        ),
    };

    let clean_title = sanitize_filename_part(title);
    let clean_artists = sanitize_filename_part(&artists);
    let core = match naming {
        FileNaming::SongOnly => {
            if !clean_title.is_empty() {
                clean_title
            } else if !clean_artists.is_empty() {
                clean_artists
            } else {
                return None;
            }
        }
        FileNaming::SongArtist => match (clean_title.is_empty(), clean_artists.is_empty()) {
            (false, false) => format!("{} - {}", clean_title, clean_artists),
            (false, true) => clean_title,
            (true, false) => clean_artists,
            (true, true) => return None,
        },
    };

    Some(match number_prefix {
        Some(n) => format!("{:02}. {}", n, core),
        None => core,
    })
}

pub fn unique_track_path(
    dir: &Path,
    item: &SearchItem,
    ext: &str,
    naming: FileNaming,
    number_prefix: Option<u32>,
) -> PathBuf {
    let base = formatted_base(item, naming, number_prefix).unwrap_or_else(|| "track".into());
    let mut candidate = dir.join(format!("{}.{}", base, ext));
    let mut idx = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{} ({}).{}", base, idx, ext));
        idx += 1;
    }
    candidate
}

fn rename_with_naming(
    path: &Path,
    item: &SearchItem,
    naming: FileNaming,
    number_prefix: Option<u32>,
) -> Result<PathBuf> {
    let Some(base) = formatted_base(item, naming, number_prefix) else {
        return Ok(path.to_path_buf());
    };

    let ext = path.extension().and_then(|e| e.to_str());
    let candidate_name = |suffix: Option<usize>| match (suffix, ext) {
        (None, Some(e)) => format!("{}.{}", base, e),
        (None, None) => base.clone(),
        (Some(n), Some(e)) => format!("{} ({}).{}", base, n, e),
        (Some(n), None) => format!("{} ({})", base, n),
    };

    let mut new_path = path.with_file_name(candidate_name(None));
    if new_path == path {
        return Ok(path.to_path_buf());
    }

    let mut idx = 2;
    while new_path.exists() {
        new_path = path.with_file_name(candidate_name(Some(idx)));
        if new_path == path {
            return Ok(path.to_path_buf());
        }
        idx += 1;
    }

    std::fs::rename(path, &new_path)?;
    Ok(new_path)
}
