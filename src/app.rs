use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use image::DynamicImage;
use ratatui::{backend::Backend, Terminal};
use ratatui_image::{picker::Picker, protocol::StatefulProtocol};
use reqwest::Client;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    config::{AlbumDirNaming, AppConfig, FileNaming},
    models::*,
    providers::MusicProvider,
    tagger, ui,
};

pub enum EventMsg {
    Tracks(Provider, Vec<Track>),
    Albums(Provider, Vec<Album>),
    Resolved(Provider, Option<SearchItem>),
    Error(Provider, String),
    Cover(String, DynamicImage, Vec<u8>),
    TagResult(Result<(PathBuf, String), String>),
    AlbumTagResult(Result<(Vec<PathBuf>, String), String>),
    DownloadResult(Result<String, String>),
    Notice(String),
}

pub struct App {
    pub query: String,
    pub mode: SearchMode,
    pub filter: Option<Provider>,
    pub artist_filter: String,
    pub artist_input_active: bool,
    pub results: Vec<SearchItem>,
    pub selected: usize,
    pub input_active: bool,
    pub loading: bool,
    pub should_quit: bool,
    pub providers: Vec<Arc<dyn MusicProvider>>,
    pub statuses: Vec<(Provider, String)>,
    pub errors: Vec<String>,
    pub pending: usize,
    pub cover_url: Option<String>,
    pub cover: Option<StatefulProtocol>,
    pub target_file: Option<PathBuf>,
    pub album_files: Vec<PathBuf>,
    pub notice: Option<String>,
    pub config: AppConfig,
    pub config_open: bool,
    pub config_selected: usize,
    cover_cache: HashMap<String, (DynamicImage, Vec<u8>)>,
    client: Client,
    picker: Picker,
    rx: UnboundedReceiver<EventMsg>,
    tx: UnboundedSender<EventMsg>,
}

impl App {
    pub fn new(
        providers: Vec<Arc<dyn MusicProvider>>,
        client: Client,
        picker: Picker,
        target_file: Option<PathBuf>,
        album_files: Vec<PathBuf>,
        album_dir: Option<PathBuf>,
    ) -> Self {
        let statuses = providers
            .iter()
            .map(|p| (p.provider(), p.status()))
            .collect();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

        let (mode, initial_query) = if !album_files.is_empty() {
            (
                SearchMode::Albums,
                tagger::initial_album_query(&album_files, album_dir.as_deref()),
            )
        } else {
            (
                SearchMode::Tracks,
                target_file
                    .as_deref()
                    .map(tagger::initial_query_from_file)
                    .unwrap_or_default(),
            )
        };
        let auto_search = !initial_query.is_empty();

        let mut app = Self {
            query: initial_query,
            mode,
            filter: None,
            artist_filter: String::new(),
            artist_input_active: false,
            results: vec![],
            selected: 0,
            input_active: false,
            loading: false,
            should_quit: false,
            providers,
            statuses,
            errors: vec![],
            pending: 0,
            cover_url: None,
            cover: None,
            target_file,
            album_files,
            notice: None,
            config: AppConfig::load(),
            config_open: false,
            config_selected: 0,
            cover_cache: HashMap::new(),
            client,
            picker,
            rx,
            tx,
        };

        if auto_search {
            app.start_search();
        }
        app
    }

    pub fn has_target(&self) -> bool {
        self.target_file.is_some() || !self.album_files.is_empty()
    }

    pub fn filtered_results(&self) -> Vec<&SearchItem> {
        let artist_needle = self.artist_filter.trim().to_lowercase();
        self.results
            .iter()
            .filter(|item| match &self.filter {
                Some(provider) => item.provider() == provider,
                None => true,
            })
            .filter(|item| {
                if artist_needle.is_empty() {
                    true
                } else {
                    item.matches_artist(&artist_needle)
                }
            })
            .collect()
    }

    pub async fn run<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<()> {
        while !self.should_quit {
            while let Ok(msg) = self.rx.try_recv() {
                self.handle(msg);
            }
            terminal.draw(|f| ui::draw(f, self))?;
            if event::poll(Duration::from_millis(80))? {
                if let Event::Key(k) = event::read()? {
                    self.key(k);
                }
            }
        }
        Ok(())
    }

