use ratatui::{prelude::*, widgets::*};
use ratatui_image::StatefulImage;

use crate::{app::App, models::*};

pub fn draw(f: &mut Frame, app: &mut App) {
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
        SearchMode::Tracks => "Треки",
        SearchMode::Albums => "Альбомы",
    };
    let filter_label = app.filter.as_ref().map(|p| p.label()).unwrap_or("Все");
    let file_info = if let Some(name) = app
        .target_file
        .as_ref()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    {
        format!("   Файл: {}", name)
    } else if !app.album_files.is_empty() {
        format!("   Альбом: {} файл(ов)", app.album_files.len())
    } else {
        String::new()
    };

    let title = Paragraph::new(Line::from(vec![
        Span::styled(
            " MUSIC SEARCH ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            "  Режим: {}   Фильтр: {}{}   / поиск   Tab режим   f фильтр",
            mode, filter_label, file_info
        )),
    ]))
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan)),
    );
    f.render_widget(title, root[0]);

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
    .block(Block::default().borders(Borders::ALL).title("Запрос"));
    f.render_widget(input, root[1]);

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
                    Style::default().fg(Color::Black).bg(Color::Cyan)
                } else {
                    Style::default()
                })
            })
            .collect::<Vec<_>>();

        let list_title = if app.loading {
            format!("Результаты · осталось {} источника", app.pending)
        } else if let Some(p) = &app.filter {
            format!(
                "Результаты ({} · {}/{})",
                p.label(),
                filtered.len(),
                app.results.len()
            )
        } else {
            format!("Результаты ({})", filtered.len())
        };

        let selected_idx = (!filtered.is_empty())
            .then_some(app.selected.min(filtered.len().saturating_sub(1)));
        let detail = detail_text(app, &filtered);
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

        let cover_block = Block::default().borders(Borders::ALL).title("Обложка");
        let cover_inner = cover_block.inner(right[0]);
        f.render_widget(cover_block, right[0]);

        if let Some(protocol) = &mut app.cover {
            let image_widget = StatefulImage::new(None);
            f.render_stateful_widget(image_widget, cover_inner, protocol);
        } else {
            let msg = if app.cover_url.is_some() {
                "Загрузка обложки..."
            } else {
                "Обложка отсутствует"
            };
            f.render_widget(
                Paragraph::new(msg).style(Style::default().fg(Color::Gray)),
                cover_inner,
            );
        }

        let side = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: false })
            .block(Block::default().borders(Borders::ALL).title("Детали"));
        f.render_widget(side, right[1]);
    } else {
        let side = Paragraph::new(detail_lines)
            .wrap(Wrap { trim: false })
            .block(Block::default().borders(Borders::ALL).title("Детали"));
        f.render_widget(side, body[1]);
    }

    let footer_text = if !app.album_files.is_empty() {
        "Enter поиск/открыть · w записать альбом · d скачать (SC) · / поле · ↑↓ · f/0-6 фильтр · o открыть · q выход"
    } else if app.target_file.is_some() {
        "Enter поиск/открыть · w записать в файл · d скачать (SC) · / поле · ↑↓ · f/0-6 фильтр · o открыть · q выход"
    } else {
        "Enter поиск/открыть · d скачать (SoundCloud) · / или i поле · ↑↓ · f или 0-6 фильтр · o открыть · q выход"
    };
    let footer = Paragraph::new(footer_text).style(Style::default().fg(Color::Gray));
    f.render_widget(footer, root[3]);
}

fn detail_text(app: &App, filtered: &[&SearchItem]) -> String {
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
        out.push(format!("Статус: {}", notice));
    }
    for e in &app.errors {
        out.push(format!("Ошибка: {}", e));
    }

    if let Some(item) = filtered.get(app.selected) {
        out.push(String::new());
        match item {
            SearchItem::Track(t) => {
                out.push(t.title.clone());
                out.push(format!(
                    "Исполнитель: {}",
                    t.artists
                        .iter()
                        .map(|a| a.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if let Some(a) = &t.album {
                    out.push(format!("Альбом: {}", a.title));
                }
                if let Some(d) = &t.release_date {
                    out.push(format!("Дата: {}", d.display()));
                }
                if let Some(ms) = t.duration_ms {
                    out.push(format!("Длительность: {}:{:02}", ms / 60000, (ms / 1000) % 60));
                }
                if let Some(n) = t.track_number {
                    out.push(format!("Трек: {}", n));
                }
                if let Some(isrc) = &t.isrc {
                    out.push(format!("ISRC: {}", isrc));
                }
                out.push(format!("URL: {}", t.url));
            }
            SearchItem::Album(a) => {
                out.push(a.title.clone());
                out.push(format!(
                    "Исполнитель: {}",
                    a.artists
                        .iter()
                        .map(|x| x.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                if let Some(d) = &a.release_date {
                    out.push(format!("Дата: {}", d.display()));
                }
                if let Some(t) = a.total_tracks {
                    out.push(format!("Треков: {}", t));
                }
                if let Some(kind) = &a.album_type {
                    out.push(format!("Тип: {}", kind));
                }
                out.push(format!("URL: {}", a.url));
            }
        }
    }
    out.join("\n")
}
