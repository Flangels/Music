use ratatui::{prelude::*, widgets::*};
use ratatui_image::StatefulImage;

use crate::{app::App, config::AppConfig, models::*};

fn tr(en: bool, ru_text: &'static str, en_text: &'static str) -> &'static str {
    if en {
        en_text
    } else {
        ru_text
    }
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let en = app.config.lang.is_en();
    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(2),
        ])
        .split(f.area());

    let mode = match app.mode {
        SearchMode::Tracks => tr(en, "Треки", "Tracks"),
        SearchMode::Albums => tr(en, "Альбомы", "Albums"),
        SearchMode::Playlists => tr(en, "Плейлисты", "Playlists"),
    };
    let filter_label = app
        .filter
        .as_ref()
        .map(|p| p.label())
        .unwrap_or_else(|| tr(en, "Все", "All"));
    let file_info = if let Some(name) = app
        .target_file
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    {
        format!("   {}: {}", tr(en, "Файл", "File"), name)
    } else if !app.album_files.is_empty() {
        format!(
            "   {}: {} {}",
            tr(en, "Альбом", "Album"),
            app.album_files.len(),
            tr(en, "файл(ов)", "file(s)")
        )
    } else {
        String::new()
    };

    let accent = app.config.theme.color();
    let title = Paragraph::new(Line::from(vec![
        Span::styled(
            " MUSIC SEARCH ",
            Style::default()
                .fg(Color::Black)
                .bg(accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  {}: {}   {}: {}{}   / {}   Tab {}   f {}",
            tr(en, "Режим", "Mode"),
            mode,
            tr(en, "Фильтр", "Filter"),
            filter_label,
            file_info,
            tr(en, "поиск", "search"),
            tr(en, "режим", "mode"),
            tr(en, "фильтр", "filter")
        )),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(accent)),
    );
    f.render_widget(title, root[0]);

    let search_row = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(66), Constraint::Percentage(34)])
        .split(root[1]);

    let input = Paragraph::new(format!(
        "{}{}",
        if app.input_active { "> " } else { "  " },
        app.query
    ))
    .style(if app.input_active {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default()
    })
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(tr(en, "Запрос", "Query")),
    );
    f.render_widget(input, search_row[0]);

    let artist_input = Paragraph::new(format!(
        "{}{}",
        if app.artist_input_active { "> " } else { "  " },
        app.artist_filter
    ))
    .style(if app.artist_input_active {
        Style::default().fg(Color::Yellow)
    } else if !app.artist_filter.is_empty() {
        Style::default().fg(accent)
    } else {
        Style::default()
    })
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(tr(en, "Артист (a)", "Artist filter (a)")),
    );
    f.render_widget(artist_input, search_row[1]);

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(66), Constraint::Percentage(34)])
        .split(root[2]);

    let (items, list_title, selected_idx, detail_lines) = {
        let filtered = app.filtered_results();
        let items = filtered
            .iter()
            .enumerate()
            .map(|(i, x)| {
                let line = format!(
                    "{} {}  {}  [{}]",
                    if i == app.selected { "▶" } else { " " },
                    x.title(),
                    x.subtitle(),
                    x.provider().label()
                );
                ListItem::new(line).style(if i == app.selected {
                    Style::default().fg(Color::Black).bg(accent)
                } else {
                    Style::default()
                })
            })
            .collect::<Vec<_>>();

        let list_title = if app.loading {
            if en {
                format!("Results · {} source(s) left", app.pending)
            } else {
                format!("Результаты · осталось {} источника", app.pending)
            }
        } else if let Some(p) = &app.filter {
            format!(
                "{} ({} · {}/{})",
                tr(en, "Результаты", "Results"),
                p.label(),
                filtered.len(),
                app.results.len()
            )
        } else {
            format!("{} ({})", tr(en, "Результаты", "Results"), filtered.len())
        };

        let selected_idx = (!filtered.is_empty())
            .then_some(app.selected.min(filtered.len().saturating_sub(1)));
        let detail = detail_text(app, &filtered, en);
        (items, list_title, selected_idx, detail)
    };

    let list = List::new(items).block(Block::default().borders(Borders::ALL).title(list_title));
    let mut state = ListState::default();
    state.select(selected_idx);
    f.render_stateful_widget(list, body[0], &mut state);

    if selected_idx.is_some() {
        let right = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
            .split(body[1]);

        let cover_block = Block::default()
            .borders(Borders::ALL)
            .title(tr(en, "Обложка", "Cover"));
        let cover_inner = cover_block.inner(right[0]);
        f.render_widget(cover_block, right[0]);

        if let Some(protocol) = &mut app.cover {
            let image_widget = StatefulImage::new(None);
            f.render_stateful_widget(image_widget, cover_inner, protocol);
        } else {
            let msg = if app.cover_url.is_some() {
                tr(en, "Загрузка обложки...", "Loading cover...")
            } else {
                tr(en, "Обложка отсутствует", "No cover")
            };
            f.render_widget(
                Paragraph::new(msg).style(Style::default().fg(Color::Gray)),
                cover_inner,
            );
        }

        let side = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(tr(en, "Детали", "Details")),
            );
        f.render_widget(side, right[1]);
    } else {
        let side = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(tr(en, "Детали", "Details")),
            );
        f.render_widget(side, body[1]);
    }

    let footer_text = if en {
        if !app.album_files.is_empty() {
            "Enter search/open · w write album · d download · c settings · / search · a artist · f/0-6 filter · q quit"
        } else if app.target_file.is_some() {
            "Enter search/open · w write file · d download · c settings · / search · a artist · f/0-6 filter · q quit"
        } else {
            "Enter search/open · d download · c settings · / search · a artist · ↑↓ · f/0-6 filter · o open · q quit"
        }
    } else if !app.album_files.is_empty() {
        "Enter поиск/открыть · w записать альбом · d скачать · c настройки · / поле · a артист · f/0-6 фильтр · q выход"
    } else if app.target_file.is_some() {
        "Enter поиск/открыть · w записать в файл · d скачать · c настройки · / поле · a артист · f/0-6 фильтр · q выход"
    } else {
        "Enter поиск/открыть · d скачать · c настройки · / поле · a артист · ↑↓ · f/0-6 фильтр · o открыть · q выход"
    };
    let footer = Paragraph::new(footer_text).style(Style::default().fg(Color::Gray));
    f.render_widget(footer, root[3]);

    if app.config_open {
        draw_config_modal(f, app, en);
    }
}