    fn handle(&mut self, msg: EventMsg) {
        match msg {
            EventMsg::Tracks(_p, v) => {
                self.results.extend(v.into_iter().map(SearchItem::Track));
                self.results.sort_by_key(|x| x.title().to_lowercase());
                self.pending = self.pending.saturating_sub(1);
                self.loading = self.pending > 0;
                self.sync_cover();
            }
            EventMsg::Albums(_p, v) => {
                self.results.extend(v.into_iter().map(SearchItem::Album));
                self.results.sort_by_key(|x| x.title().to_lowercase());
                self.pending = self.pending.saturating_sub(1);
                self.loading = self.pending > 0;
                self.sync_cover();
            }
            EventMsg::Resolved(_p, item) => {
                if let Some(it) = item {
                    self.mode = match &it {
                        SearchItem::Track(_) => SearchMode::Tracks,
                        SearchItem::Album(_) => SearchMode::Albums,
                    };
                    self.filter = None;
                    self.results.push(it);
                }
                self.pending = self.pending.saturating_sub(1);
                self.loading = self.pending > 0;
                self.sync_cover();
            }
            EventMsg::Error(p, e) => {
                self.errors.push(format!("{}: {}", p.label(), e));
                self.pending = self.pending.saturating_sub(1);
                self.loading = self.pending > 0;
            }
            EventMsg::Cover(url, img, bytes) => {
                if self.cover_cache.len() >= 64 {
                    self.cover_cache.clear();
                }
                self.cover_cache.insert(url.clone(), (img.clone(), bytes));
                if self.cover_url.as_deref() == Some(url.as_str()) {
                    self.cover = Some(self.picker.new_resize_protocol(img));
                }
            }
            EventMsg::TagResult(res) => match res {
                Ok((new_path, msg)) => {
                    self.target_file = Some(new_path);
                    self.notice = Some(msg);
                }
                Err(err) => self.errors.push(format!("Запись тегов: {}", err)),
            },
            EventMsg::Notice(msg) => self.notice = Some(msg),
            EventMsg::AlbumTagResult(res) => match res {
                Ok((new_paths, msg)) => {
                    self.album_files = new_paths;
                    self.notice = Some(msg);
                }
                Err(err) => self.errors.push(format!("Запись альбома: {}", err)),
            },
            EventMsg::DownloadResult(res) => match res {
                Ok(msg) => self.notice = Some(msg),
                Err(err) => self.errors.push(format!("Скачивание: {}", err)),
            },
        }
    }

