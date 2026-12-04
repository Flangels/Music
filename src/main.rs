mod app;
mod config;
mod models;
mod providers;
mod tagger;
mod ui;

use std::{path::PathBuf, sync::Arc};

use anyhow::{anyhow, Result};
use crossterm::{
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use ratatui_image::picker::Picker;
use reqwest::Client;

struct CliArgs {
    target_file: Option<PathBuf>,
    album_files: Vec<PathBuf>,
    album_dir: Option<PathBuf>,
}

fn parse_args() -> Result<CliArgs> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    let mut target_file: Option<PathBuf> = None;
    let mut album_files: Vec<PathBuf> = Vec::new();
    let mut album_dir: Option<PathBuf> = None;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("Использование:");
                println!("  music-search");
                println!("  music-search -s <путь_к_аудиофайлу>");
                println!("  music-search -a <папка_или_файлы...>");
                println!("Опции:");
                println!("  -s, --source <файл>          Загрузить один аудиофайл для поиска и записи тегов");
                println!("  -a, --album <путь...>        Загрузить папку или список файлов для массовой разметки альбома");
                std::process::exit(0);
            }
            "-s" | "--source" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| anyhow!("После {} укажите путь к аудиофайлу", args[i - 1]))?;
                target_file = Some(PathBuf::from(val));
                i += 1;
            }
            "-a" | "--album" => {
                let flag = &args[i];
                i += 1;
                let mut count = 0;
                while i < args.len() && !args[i].starts_with('-') {
                    let p = PathBuf::from(&args[i]);
                    if p.is_dir() {
                        if album_dir.is_none() {
                            album_dir = Some(p.clone());
                        }
                        let mut dir_files = Vec::new();
                        for entry in std::fs::read_dir(&p)? {
                            let entry = entry?;
                            let ep = entry.path();
                            if ep.is_file() && tagger::is_audio_file(&ep) {
                                dir_files.push(ep);
                            }
                        }
                        dir_files.sort();
                        album_files.extend(dir_files);
                    } else if p.is_file() {
                        album_files.push(p);
                    } else {
                        return Err(anyhow!("Путь не найден: {}", p.display()));
                    }
                    count += 1;
                    i += 1;
                }
                if count == 0 {
                    return Err(anyhow!("После {} укажите папку или пути к файлам", flag));
                }
            }
            other => {
                return Err(anyhow!(
                    "Неизвестный аргумент: {}. Используйте -s <файл>, -a <папка/файлы> или --help",
                    other
                ));
            }
        }
    }

    if target_file.is_some() && !album_files.is_empty() {
        return Err(anyhow!("Нельзя одновременно использовать -s и -a"));
    }

    if let Some(ref path) = target_file {
        if !path.is_file() {
            return Err(anyhow!("Файл не найден: {}", path.display()));
        }
    }

    if album_dir.is_some() && album_files.is_empty() {
        return Err(anyhow!("В указанной папке не найдено аудиофайлов"));
    }

    Ok(CliArgs {
        target_file,
        album_files,
        album_dir,
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let cli = parse_args()?;

    let client = Client::builder().user_agent("music-search/0.1").build()?;
    let providers: Vec<Arc<dyn providers::MusicProvider>> = vec![
        Arc::new(providers::itunes::ITunes::new(client.clone())) as Arc<dyn providers::MusicProvider>,
        Arc::new(providers::deezer::Deezer::new(client.clone())),
        Arc::new(providers::youtube_music::YouTubeMusic::new(client.clone())),
        Arc::new(providers::spotify::Spotify::new(client.clone())),
        Arc::new(providers::soundcloud::SoundCloud::new(client.clone())),
        Arc::new(providers::apple_music::AppleMusic::new(client.clone())),
        Arc::new(providers::yandex::Yandex::new(client.clone())),
    ]
    .into_iter()
    .filter(|p| p.configured())
    .collect();

    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::from_fontsize((8, 16)));
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = app::App::new(
        providers,
        client,
        picker,
        cli.target_file,
        cli.album_files,
        cli.album_dir,
    );
    let result = app.run(&mut terminal).await;

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}