fn draw_config_modal(f: &mut Frame, app: &App, en: bool) {
    let accent = app.config.theme.color();
    let area = centered_rect(64, 14, f.area());
    f.render_widget(Clear, area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(accent))
        .title(tr(en, " Настройки (конфиг) ", " Settings (config) "));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let rows = [
        format!(
            "{} < {} >",
            tr(en, "Имя отдельного трека:    ", "Single track filename:   "),
            app.config.track_naming.label()
        ),
        format!(
            "{} < {} >",
            tr(en, "Имя трека в альбоме:      ", "Album track filename:    "),
            app.config.album_naming.label()
        ),
        format!(
            "{} < {} >",
            tr(en, "Имя папки альбома:        ", "Album folder name:       "),
            app.config.album_dir_naming.label()
        ),
        format!(
            "{} < {} >",
            tr(en, "Нумерация треков альбома: ", "Number album tracks:     "),
            if app.config.number_album_tracks {
                tr(en, "Вкл (01. ...)", "On (01. ...)")
            } else {
                tr(en, "Выкл", "Off")
            }
        ),
        format!(
            "{} < {} >",
            tr(en, "Цвет интерфейса:          ", "UI color theme:          "),
            app.config.theme.label()
        ),
        format!(
            "{} < {} >",
            tr(en, "Язык / Language:          ", "Language / Язык:         "),
            app.config.lang.label()
        ),
    ];

    let items: Vec<ListItem> = rows
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let prefix = if i == app.config_selected { "▶ " } else { "  " };
            let style = if i == app.config_selected {
                Style::default()
                    .fg(Color::Black)
                    .bg(accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            ListItem::new(format!("{}{}", prefix, text)).style(style)
        })
        .collect();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(2)])
        .split(inner);

    f.render_widget(List::new(items), chunks[0]);

    let path_hint = AppConfig::path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| tr(en, "не сохраняется", "not saved").into());
    let hint = Paragraph::new(format!(
        "{}\n{}: {}",
        tr(
            en,
            "↑↓ выбор · Enter/Space/←→ изменить · Esc/c закрыть",
            "↑↓ select · Enter/Space/←→ toggle · Esc/c close"
        ),
        tr(en, "Файл", "File"),
        path_hint
    ))
    .style(Style::default().fg(Color::Gray));
    f.render_widget(hint, chunks[1]);
}

fn centered_rect(percent_x: u16, height: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(height.min(r.height)),
            Constraint::Min(0),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

fn detail_text(app: &App, filtered: &[&SearchItem], en: bool) -> String {
    let mut out = app
        .statuses
        .iter()
        .enumerate()
        .map(|(i, (p, s))| {
            let mark = if app.filter.as_ref() == Some(p) {
                "●"
            } else {
                " "
            };
            format!("{}[{}] {}: {}", mark, i + 1, p.label(), s)
        })
        .collect::<Vec<_>>();

    if let Some(notice) = &app.notice {
        out.push(format!("{}: {}", tr(en, "Статус", "Status"), notice));
    }
    for e in &app.errors {
        out.push(format!("{}: {}", tr(en, "Ошибка", "Error"), e));
    }

    if let Some(item) = filtered.get(app.selected) {
        out.push(String::new());
        match item {
            SearchItem::Track(t) => {
                out.push(t.title.clone());
                out.push(format!(
                    "{}: {}",
                    tr(en, "Исполнитель", "Artist"),
                    t.artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if let Some(a) = &t.album {
                    out.push(format!("{}: {}", tr(en, "Альбом", "Album"), a.title));
                }
                if let Some(d) = &t.release_date {
                    out.push(format!("{}: {}", tr(en, "Дата", "Date"), d.display()));
                }
                if let Some(ms) = t.duration_ms {
                    out.push(format!(
                        "{}: {}:{:02}",
                        tr(en, "Длительность", "Duration"),
                        ms / 60000,
                        (ms / 1000) % 60
                    ));
                }
                if let Some(n) = t.track_number {
                    out.push(format!("{}: {}", tr(en, "Трек", "Track"), n));
                }
                if let Some(isrc) = &t.isrc {
                    out.push(format!("ISRC: {}", isrc));
                }
                out.push(format!("URL: {}", t.url));
            }
            SearchItem::Album(a) => {
                out.push(a.title.clone());
                out.push(format!(
                    "{}: {}",
                    tr(en, "Исполнитель", "Artist"),
                    a.artists
                        .iter()
                        .map(|x| x.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if let Some(d) = &a.release_date {
                    out.push(format!("{}: {}", tr(en, "Дата", "Date"), d.display()));
                }
                if let Some(t) = a.total_tracks {
                    out.push(format!("{}: {}", tr(en, "Треков", "Tracks"), t));
                }
                if let Some(kind) = &a.album_type {
                    out.push(format!("{}: {}", tr(en, "Тип", "Type"), kind));
                }
                out.push(format!("URL: {}", a.url));
            }
        }
    }
    out.join("\n")
}