    fn sync_cover(&mut self) {
        let urls = self
            .filtered_results()
            .get(self.selected)
            .map(|item| item.artwork_urls())
            .unwrap_or_default();
        let next_url = urls.first().cloned();

        if next_url == self.cover_url {
            return;
        }

        self.cover_url = next_url;
        let Some(primary_url) = self.cover_url.clone() else {
            self.cover = None;
            return;
        };

        if let Some((cached_img, _)) = self.cover_cache.get(&primary_url) {
            self.cover = Some(self.picker.new_resize_protocol(cached_img.clone()));
            return;
        }

        self.cover = None;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let Some(raw) = fetch_cover_bytes(&client, None, urls).await else {
                return;
            };
            let raw_clone = raw.clone();
            let Ok(Ok(img)) =
                tokio::task::spawn_blocking(move || image::load_from_memory(&raw_clone)).await
            else {
                return;
            };
            let _ = tx.send(EventMsg::Cover(primary_url, img, raw));
        });
    }

    fn write_tags(&mut self) {
        let Some(item) = self.filtered_results().get(self.selected).cloned().cloned() else {
            return;
        };

        let cover_urls = item.artwork_urls();
        let cached_bytes = cover_urls
            .first()
            .and_then(|u| self.cover_cache.get(u))
            .map(|(_, b)| b.clone());

        if let Some(path) = self.target_file.clone() {
            self.notice = Some("Запись метаданных...".into());
            let client = self.client.clone();
            let tx = self.tx.clone();
            let naming = self.config.track_naming;

            tokio::spawn(async move {
                let cover_bytes = fetch_cover_bytes(&client, cached_bytes, cover_urls).await;
                let res = tokio::task::spawn_blocking(move || {
                    tagger::write_metadata(&path, &item, cover_bytes.as_deref(), naming, None)
                })
                .await;

                let msg = match res {
                    Ok(Ok(new_path)) => {
                        let file_name = new_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("файл")
                            .to_string();
                        Ok((new_path, format!("Сохранено: {}", file_name)))
                    }
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                let _ = tx.send(EventMsg::TagResult(msg));
            });
            return;
        }

        if !self.album_files.is_empty() {
            let SearchItem::Album(mut album) = item else {
                self.notice = Some("Переключитесь в режим Альбомы (Tab) и выберите альбом".into());
                return;
            };

            self.notice = Some(format!(
                "Загрузка треклиста и запись в {} файлов...",
                self.album_files.len()
            ));

            let paths = self.album_files.clone();
            let client = self.client.clone();
            let tx = self.tx.clone();
            let album_naming = self.config.album_naming;
            let number_tracks = self.config.number_album_tracks;
            let provider = self
                .providers
                .iter()
                .find(|p| p.provider() == album.provider)
                .cloned();

            tokio::spawn(async move {
                let cover_bytes = fetch_cover_bytes(&client, cached_bytes, cover_urls).await;

                if album.tracks.is_empty() {
                    if let Some(p) = provider {
                        if let Ok(tracks) = p.get_album_tracks(&album.provider_id).await {
                            album.tracks = tracks;
                        }
                    }
                }

                let res = tokio::task::spawn_blocking(move || {
                    tagger::write_album_metadata(
                        &paths,
                        &album,
                        cover_bytes.as_deref(),
                        album_naming,
                        number_tracks,
                    )
                })
                .await;

                let msg = match res {
                    Ok(Ok(summary)) => Ok((
                        summary.updated_paths,
                        format!(
                            "Альбом записан: {} файлов (совпало треков: {}/{})",
                            summary.total, summary.matched, summary.total
                        ),
                    )),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                let _ = tx.send(EventMsg::AlbumTagResult(msg));
            });
        }
    }

    fn download_selected(&mut self) {
        let Some(item) = self.filtered_results().get(self.selected).cloned().cloned() else {
            return;
        };

        let cover_urls = item.artwork_urls();
        let cached_bytes = cover_urls
            .first()
            .and_then(|u| self.cover_cache.get(u))
            .map(|(_, b)| b.clone());
        let client = self.client.clone();
        let tx = self.tx.clone();

        match item {
            SearchItem::Track(ref track) => {
                let Some(provider) = self
                    .providers
                    .iter()
                    .find(|p| p.provider() == track.provider)
                    .cloned()
                else {
                    return;
                };

                let track_provider = track.provider.clone();
                let track_id = track.provider_id.clone();
                let track_naming = self.config.track_naming;
                self.notice = Some(format!("Скачивание {}...", track.title));

                tokio::spawn(async move {
                    let result: Result<String> = async {
                        let cwd = std::env::current_dir()?;
                        let cover_bytes = fetch_cover_bytes(&client, cached_bytes, cover_urls).await;

                        if track_provider == Provider::SoundCloud {
                            match provider.download_track(&track_id).await {
                                Ok((audio_bytes, ext)) => {
                                    let out_path = tagger::unique_track_path(
                                        &cwd,
                                        &item,
                                        ext,
                                        track_naming,
                                        None,
                                    );
                                    let item_clone = item.clone();
                                    let final_path = tokio::task::spawn_blocking(
                                        move || -> Result<PathBuf> {
                                            write_audio_with_remux(&out_path, &audio_bytes, ext)?;
                                            tagger::write_metadata(
                                                &out_path,
                                                &item_clone,
                                                cover_bytes.as_deref(),
                                                track_naming,
                                                None,
                                            )
                                        },
                                    )
                                    .await??;

                                    let name = final_path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("трек")
                                        .to_string();
                                    Ok(format!("Скачано: {}", name))
                                }
                                Err(e) if e.to_string().contains("GO_PLUS_SNIPPED") => {
                                    let _ = tx.send(EventMsg::Notice(
                                        "Go+ превью → поиск полной версии через yt-dlp..."
                                            .into(),
                                    ));
                                    let item_clone = item.clone();
                                    let final_path = tokio::task::spawn_blocking(
                                        move || -> Result<PathBuf> {
                                            download_with_ytdlp(
                                                &cwd,
                                                &item_clone,
                                                cover_bytes.as_deref(),
                                                track_naming,
                                                None,
                                            )
                                        },
                                    )
                                    .await??;

                                    let name = final_path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("трек")
                                        .to_string();
                                    Ok(format!("Скачано (Go+ → yt-dlp): {}", name))
                                }
                                Err(e) => Err(e),
                            }
                        } else {
                            let item_clone = item.clone();
                            let final_path =
                                tokio::task::spawn_blocking(move || -> Result<PathBuf> {
                                    download_with_ytdlp(
                                        &cwd,
                                        &item_clone,
                                        cover_bytes.as_deref(),
                                        track_naming,
                                        None,
                                    )
                                })
                                .await??;

                            let name = final_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("трек")
                                .to_string();
                            Ok(format!("Скачано (yt-dlp): {}", name))
                        }
                    }
                    .await;

                    let _ = tx.send(EventMsg::DownloadResult(
                        result.map_err(|e| e.to_string()),
                    ));
                });
            }
            SearchItem::Album(mut album) => {
                let Some(provider) = self
                    .providers
                    .iter()
                    .find(|p| p.provider() == album.provider)
                    .cloned()
                else {
                    return;
                };

                self.notice = Some(format!("Загрузка треклиста {}...", album.title));
                let album_naming = self.config.album_naming;
                let album_dir_naming = self.config.album_dir_naming;
                let number_tracks = self.config.number_album_tracks;

                tokio::spawn(async move {
                    let result: Result<String> = async {
                        let cwd = std::env::current_dir()?;
                        let cover_bytes = fetch_cover_bytes(&client, cached_bytes, cover_urls).await;

                        if album.tracks.is_empty() {
                            album.tracks = provider.get_album_tracks(&album.provider_id).await?;
                        }
                        if album.tracks.is_empty() {
                            return Err(anyhow::anyhow!("Не удалось получить треклист альбома"));
                        }

                        let artists_str = album
                            .artists
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let clean_title = tagger::sanitize_filename_part(&album.title);
                        let clean_artists = tagger::sanitize_filename_part(&artists_str);
                        let dir_name = match album_dir_naming {
                            AlbumDirNaming::AlbumOnly => {
                                if !clean_title.is_empty() {
                                    clean_title
                                } else if !clean_artists.is_empty() {
                                    clean_artists
                                } else {
                                    "Album".into()
                                }
                            }
                            AlbumDirNaming::AlbumArtist => {
                                match (clean_title.is_empty(), clean_artists.is_empty()) {
                                    (false, false) => format!("{} - {}", clean_title, clean_artists),
                                    (false, true) => clean_title,
                                    (true, false) => clean_artists,
                                    (true, true) => "Album".into(),
                                }
                            }
                        };

                        let album_dir = cwd.join(&dir_name);
                        std::fs::create_dir_all(&album_dir)?;

                        let album_ref = AlbumRef {
                            id: Some(album.provider_id.clone()),
                            title: album.title.clone(),
                            url: Some(album.url.clone()),
                            release_date: album.release_date.clone(),
                            artwork: album.artwork.clone(),
                        };

                        let total = album.tracks.len();
                        let mut ok_count = 0usize;
                        let mut last_err: Option<String> = None;

                        for (idx, tr) in album.tracks.iter().enumerate() {
                            let _ = tx.send(EventMsg::Notice(format!(
                                "Альбом: {}/{} — {}",
                                idx + 1,
                                total,
                                tr.title
                            )));

                            let artists = if tr.artists.is_empty() {
                                album.artists.clone()
                            } else {
                                tr.artists.clone()
                            };

                            let track_item = SearchItem::Track(Track {
                                provider: album.provider.clone(),
                                provider_id: tr
                                    .provider_id
                                    .clone()
                                    .unwrap_or_else(|| album.provider_id.clone()),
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
                            });

                            let dir_clone = album_dir.clone();
                            let cover_clone = cover_bytes.clone();
                            let number_prefix = if number_tracks {
                                Some(tr.position)
                            } else {
                                None
                            };

                            let dl: Result<PathBuf> = if album.provider == Provider::SoundCloud {
                                if let Some(tid) = tr.provider_id.as_deref() {
                                    match provider.download_track(tid).await {
                                        Ok((audio_bytes, ext)) => {
                                            let out_path = tagger::unique_track_path(
                                                &dir_clone,
                                                &track_item,
                                                ext,
                                                album_naming,
                                                number_prefix,
                                            );
                                            tokio::task::spawn_blocking(move || -> Result<PathBuf> {
                                                write_audio_with_remux(
                                                    &out_path,
                                                    &audio_bytes,
                                                    ext,
                                                )?;
                                                tagger::write_metadata(
                                                    &out_path,
                                                    &track_item,
                                                    cover_clone.as_deref(),
                                                    album_naming,
                                                    number_prefix,
                                                )
                                            })
                                            .await
                                            .map_err(|e| anyhow::anyhow!(e))
                                            .and_then(|r| r)
                                        }
                                        Err(e) if e.to_string().contains("GO_PLUS_SNIPPED") => {
                                            tokio::task::spawn_blocking(move || {
                                                download_with_ytdlp(
                                                    &dir_clone,
                                                    &track_item,
                                                    cover_clone.as_deref(),
                                                    album_naming,
                                                    number_prefix,
                                                )
                                            })
                                            .await
                                            .map_err(|e| anyhow::anyhow!(e))
                                            .and_then(|r| r)
                                        }
                                        Err(e) => Err(e),
                                    }
                                } else {
                                    tokio::task::spawn_blocking(move || {
                                        download_with_ytdlp(
                                            &dir_clone,
                                            &track_item,
                                            cover_clone.as_deref(),
                                            album_naming,
                                            number_prefix,
                                        )
                                    })
                                    .await
                                    .map_err(|e| anyhow::anyhow!(e))
                                    .and_then(|r| r)
                                }
                            } else {
                                tokio::task::spawn_blocking(move || {
                                    download_with_ytdlp(
                                        &dir_clone,
                                        &track_item,
                                        cover_clone.as_deref(),
                                        album_naming,
                                        number_prefix,
                                    )
                                })
                                .await
                                .map_err(|e| anyhow::anyhow!(e))
                                .and_then(|r| r)
                            };

                            match dl {
                                Ok(_) => ok_count += 1,
                                Err(e) => last_err = Some(e.to_string()),
                            }
                        }

                        if ok_count == 0 {
                            if let Some(err) = last_err {
                                return Err(anyhow::anyhow!(err));
                            }
                        }

                        Ok(format!(
                            "Альбом скачан ({}/{}): {}",
                            ok_count, total, dir_name
                        ))
                    }
                    .await;

                    let _ = tx.send(EventMsg::DownloadResult(
                        result.map_err(|e| e.to_string()),
                    ));
                });
            }
        }
    }

    fn cycle_filter(&mut self) {
        self.filter = match &self.filter {
            None => self.statuses.first().map(|(p, _)| p.clone()),
            Some(current) => {
                let pos = self.statuses.iter().position(|(p, _)| p == current);
                match pos {
                    Some(i) if i + 1 < self.statuses.len() => Some(self.statuses[i + 1].0.clone()),
                    _ => None,
                }
            }
        };
        if self.mode == SearchMode::Playlists && self.filter != Some(Provider::SoundCloud) {
            self.mode = SearchMode::Tracks;
            self.results.clear();
        }
        self.selected = 0;
        self.sync_cover();
    }

    fn set_filter_index(&mut self, idx: usize) {
        if idx == 0 {
            self.filter = None;
        } else if let Some((provider, _)) = self.statuses.get(idx - 1) {
            if self.filter.as_ref() == Some(provider) {
                self.filter = None;
            } else {
                self.filter = Some(provider.clone());
            }
        }
        if self.mode == SearchMode::Playlists && self.filter != Some(Provider::SoundCloud) {
            self.mode = SearchMode::Tracks;
            self.results.clear();
        }
        self.selected = 0;
        self.sync_cover();
    }

    fn open_selected(&self) {
        if let Some(item) = self.filtered_results().get(self.selected) {
            let _ = open::that(item.url());
        }
    }

    fn step_config_option(&mut self, forward: bool) {
        match self.config_selected {
            0 => self.config.track_naming = self.config.track_naming.toggle(),
            1 => self.config.album_naming = self.config.album_naming.toggle(),
            2 => self.config.album_dir_naming = self.config.album_dir_naming.toggle(),
            3 => self.config.number_album_tracks = !self.config.number_album_tracks,
            4 => {
                self.config.theme = if forward {
                    self.config.theme.next()
                } else {
                    self.config.theme.prev()
                };
            }
            5 => self.config.lang = self.config.lang.toggle(),
            _ => {}
        }
        let _ = self.config.save();
    }

    fn key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(k.code, KeyCode::Char(c) if normalize_hotkey(c) == 'c')
        {
            self.should_quit = true;
            return;
        }
        if self.config_open {
            if self.artist_input_active {
            if k.modifiers.contains(KeyModifiers::CONTROL)
                && matches!(k.code, KeyCode::Char(c) if normalize_hotkey(c) == 'u')
            {
                self.artist_filter.clear();
                self.selected = 0;
                self.sync_cover();
                return;
            }
            match k.code {
                KeyCode::Esc | KeyCode::Enter => self.artist_input_active = false,
                KeyCode::Backspace => {
                    self.artist_filter.pop();
                    self.selected = 0;
                    self.sync_cover();
                }
                KeyCode::Char(c) => {
                    self.artist_filter.push(c);
                    self.selected = 0;
                    self.sync_cover();
                }
                _ => {}
            }
            return;
        }
        match k.code {
                KeyCode::Esc => self.config_open = false,
                KeyCode::Up => self.config_selected = self.config_selected.saturating_sub(1),
                KeyCode::Down => self.config_selected = (self.config_selected + 1).min(5),
                KeyCode::Left => self.step_config_option(false),
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right => {
                    self.step_config_option(true)
                }
                KeyCode::Char(c) if matches!(normalize_hotkey(c), 'c' | 'q') => {
                    self.config_open = false
                }
                _ => {}
            }
            return;
        }
        if self.artist_input_active {
            if k.modifiers.contains(KeyModifiers::CONTROL)
                && matches!(k.code, KeyCode::Char(c) if normalize_hotkey(c) == 'u')
            {
                self.artist_filter.clear();
                self.selected = 0;
                self.sync_cover();
                return;
            }
            match k.code {
                KeyCode::Esc | KeyCode::Enter => self.artist_input_active = false,
                KeyCode::Backspace => {
                    self.artist_filter.pop();
                    self.selected = 0;
                    self.sync_cover();
                }
                KeyCode::Char(c) => {
                    self.artist_filter.push(c);
                    self.selected = 0;
                    self.sync_cover();
                }
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Esc => self.input_active = false,
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.sync_cover();
            }
            KeyCode::Down => {
                let max = self.filtered_results().len().saturating_sub(1);
                self.selected = (self.selected + 1).min(max);
                self.sync_cover();
            }
            KeyCode::Enter => {
                if self.input_active {
                    if !self.query.trim().is_empty() {
                        self.input_active = false;
                        self.start_search();
                    }
                } else {
                    self.open_selected();
                }
            }
            KeyCode::Backspace if self.input_active => {
                self.query.pop();
            }
            KeyCode::Char(c) if self.input_active => self.query.push(c),
            KeyCode::Tab if !self.input_active => {
                let is_sc = self.filter == Some(Provider::SoundCloud);
                self.mode = match self.mode {
                    SearchMode::Tracks => SearchMode::Albums,
                    SearchMode::Albums if is_sc => SearchMode::Playlists,
                    SearchMode::Albums | SearchMode::Playlists => SearchMode::Tracks,
                };
                self.results.clear();
                self.selected = 0;
                self.sync_cover();
                if !self.query.trim().is_empty() {
                    self.start_search();
                }
            }
            KeyCode::Char(c) if !self.input_active => match normalize_hotkey(c) {
                'q' => self.should_quit = true,
                '/' | 'i' => self.input_active = true,
                'f' => self.cycle_filter(),
                '0'..='9' => self.set_filter_index((c as u8 - b'0') as usize),
                'o' => self.open_selected(),
                'd' => self.download_selected(),
                'c' => self.config_open = true,
                'a' => self.artist_input_active = true,
                'w' if self.has_target() => self.write_tags(),
                _ => {}
            },
            _ => {}
        }
    }

    fn start_search(&mut self) {
        if self.query.trim().is_empty() {
            return;
        }
        self.results.clear();
        self.selected = 0;
        self.cover_url = None;
        self.cover = None;
        self.notice = None;
        self.loading = true;
        self.errors.clear();
        self.pending = self.providers.iter().filter(|p| p.configured()).count();
        if self.pending == 0 {
            self.loading = false;
            self.errors
                .push("Нет настроенных провайдеров. Заполните .env".into());
            return;
        }
        let q = self.query.trim().to_string();
        if q.starts_with("http://") || q.starts_with("https://") {
            for p in self.providers.iter().cloned() {
                let tx = self.tx.clone();
                let url = q.clone();
                tokio::spawn(async move {
                    if !p.configured() {
                        return;
                    }
                    let r = p
                        .resolve_url(&url)
                        .await
                        .map(|opt| EventMsg::Resolved(p.provider(), opt));
                    let _ = tx.send(
                        r.unwrap_or_else(|e| EventMsg::Error(p.provider(), e.to_string())),
                    );
                });
            }
            return;
        }

        let mode = self.mode;
        if mode == SearchMode::Playlists {
            self.pending = self
                .providers
                .iter()
                .filter(|p| p.configured() && p.provider() == Provider::SoundCloud)
                .count();
        }
        for p in self.providers.iter().cloned() {
            if mode == SearchMode::Playlists && p.provider() != Provider::SoundCloud {
                continue;
            }
            let tx = self.tx.clone();
            let query = q.clone();
            tokio::spawn(async move {
                if !p.configured() {
                    return;
                }
                let r = match mode {
                    SearchMode::Tracks => p
                        .search_tracks(&query)
                        .await
                        .map(|v| EventMsg::Tracks(p.provider(), v)),
                    SearchMode::Albums => p
                        .search_albums(&query)
                        .await
                        .map(|v| EventMsg::Albums(p.provider(), v)),
                    SearchMode::Playlists => p
                        .search_playlists(&query)
                        .await
                        .map(|v| EventMsg::Albums(p.provider(), v)),
                };
                let _ = tx.send(r.unwrap_or_else(|e| EventMsg::Error(p.provider(), e.to_string())));
            });
        }
    }
}

