use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use image::DynamicImage;
use ratatui::{backend::Backend, Terminal};
use ratatui_image::{picker::Picker, protocol::StatefulProtocol};
use reqwest::Client;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{models::*, providers::MusicProvider, tagger, ui};

pub enum EventMsg {
    Tracks(Provider, Vec<Track>),
    Albums(Provider, Vec<Album>),
    Error(Provider, String),
    Cover(String, DynamicImage, Vec<u8>),
    TagResult(Result<(PathBuf, String), String>),
    AlbumTagResult(Result<(Vec<PathBuf>, String), String>),
    DownloadResult(Result<String, String>),
}

pub struct App {
    pub query: String,
    pub mode: SearchMode,
    pub filter: Option<Provider>,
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
            results: vec![],
            selected: 0,
            input_active: !auto_search,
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
        self.results
            .iter()
            .filter(|item| match &self.filter {
                Some(provider) => item.provider() == provider,
                None => true,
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

            tokio::spawn(async move {
                let cover_bytes = fetch_cover_bytes(&client, cached_bytes, cover_urls).await;
                let res = tokio::task::spawn_blocking(move || {
                    tagger::write_metadata(&path, &item, cover_bytes.as_deref())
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
                    tagger::write_album_metadata(&paths, &album, cover_bytes.as_deref())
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
        let SearchItem::Track(ref track) = item else {
            self.notice = Some("Скачивание доступно только для треков (SoundCloud)".into());
            return;
        };
        let Some(provider) = self
            .providers
            .iter()
            .find(|p| p.provider() == track.provider)
            .cloned()
        else {
            return;
        };

        let track_id = track.provider_id.clone();
        let cover_urls = item.artwork_urls();
        let cached_bytes = cover_urls
            .first()
            .and_then(|u| self.cover_cache.get(u))
            .map(|(_, b)| b.clone());

        self.notice = Some(format!("Скачивание {}...", track.title));
        let client = self.client.clone();
        let tx = self.tx.clone();

        tokio::spawn(async move {
            let result: Result<String> = async {
                let (audio_bytes, ext) = provider.download_track(&track_id).await?;

                let cwd = std::env::current_dir()?;
                let out_path = tagger::unique_track_path(&cwd, &item, ext);
                let cover_bytes = fetch_cover_bytes(&client, cached_bytes, cover_urls).await;
                let item_clone = item.clone();
                let final_path = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
                    std::fs::write(&out_path, &audio_bytes)?;
                    tagger::write_metadata(&out_path, &item_clone, cover_bytes.as_deref())
                })
                .await??;

                let name = final_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("трек")
                    .to_string();
                Ok(format!("Скачано: {}", name))
            }
            .await;

            let _ = tx.send(EventMsg::DownloadResult(
                result.map_err(|e| e.to_string()),
            ));
        });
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
        self.selected = 0;
        self.sync_cover();
    }

    fn open_selected(&self) {
        if let Some(item) = self.filtered_results().get(self.selected) {
            let _ = open::that(item.url());
        }
    }

    fn key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(k.code, KeyCode::Char(c) if normalize_hotkey(c) == 'c')
        {
            self.should_quit = true;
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
                self.mode = match self.mode {
                    SearchMode::Tracks => SearchMode::Albums,
                    SearchMode::Albums => SearchMode::Tracks,
                };
                self.results.clear();
                self.selected = 0;
                self.sync_cover();
            }
            KeyCode::Char(c) if !self.input_active => match normalize_hotkey(c) {
                'q' => self.should_quit = true,
                '/' | 'i' => self.input_active = true,
                'f' => self.cycle_filter(),
                '0'..='9' => self.set_filter_index((c as u8 - b'0') as usize),
                'o' => self.open_selected(),
                'd' => self.download_selected(),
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
        let q = self.query.clone();
        let mode = self.mode;
        for p in self.providers.iter().cloned() {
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
        'в' | 'В' | 'D' => 'd',
        'с' | 'С' | 'C' => 'c',
        other => other,
    }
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