fn normalize_hotkey(c: char) -> char {
    match c {
        'й' | 'Й' | 'Q' => 'q',
        'ц' | 'Ц' | 'W' => 'w',
        'ш' | 'Ш' | 'I' => 'i',
        'щ' | 'Щ' | 'O' => 'o',
        'а' | 'А' | 'F' => 'f',
        'ф' | 'Ф' | 'A' => 'a',
        'в' | 'В' | 'D' => 'd',
        'с' | 'С' | 'C' => 'c',
        'г' | 'Г' | 'U' => 'u',
        other => other,
    }
}

fn write_audio_with_remux(out_path: &std::path::Path, bytes: &[u8], ext: &str) -> Result<()> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp_in = std::env::temp_dir().join(format!(
        "music_search_raw_{}_{}.{}",
        std::process::id(),
        stamp,
        ext
    ));
    let tmp_out = std::env::temp_dir().join(format!(
        "music_search_remux_{}_{}.{}",
        std::process::id(),
        stamp,
        ext
    ));

    std::fs::write(&tmp_in, bytes)?;

    let mut args = vec![
        "-y".to_string(),
        "-v".to_string(),
        "error".to_string(),
        "-i".to_string(),
        tmp_in.display().to_string(),
        "-c".to_string(),
        "copy".to_string(),
    ];
    if ext == "m4a" {
        args.push("-movflags".to_string());
        args.push("+faststart".to_string());
    }
    args.push(tmp_out.display().to_string());

    let remux_ok = std::process::Command::new("ffmpeg")
        .args(&args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && tmp_out
            .metadata()
            .map(|m| m.len() > 0)
            .unwrap_or(false);

    let src = if remux_ok { &tmp_out } else { &tmp_in };
    if std::fs::rename(src, out_path).is_err() {
        std::fs::copy(src, out_path)?;
    }

    let _ = std::fs::remove_file(&tmp_in);
    let _ = std::fs::remove_file(&tmp_out);
    Ok(())
}

fn download_with_ytdlp(
    cwd: &std::path::Path,
    item: &SearchItem,
    cover_bytes: Option<&[u8]>,
    naming: FileNaming,
    number_prefix: Option<u32>,
) -> Result<PathBuf> {
    let SearchItem::Track(t) = item else {
        return Err(anyhow::anyhow!("Скачивание поддерживается только для треков"));
    };

    let artists = t
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let target = if t.provider == Provider::YouTubeMusic && t.url.contains("watch?v=") {
        t.url.clone()
    } else if artists.is_empty() {
        format!("ytsearch1:{}", t.title)
    } else {
        format!("ytsearch1:{} - {}", artists, t.title)
    };

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let tmp_base = std::env::temp_dir().join(format!("music_search_{}_{}", std::process::id(), stamp));
    let tmp_tmpl = format!("{}.%(ext)s", tmp_base.display());
    let tmp_mp3 = tmp_base.with_extension("mp3");

    let output = std::process::Command::new("yt-dlp")
        .args([
            "--no-playlist",
            "--quiet",
            "--no-warnings",
            "-x",
            "--audio-format",
            "mp3",
            "--audio-quality",
            "0",
            "-o",
            &tmp_tmpl,
            &target,
        ])
        .output()
        .map_err(|e| anyhow::anyhow!("Не удалось запустить yt-dlp: {}", e))?;

    if !output.status.success() {
        let _ = std::fs::remove_file(&tmp_mp3);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow::anyhow!(
            "yt-dlp завершился с ошибкой: {}",
            stderr.trim()
        ));
    }

    if !tmp_mp3.is_file() {
        return Err(anyhow::anyhow!("yt-dlp не создал выходной mp3-файл"));
    }

    let out_path = tagger::unique_track_path(cwd, item, "mp3", naming, number_prefix);
    if std::fs::rename(&tmp_mp3, &out_path).is_err() {
        std::fs::copy(&tmp_mp3, &out_path)?;
        let _ = std::fs::remove_file(&tmp_mp3);
    }

    tagger::write_metadata(&out_path, item, cover_bytes, naming, number_prefix)
}

async fn fetch_cover_bytes(
    client: &Client,
    cached_bytes: Option<Vec<u8>>,
    cover_urls: Vec<String>,
) -> Option<Vec<u8>> {
    if let Some(bytes) = cached_bytes {
        return Some(bytes);
    }
    for url in cover_urls {
        let Ok(resp) = client.get(&url).send().await else {
            continue;
        };
        let Ok(ok) = resp.error_for_status() else {
            continue;
        };
        if let Ok(bytes) = ok.bytes().await {
            return Some(bytes.to_vec());
        }
    }
    None
}
