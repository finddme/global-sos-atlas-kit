// SPDX-License-Identifier: AGPL-3.0-only
// Global SOS Atlas Kit terminal application.
use base64::{engine::general_purpose::STANDARD, Engine};
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton,
        MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use percent_encoding::{utf8_percent_encode, CONTROLS};
use ratatui::{
    backend::CrosstermBackend,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame, Terminal,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthChar;
mod agent_prompts;
mod agentic_policy;
mod ai_pack;
mod ai_policy;
mod ai_runtime;
mod ai_stream;
mod clipboard;
mod console_width;
mod energy_calc;
mod grounding;
mod languages;
mod layout;
mod library;
mod map_files;
mod maps;
mod search_processing;
mod status;
mod text;
mod topic_hints;
const URI_ESC: &percent_encoding::AsciiSet = &CONTROLS.add(b' ').add(b'%').add(b'#').add(b'?');
const CATS: [&str; 11] = [
    "All",
    "Water",
    "Food",
    "Health",
    "Evacuation",
    "Shelter",
    "Outdoors",
    "Power",
    "Hygiene",
    "Maps",
    "Contact",
];
#[derive(Serialize)]
struct Doc {
    id: String,
    title: String,
    categories: Vec<String>,
    file: String,
    body: String,
    display_body: String,
    record: String,
    source: String,
    original_uri: String,
    spread: u64,
    #[serde(skip)]
    original_path: PathBuf,
    /// An unadapted NHS copy (licence "… NHS terms …" in record.json).
    #[serde(skip)]
    kit_document: bool,
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
/// The content library is the approved, hash-bound list and nothing else.
fn load(root: &Path) -> Result<(Vec<Doc>, PathBuf), Box<dyn std::error::Error>> {
    library::load_approved(root)
}
/// Documents for a query, best first. A term matches a word that starts with
/// it ("bleed" finds "bleeding", "mine" does not find "determine"). Documents
/// that match more terms come first; among those, terms that few documents use
/// count for more than common ones ("food" over "emergency"), and a term in
/// the title counts for more than one in the body. Ties keep library order. An
/// empty query lists the category in library order.
fn search(docs: &[Doc], query: &str, cat: &str) -> Vec<usize> {
    let terms = text::query_terms(query);
    let in_cat = |d: &Doc| cat == "All" || d.categories.iter().any(|c| c == cat);
    if terms.is_empty() {
        return (0..docs.len()).filter(|&i| in_cat(&docs[i])).collect();
    }
    // Per document and term: (in title, uses in body).
    let found: Vec<Vec<(bool, usize)>> = docs
        .iter()
        .map(|d| {
            let title = text::words(&d.title);
            let body = text::words(&d.body);
            terms
                .iter()
                .map(|t| {
                    (
                        title.iter().any(|w| w.starts_with(t.as_str())),
                        body.iter().filter(|w| w.starts_with(t.as_str())).count(),
                    )
                })
                .collect()
        })
        .collect();
    let n = docs.len() as f64;
    let weight: Vec<f64> = (0..terms.len())
        .map(|k| {
            let df = found.iter().filter(|f| f[k].0 || f[k].1 > 0).count() as f64;
            ((n + 1.0) / (df + 0.5)).ln()
        })
        .collect();
    let mut hits: Vec<(usize, f64, usize)> = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        if !in_cat(d) {
            continue;
        }
        let (mut matched, mut score) = (0, 0.0);
        for (k, &(t_title, uses)) in found[i].iter().enumerate() {
            if t_title || uses > 0 {
                matched += 1;
                score +=
                    weight[k] * (2.0 * t_title as u8 as f64 + (1.0 + uses.min(20) as f64).ln());
            }
        }
        if matched > 0 {
            hits.push((matched, score, i));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));
    hits.into_iter().map(|h| h.2).collect()
}
fn browse(docs: &[Doc], query: &str, cat: &str) -> Vec<usize> {
    search(docs, query, cat)
}
/// Wraps to `width` display columns, breaking between words. A word that is
/// wider than the line (an address, a path, text without spaces) is split by
/// characters. Leading indentation of a line is kept; the space at a break is dropped.
fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in s.lines() {
        let mut part = String::new();
        let mut used = 0;
        for c in line.chars() {
            let w = c.width().unwrap_or(0);
            if used + w > width && !part.is_empty() {
                // Break at the last space after the indentation, if there is one.
                let indent = part.len() - part.trim_start().len();
                let rest = match part[indent..].rfind(' ') {
                    Some(at) if c != ' ' => {
                        let tail = part[indent + at + 1..].to_string();
                        part.truncate(indent + at);
                        tail
                    }
                    _ => String::new(),
                };
                out.push(part.trim_end().to_string());
                used = str_width(&rest) as usize;
                part = rest;
                if c == ' ' {
                    continue;
                }
            }
            part.push(c);
            used += w
        }
        out.push(part)
    }
    out
}
fn clipped(s: &str, width: usize) -> String {
    let mut used = 0;
    s.chars()
        .take_while(|c| {
            used += c.width().unwrap_or(0);
            used <= width
        })
        .collect()
}
fn style(bg: Option<u8>) -> Style {
    let s = Style::default().fg(Color::Indexed(231)).bg(Color::Black);
    if let Some(b) = bg {
        s.bg(Color::Indexed(b)).fg(if b == 21 || b == 160 {
            Color::White
        } else {
            Color::Black
        })
    } else {
        s
    }
}
/// Model answers use light Markdown. Keep `**emphasis**` (drawn bold by
/// `put_rich`) but show `*` list markers as `-`.
fn answer_display(text: &str) -> String {
    text.lines()
        .map(|l| {
            let body = l.trim_start();
            let indent = (l.len() - body.len()) / 2;
            match body.strip_prefix("* ").or_else(|| body.strip_prefix("- ")) {
                Some(rest) => format!("{}- {}", " ".repeat(indent), rest.trim_start()),
                None => l.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
/// Like `put`, drawing text between `**` markers in bold. `bold` carries the
/// state across wrapped lines and resets at blank lines.
fn put_rich(f: &mut Frame, y: u16, x: u16, s: &str, width: u16, st: Style, bold: &mut bool) {
    if s.trim().is_empty() {
        *bold = false;
    }
    let a = f.area();
    let n = if x < a.width.saturating_sub(1) && y < a.height {
        width.min(a.width - x - 1) as usize
    } else {
        0
    };
    let mut spans = Vec::new();
    let mut used = 0;
    for (k, part) in s.split("**").enumerate() {
        if k > 0 {
            *bold = !*bold;
        }
        let mut piece = String::new();
        for c in part.chars() {
            let w = c.width().unwrap_or(0);
            if used + w > n {
                break;
            }
            used += w;
            piece.push(c);
        }
        if !piece.is_empty() {
            let style = if *bold {
                st.add_modifier(Modifier::BOLD)
            } else {
                st
            };
            spans.push(Span::styled(piece, style));
        }
    }
    if n > 0 {
        f.render_widget(
            Paragraph::new(Line::from(spans)).style(st),
            Rect::new(x, y, n as u16, 1),
        );
    }
}
fn put(f: &mut Frame, y: u16, x: u16, s: &str, width: u16, st: Style) {
    let a = f.area();
    if x < a.width.saturating_sub(1) && y < a.height {
        let n = width.min(a.width - x - 1);
        f.render_widget(
            Paragraph::new(clipped(s, n as usize)).style(st),
            Rect::new(x, y, n, 1),
        );
    }
}
#[derive(Default)]
struct App {
    /// Map files found in the download folders, waiting for Enter or Esc.
    map_install: Option<Vec<map_files::Found>>,
    /// Set by Enter; the install runs after the "installing" notice is drawn.
    map_installing: bool,
    ai_source_count: usize,
    ai_draft: String,
    ai_editing: bool,
    ai_pending: Option<String>,
    /// Items in the current category without the search filter (list header).
    cat_total: usize,
    ai_phase: String,
    ai_asked: bool,
    // Which linked source is open in the left pane (1-based, 0 = none yet).
    ai_source_shown: usize,
    // AI sources shown together in the left pane (doc indices), the first
    // wrapped line of each, and the doc the view last put in `opened`.
    collection: Vec<usize>,
    collection_starts: Vec<usize>,
    collection_opened: Option<usize>,
    ai_offset: usize,
    query: String,
    draft: String,
    editing: bool,
    cat: usize,
    selected: usize,
    opened: Option<usize>,
    offset: usize,
    info: bool,
    view: u8,
    notice: String,
    hover: Option<(u8, usize)>,
    /// Mouse row of `hover`; buttons on that row are underlined (see draw).
    hover_row: u16,
    /// Status view (3): sections built each frame, and where its buttons are.
    status: Vec<Section>,
    status_buttons: Vec<(u16, u16, u16, u8)>,
    /// Available memory sampled once a second (last 60), for the Status chart.
    mem_history: std::collections::VecDeque<u64>,
}
#[derive(Default, Deserialize, PartialEq)]
struct Ai {
    #[serde(default)]
    phase: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    seq: u64,
}
const AI_OFF_TEXT: &str = "AI is off. Type a question in the box below and press Enter: the AI turns on and answers when it is ready. Searching and reading documents do not need the AI.";
fn str_width(s: &str) -> u16 {
    s.chars().map(|c| c.width().unwrap_or(0) as u16).sum()
}
/// AI pane buttons on the row above the question box: (x offset, label, hit kind).
fn ai_buttons(phase: &str, sources: usize, asked: bool, shown: usize) -> Vec<(u16, String, u8)> {
    let mut labels = if phase == "CONFIRM_MEMORY" {
        // Two real buttons: the AI on/off button would cancel this question.
        vec![
            ("[Enter Turn on anyway]".to_string(), 12u8),
            ("[Esc Cancel]".to_string(), 13),
        ]
    } else if phase == "CONFIRM_INSTALL" {
        vec![
            ("[Enter Install]".to_string(), 12u8),
            ("[Esc Cancel]".to_string(), 13),
        ]
    } else {
        vec![(ai_button(phase).to_string(), 8u8)]
    };
    if sources > 0 {
        // One source opens per press; the label shows which one is open.
        let _ = shown;
        labels.push((format!("[s View sources · {sources}]"), 10));
    }
    if asked && matches!(phase, "READY" | "OFF" | "ERROR") {
        labels.push(("[c Copy answer]".into(), 11));
    }
    let mut x = 0;
    labels
        .into_iter()
        .map(|(l, k)| {
            let at = x;
            x += str_width(&l) + 1;
            (at, l, k)
        })
        .collect()
}
fn ai_button(phase: &str) -> &'static str {
    match phase {
        "" | "OFF" | "ERROR" => "[p Turn AI on]",
        "UNAVAILABLE" => "[p AI unavailable · why]",
        "STARTING" | "INSTALLED" => "[p Starting · cancel]",
        "INSTALLING" => "[p Cancel install]",
        "STOPPING" => "[Turning off…]",
        _ => "[p Turn AI off]",
    }
}
/// Sends the typed question, starting the AI first when it is off. The
/// question then waits until the model is READY (see the main loop).
fn send_question(a: &mut App, engine: &mut ai_runtime::Controller) {
    let q = a.ai_draft.trim().to_owned();
    if q.is_empty() {
        return;
    }
    a.ai_editing = false;
    a.ai_offset = 0;
    a.ai_asked = true;
    match engine.status.phase.as_str() {
        "READY" => engine.submit(q),
        "" | "OFF" | "ERROR" | "STARTING" | "UNAVAILABLE" => {
            engine.start();
            match engine.status.phase.as_str() {
                "CONFIRM_INSTALL" => {
                    a.ai_pending = Some(q);
                    a.notice =
                        "Found the AI pack zips. Press Enter to install them and send the question."
                            .into();
                }
                "STARTING" => {
                    a.ai_pending = Some(q);
                    a.notice = "Turning the AI on. The question is sent when it is ready.".into();
                }
                "UNAVAILABLE" => {
                    a.notice =
                        "The AI is not available. See the reason in the AI answer panel.".into()
                }
                "CONFIRM_MEMORY" => {
                    a.ai_pending = Some(q);
                    a.notice =
                        "Memory is low. Press y to turn the AI on anyway and send the question."
                            .into();
                }
                "ERROR" => {
                    a.notice =
                        "The AI could not be turned on. See the note in the AI answer panel.".into()
                }
                _ => {
                    a.notice =
                        "The AI is shutting down. Send the question again in a moment.".into()
                }
            }
        }
        "CONFIRM_INSTALL" => {
            a.ai_pending = Some(q);
            a.notice = "Press Enter to install the AI pack and send the question.".into();
        }
        "INSTALLING" | "INSTALLED" => {
            a.ai_pending = Some(q);
            a.notice = "Installing the AI pack. The question is sent once the AI is on.".into();
        }
        "CONFIRM_MEMORY" => {
            a.ai_pending = Some(q);
            a.notice =
                "Memory is low. Press y to turn the AI on anyway and send the question.".into();
        }
        _ => {
            a.notice =
                "Still working on the previous question. Send this one when it is done.".into()
        }
    }
}
/// `c`: the AI answer in the AI pane, otherwise the open document.
fn copy_current(a: &mut App, docs: &[Doc], ai_raw: &str) {
    let text = if a.view == 1 && a.ai_asked && !ai_raw.trim().is_empty() {
        ai_raw.to_owned()
    } else if let Some(i) = a.opened {
        let d = &docs[i];
        format!(
            "{}\n{}\n\n{}\n\n{}",
            d.title, d.source, d.display_body, d.record
        )
    } else {
        a.notice = "There is no answer or open document to copy.".into();
        return;
    };
    a.notice = match clipboard::copy(&text) {
        Ok(how) => format!("Copied · {how}"),
        Err(e) => format!("Could not copy: {e}"),
    };
}
fn tabs(view: u8) -> Vec<(u16, String)> {
    let labels = [
        "[1 Library]",
        if view == 1 {
            "[2 Hide AI]"
        } else {
            "[2 Show AI]"
        },
        "[3 Status]",
        "[4 Maps]",
    ];
    let mut x = 1;
    labels
        .iter()
        .map(|s| {
            let a = (x, s.to_string());
            x += s.len() as u16 + 1;
            a
        })
        .collect()
}
/// `f` in the Maps category: look for downloaded map files and ask before installing.
fn map_files_prepare(a: &mut App, data: &Path, dirs: &[PathBuf]) {
    a.map_install = None;
    let catalog = match map_files::Catalog::load(data) {
        Ok(c) => c,
        Err(e) => {
            a.notice = e;
            return;
        }
    };
    let found = map_files::find(dirs, &catalog);
    if found.is_empty() {
        a.notice = map_files::NONE_FOUND.into();
        return;
    }
    a.notice = format!(
        "Found {} map file(s), {}. Press Enter to install, Esc to cancel.",
        found.len(),
        map_files::size_text(map_files::total_size(&found, &catalog))
    );
    a.map_install = Some(found);
}
/// The Status view's "Map files" value.
fn map_files_status(data: &Path, maps_dir: &Path) -> String {
    match map_files::Catalog::load(data) {
        Ok(c) => format!(
            "World base map + {} of {} region files (edition {})",
            map_files::installed(maps_dir, &c).len(),
            c.len(),
            c.version
        ),
        Err(_) => "World base map only".into(),
    }
}
/// Enter after `map_files_prepare`: check and install what was found.
fn map_files_install(a: &mut App, data: &Path, maps_dir: &Path, free: Option<u64>) {
    a.map_installing = false;
    let Some(found) = a.map_install.take() else {
        return;
    };
    a.notice = match map_files::Catalog::load(data)
        .and_then(|catalog| map_files::install(&found, &catalog, maps_dir, free))
    {
        Ok(names) => format!(
            "Installed {} map file(s). Open [4 Maps] to see them.",
            names.len()
        ),
        Err(e) => e,
    };
}
/// The key hint line. Every entry with a key can also be clicked; the click is
/// handled as that key press, so keyboard and mouse share one code path.
fn hints(editing: bool) -> Vec<(&'static str, Option<KeyCode>)> {
    if editing {
        vec![
            ("Search:", None),
            ("[Enter] Apply", Some(KeyCode::Enter)),
            ("[Esc] Cancel", Some(KeyCode::Esc)),
            ("[Backspace] Delete", Some(KeyCode::Backspace)),
            ("· Empty input clears filter", None),
        ]
    } else {
        vec![
            ("[/] Search", Some(KeyCode::Char('/'))),
            ("[Tab] Category", Some(KeyCode::Tab)),
            ("[↑↓] Select", None),
            ("[Enter] Open", Some(KeyCode::Enter)),
            ("[PgUp/Dn] Read", Some(KeyCode::PageDown)),
            ("[o] Source", Some(KeyCode::Char('o'))),
            ("[i] Info", Some(KeyCode::Char('i'))),
            ("[c] Copy", Some(KeyCode::Char('c'))),
            ("[q] Quit", Some(KeyCode::Char('q'))),
        ]
    }
}
fn hint_text(editing: bool) -> String {
    hints(editing)
        .iter()
        .map(|(t, _)| *t)
        .collect::<Vec<_>>()
        .join("  ")
}
fn hint_row(w: u16) -> u16 {
    if w >= 115 {
        2
    } else {
        3
    }
}
/// The key a click on the hint line stands for.
fn hint_hit(x: u16, y: u16, w: u16, h: u16, editing: bool) -> Option<KeyCode> {
    if w < 90 || h < 24 || y != hint_row(w) || x < 1 {
        return None;
    }
    let mut at = 1;
    for (t, key) in hints(editing) {
        let width = str_width(t);
        if x >= at && x < at + width {
            return key;
        }
        at += width + 2;
    }
    None
}
/// Numbered tabs for the AI source collection, right-aligned on the left
/// pane's bottom row: (x, label).
fn source_tabs(n: usize, w: u16, view: u8) -> Vec<(u16, String)> {
    let (_, half, _, _) = geometry(w, 30, view);
    // Left pane bottom row: [Close document] [Source file] [Info] end at 42.
    let (left, right) = (43, 2 + (if view == 1 { half } else { w }) - 5);
    let labels: Vec<String> = (1..=n).map(|k| format!("[{k}]")).collect();
    let width: u16 = labels.iter().map(|l| str_width(l)).sum();
    let gap = if width + n as u16 <= right.saturating_sub(left) {
        1
    } else {
        0
    };
    let mut x = right.saturating_sub(width + gap * n as u16).max(left);
    let mut out = Vec::new();
    for l in labels {
        if x + str_width(&l) > right {
            break;
        }
        let at = x;
        x += str_width(&l) + gap;
        out.push((at, l));
    }
    out
}
/// Show source k of the AI source collection.
fn show_source(a: &mut App, docs: &[Doc], k: usize) {
    let n = a.collection.len();
    if n == 0 {
        return;
    }
    let k = k.min(n - 1);
    a.offset = a.collection_starts.get(k).copied().unwrap_or(0);
    a.ai_source_shown = k + 1;
    a.opened = Some(a.collection[k]);
    a.collection_opened = a.opened;
    a.notice = format!("Source [{}]/{} · {}", k + 1, n, docs[a.collection[k]].title);
}
enum StatusLine {
    /// Muted explanatory text.
    Note(String),
    /// Name and value in aligned columns; the value is drawn in the colour.
    Kv(Option<u8>, String, String),
    /// Memory bar: filled fraction, colour, and labelled marks (fraction, label).
    Bar(f64, u8, Vec<(f64, String)>),
    /// One row of colour cells, one per sample (oldest first).
    Strip(Vec<u8>),
    /// Label and hit kind (17 use graphics card, 18 open licences).
    Button(String, u8),
}
struct Section {
    title: &'static str,
    color: u8,
    lines: Vec<StatusLine>,
}
const GREEN: u8 = 46;
const YELLOW: u8 = 226;
const RED: u8 = 160;
const GREY: u8 = 244;
fn level_color(kib: u64) -> u8 {
    match ai_runtime::memory_level(Some(kib)) {
        ai_runtime::MemoryLevel::Enough => GREEN,
        ai_runtime::MemoryLevel::Low(_) => YELLOW,
        ai_runtime::MemoryLevel::TooLow(_) => RED,
    }
}
/// The Status view (3): read-only state of the kit, AI, memory and maps.
fn status_sections(
    content: &Path,
    docs: &[Doc],
    engine: &ai_runtime::Controller,
    history: &std::collections::VecDeque<u64>,
) -> Vec<Section> {
    use StatusLine::{Bar, Button, Kv, Note, Strip};
    let data = layout::data_root(content);
    let kv = |c: Option<u8>, k: &str, v: String| Kv(c, k.into(), v);

    // AI
    let engine_proc = ai_runtime::engine_process();
    let mut ai = Vec::new();
    let installing = matches!(
        engine.status.phase.as_str(),
        "CONFIRM_INSTALL" | "INSTALLING" | "INSTALLED"
    );
    if installing {
        let state = match engine.status.phase.as_str() {
            "CONFIRM_INSTALL" => "Asking whether to install the AI pack",
            _ => "Installing the AI pack",
        };
        ai.push(kv(Some(YELLOW), "State", state.into()));
        // First line only: the "found the zips" line or the progress line.
        let first = engine.status.text.lines().next().unwrap_or("").trim();
        ai.push(Note(first.to_owned()));
        ai.push(Note(
            "Install or cancel from \"2 Show AI\" at the top.".into(),
        ));
    } else if let Some(reason) = &engine.unavailable {
        ai.push(kv(Some(GREY), "State", "Not available".into()));
        ai.push(Note(if engine.status.phase == "UNAVAILABLE" {
            engine.status.text.clone()
        } else {
            reason.clone()
        }));
    } else {
        let phase = engine.status.phase.as_str();
        let (color, state) = match phase {
            "" | "OFF" => (GREY, "Off"),
            "READY" => (GREEN, "On (ready for questions)"),
            "STARTING" => (YELLOW, "Starting"),
            "SEARCHING" | "ANSWERING" => (GREEN, "Answering"),
            "STOPPING" => (YELLOW, "Turning off"),
            "CONFIRM_MEMORY" => (YELLOW, "Asking whether to turn on"),
            "ERROR" => (RED, "Failed to start or stopped"),
            other => (GREY, other),
        };
        ai.push(kv(Some(color), "State", state.into()));
        ai.push(match engine_proc {
            Some((pid, _)) => kv(Some(GREEN), "AI engine", format!("Running · process {pid}")),
            None => kv(
                Some(GREY),
                "AI engine",
                "Stopped (model memory released)".into(),
            ),
        });
        if let Ok(assets) = layout::ai_assets(&data) {
            let name = assets
                .model
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = name
                .split("-00001-of-")
                .next()
                .unwrap_or(&name)
                .trim_end_matches(".gguf");
            let parts = 1 + assets.model_parts.len();
            ai.push(kv(
                None,
                "Model",
                if parts > 1 {
                    format!("{name} ({parts} parts)")
                } else {
                    name.to_owned()
                },
            ));
        }
        let mem = ai_runtime::available_memory_kib();
        ai.push(match (engine_proc.is_some(), mem) {
            (true, _) => kv(Some(GREEN), "Now", "On".into()),
            (false, Some(m)) => kv(
                Some(level_color(m)),
                "If turned on now",
                match ai_runtime::memory_level(Some(m)) {
                    ai_runtime::MemoryLevel::Enough => "Starts right away".into(),
                    ai_runtime::MemoryLevel::Low(_) => "Asks first (may be slow)".into(),
                    ai_runtime::MemoryLevel::TooLow(_) => "Not enough memory to start".into(),
                },
            ),
            (false, None) => kv(None, "If turned on now", "Memory cannot be checked".into()),
        });
        if matches!(phase, "CONFIRM_MEMORY" | "ERROR") {
            let detail = engine.status.text.replace('\n', " ");
            let detail = detail
                .split("[Enter")
                .next()
                .unwrap_or("")
                .trim()
                .to_owned();
            ai.push(Note(detail));
        }
        ai.push(Note("This AI works without an internet connection.".into()));
        ai.push(Note(
            "Turn it on or off from \"2 Show AI\" at the top.".into(),
        ));
    }

    // Memory
    let mut memory = Vec::new();
    let avail = ai_runtime::available_memory_kib();
    let total = ai_runtime::total_memory_kib();
    match (avail, total) {
        (Some(av), Some(t)) if t > 0 => {
            memory.push(kv(
                None,
                "Available",
                format!("{} of {}", ai_runtime::gib(av), ai_runtime::gib(t)),
            ));
            memory.push(Bar(
                av as f64 / t as f64,
                level_color(av),
                vec![
                    (
                        ai_runtime::MEMORY_MINIMUM_KIB as f64 / t as f64,
                        format!(
                            "AI minimum {}",
                            ai_runtime::gib(ai_runtime::MEMORY_MINIMUM_KIB)
                        ),
                    ),
                    (
                        ai_runtime::MEMORY_RECOMMENDED_KIB as f64 / t as f64,
                        format!(
                            "AI recommended {}",
                            ai_runtime::gib(ai_runtime::MEMORY_RECOMMENDED_KIB)
                        ),
                    ),
                ],
            ));
        }
        (Some(av), _) => memory.push(kv(None, "Available", ai_runtime::gib(av))),
        _ => memory.push(kv(None, "Available", "Cannot be checked".into())),
    }
    if let (Some(lo), Some(hi)) = (history.iter().min(), history.iter().max()) {
        memory.push(kv(
            None,
            "Last minute",
            format!(
                "Available memory · low {} · high {}",
                ai_runtime::gib(*lo),
                ai_runtime::gib(*hi)
            ),
        ));
        // Green / yellow / red per second: shows memory moving across the
        // AI thresholds, which changes what turning AI on does.
        memory.push(Strip(history.iter().map(|&v| level_color(v)).collect()));
    }
    memory.push(match engine_proc {
        Some((_, Some(m))) => kv(
            Some(GREEN),
            "AI engine",
            format!("Using {}", ai_runtime::gib(m)),
        ),
        Some((_, None)) => kv(Some(GREEN), "AI engine", "Running".into()),
        None => kv(Some(GREY), "AI engine", "Not using memory".into()),
    });
    memory.push(Note(ai_runtime::answer_memory_note()));

    // Content
    let content_lines = vec![
        kv(None, "Documents", docs.len().to_string()),
        kv(
            Some(GREEN),
            "Rights",
            "Only public material that may be redistributed, translated and edited".into(),
        ),
        Note("For live alerts, follow broadcasts and instructions on site.".into()),
    ];

    // Map
    let m = maps::status(content);
    let mut map = vec![
        if !m.supported {
            kv(
                Some(GREY),
                "Map viewer",
                "Not supported on this operating system".into(),
            )
        } else if m.installed {
            kv(
                Some(GREEN),
                "Map viewer",
                "Installed (Organic Maps, modified for usability)".into(),
            )
        } else {
            kv(Some(GREY), "Map viewer", "None".into())
        },
        kv(
            None,
            "Map files",
            map_files_status(&layout::data_root(content), &maps::data_path(content)),
        ),
        if m.cpu {
            kv(
                Some(YELLOW),
                "Rendering",
                "CPU (a graphics driver problem was recorded)".into(),
            )
        } else {
            kv(Some(GREEN), "Rendering", "Graphics card".into())
        },
        kv(
            Some(GREEN),
            "Internet",
            "Only to download maps you choose".into(),
        ),
    ];
    if m.cpu {
        map.push(Button("[g Use graphics card]".into(), 17));
    }

    // Info
    let app_dir = data
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| data.clone());
    // What must stay visible on the smallest screen comes first: the licence
    // button and the map attribution. The fixed notice is the view's top line.
    let info = vec![
        Button("[l Open licenses folder]".into(), 18),
        Note("Licences: LICENSING.md · LICENSES/CONTENT.md".into()),
        // One link per line so terminals can detect and open each address.
        Note("Map data © OpenStreetMap and Organic Maps".into()),
        Note("https://organicmaps.app".into()),
        Note("https://openstreetmap.org/copyright".into()),
        kv(
            None,
            "Version",
            format!("Global SOS Atlas Kit v{}", env!("CARGO_PKG_VERSION")),
        ),
        kv(
            None,
            "Location",
            layout::plain(app_dir).display().to_string(),
        ),
    ];
    // Left column: Info, Content, Map. Right column: AI, Memory.
    vec![
        Section {
            title: " Info ",
            color: GREY,
            lines: info,
        },
        Section {
            title: " AI ",
            color: YELLOW,
            lines: ai,
        },
        Section {
            title: " Content ",
            color: 51,
            lines: content_lines,
        },
        Section {
            title: " Memory ",
            color: 21,
            lines: memory,
        },
        Section {
            title: " Map ",
            color: GREEN,
            lines: map,
        },
    ]
}
/// Shown at the top of the Status view at every supported size. No fixed
/// emergency numbers: they differ by country and may not work in a disaster.
const NOT_A_RESCUE_SERVICE: &str =
    "This is not a rescue service. If official guidance is available, follow it first.";
fn draw_status(f: &mut Frame, a: &mut App, w: u16, h: u16) {
    let normal = style(None);
    let muted = normal.fg(Color::Indexed(244));
    put(f, 2, 1, NOT_A_RESCUE_SERVICE, w - 2, muted);
    put(f, 3, 0, &"─".repeat(w as usize - 1), w, muted);
    a.status_buttons.clear();
    let half = w / 2;
    let columns = [(2u16, half - 4), (half + 2, w - half - 4)];
    let mut ys = [5u16, 5u16];
    let bottom = h - 1;
    // Dotted divider between the two columns, as on the library screen.
    for y in 5..bottom {
        put(f, y, half - 1, "┊", 1, muted);
    }
    for (i, section) in a.status.iter().enumerate() {
        let col = i % 2;
        let (x, width) = columns[col];
        let mut y = ys[col];
        // Section rule: "── Title ─────" across the column.
        put(
            f,
            y,
            x - 1,
            &"─".repeat(width as usize + 1),
            width + 1,
            muted,
        );
        put(
            f,
            y,
            x + 1,
            section.title,
            str_width(section.title),
            style(Some(section.color)),
        );
        y += 2;
        let key_w = section
            .lines
            .iter()
            .filter_map(|l| match l {
                StatusLine::Kv(_, k, _) => Some(str_width(k)),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        for line in &section.lines {
            match line {
                StatusLine::Note(t) => {
                    let nw = width.saturating_sub(2);
                    for part in wrap(t, nw as usize) {
                        if y < bottom {
                            put(f, y, x + 2, &part, nw, muted);
                        }
                        y += 1;
                    }
                }
                StatusLine::Kv(color, k, v) => {
                    let vx = x + 2 + key_w + 2;
                    let vw = (x + width).saturating_sub(vx).max(1);
                    let vst = match color {
                        Some(c) if *c == GREY => muted,
                        Some(c) => normal.fg(Color::Indexed(*c)).add_modifier(Modifier::BOLD),
                        None => normal,
                    };
                    for (n, part) in wrap(v, vw as usize).iter().enumerate() {
                        if y < bottom {
                            if n == 0 {
                                put(f, y, x + 2, k, key_w, muted);
                            }
                            put(f, y, vx, part, vw, vst);
                        }
                        y += 1;
                    }
                }
                StatusLine::Bar(fraction, color, marks) => {
                    // Under the value column; a 5/8-height block (one cell
                    // wide even in the CJK console) keeps the bar slim.
                    let x = x + 2 + key_w + 2;
                    let bw = (columns[col].0 + width).saturating_sub(x).max(10);
                    let filled = ((fraction.clamp(0.0, 1.0)) * bw as f64).round() as u16;
                    if y + 1 < bottom {
                        for c in 0..bw {
                            let fg = if c < filled { *color } else { 238 };
                            put(f, y, x + c, "▅", 1, normal.fg(Color::Indexed(fg)));
                        }
                        // Threshold ticks in white on the bar; labels go in a
                        // legend line so close marks cannot overlap.
                        let mut legend = Vec::new();
                        for (frac, label) in marks {
                            let at = (frac.clamp(0.0, 1.0) * bw as f64).round() as u16;
                            put(
                                f,
                                y,
                                x + at.min(bw - 1),
                                "▅",
                                1,
                                normal.fg(Color::Indexed(231)),
                            );
                            legend.push(label.as_str());
                        }
                        put(
                            f,
                            y + 1,
                            x,
                            &format!("White marks = {}", legend.join(" · ")),
                            bw,
                            muted,
                        );
                    }
                    y += 2;
                }
                StatusLine::Strip(colors) => {
                    let x = x + 2 + key_w + 2;
                    let sw = (columns[col].0 + width).saturating_sub(x) as usize;
                    let shown = &colors[colors.len().saturating_sub(sw)..];
                    if y + 1 < bottom {
                        for (c, color) in shown.iter().enumerate() {
                            put(
                                f,
                                y,
                                x + c as u16,
                                "▅",
                                1,
                                normal.fg(Color::Indexed(*color)),
                            );
                        }
                        put(
                            f,
                            y + 1,
                            x,
                            "One cell per second · green enough · yellow check · red low",
                            sw as u16,
                            muted,
                        );
                    }
                    y += 2;
                }
                StatusLine::Button(label, kind) => {
                    if y < bottom {
                        put(f, y, x + 2, label, str_width(label), normal);
                        a.status_buttons.push((x + 2, y, str_width(label), *kind));
                    }
                    y += 1;
                }
            }
        }
        ys[col] = y + 1;
    }
}
fn geometry(w: u16, h: u16, view: u8) -> (u16, u16, u16, u16) {
    (
        (w as f64 * 0.35) as u16,
        w / 2,
        (6 + CATS.len().div_ceil(2) as u16).max((h as f64 * 0.35) as u16),
        h.saturating_sub(if view == 1 { 4 } else { 2 }),
    )
}
fn draw(f: &mut Frame, a: &mut App, docs: &[Doc], rows: &[usize], ai: &Ai, bench: bool) {
    let (w, h) = (f.area().width, f.area().height);
    let (edge, half, split, bottom) = geometry(w, h, a.view);
    let normal = style(None);
    let muted = normal.fg(Color::Indexed(244));
    f.render_widget(Paragraph::new("").style(normal), f.area());
    if w < 90 || h < 24 {
        put(
            f,
            0,
            0,
            "Resize to at least 90 columns x 24 rows. q: Quit",
            w,
            normal,
        );
        return;
    }
    put(
        f,
        0,
        1,
        "GLOBAL SOS ATLAS KIT / OFFLINE LIBRARY",
        w,
        style(Some(46)).add_modifier(Modifier::BOLD),
    );
    put(
        f,
        0,
        w - 24,
        &if bench {
            format!(" AI {}", ai.phase)
        } else {
            if ai.phase == "UNAVAILABLE" {
                " NO AI [p: why]".into()
            } else if ai.phase.is_empty() || ai.phase == "OFF" {
                " AI OFF [p: AI ON]".into()
            } else if ai.phase == "ERROR" {
                " AI ERROR [p: AI ON]".into()
            } else if ai.phase == "CONFIRM_MEMORY" {
                " LOW MEMORY [Enter/Esc]".into()
            } else if ai.phase == "CONFIRM_INSTALL" {
                " AI PACK [Enter/Esc]".into()
            } else if ai.phase == "INSTALLING" {
                " INSTALLING [p: cancel]".into()
            } else {
                format!(" {} [p: AI OFF]", ai.phase)
            }
        },
        24,
        style(Some(160)),
    );
    for (i, (x, t)) in tabs(a.view).iter().enumerate() {
        put(
            f,
            1,
            *x,
            t,
            t.len() as u16,
            if a.view as usize == i {
                style(Some(254))
            } else if a.hover == Some((0, i)) {
                normal.add_modifier(Modifier::UNDERLINED)
            } else {
                normal
            },
        )
    }
    if a.view == 2 {
        draw_status(f, a, w, h);
        underline_hover(f, a, w, h, rows.len());
        return;
    }
    let sy = if w >= 115 { 1 } else { 2 };
    let sx = if w >= 115 {
        tabs(a.view)
            .last()
            .map(|(x, t)| x + t.len() as u16 + 1)
            .unwrap()
    } else {
        1
    };
    put(
        f,
        if w >= 115 { 2 } else { 3 },
        1,
        &hint_text(a.editing),
        w - 3,
        muted,
    );
    if a.editing {
        put(
            f,
            sy,
            sx,
            &format!("[ Search: {} ▏ ]", a.draft),
            w - sx,
            style(Some(244)),
        )
    } else if !a.query.is_empty() {
        put(f, sy, sx, &format!("Filter: {}", a.query), w - sx, normal)
    }
    for y in [4, split, bottom] {
        put(f, y, 0, &"─".repeat(w as usize - 1), w, muted)
    }
    for y in 5..split {
        put(f, y, edge, "┊", 1, muted)
    }
    if a.view == 1 {
        for y in split + 1..bottom {
            put(f, y, half, "┊", 1, muted)
        }
    }
    put(f, 4, 2, " Categories ", edge - 3, style(Some(226)));
    put(
        f,
        4,
        edge + 2,
        &format!(
            " Documents / {} ",
            // While searching, show the share of the whole category: "5 of 404".
            if a.query.is_empty() || a.cat_total <= rows.len() {
                rows.len().to_string()
            } else {
                format!("{} of {}", rows.len(), a.cat_total)
            }
        ),
        w - edge - 3,
        style(Some(51)),
    );
    put(
        f,
        5,
        edge + 2,
        if CATS[a.cat] == "Maps" {
            if str_width(maps::MAP_ATTRIBUTION) <= w - edge - 4 {
                maps::MAP_ATTRIBUTION
            } else {
                "Map data © OpenStreetMap and Organic Maps · Links: [3 Status]"
            }
        } else {
            "Guides"
        },
        w - edge - 4,
        muted,
    );
    if rows.is_empty() {
        put(
            f,
            6,
            edge + 2,
            if CATS[a.cat] == "Maps" {
                "[4] Open the map · [f] Install map files you downloaded"
            } else if docs.is_empty() {
                "No documents yet."
            } else {
                "No matches. Clear search or change category."
            },
            w - edge - 4,
            normal,
        );
    }
    for (i, t) in CATS.iter().enumerate() {
        put(
            f,
            6 + i as u16 / 2,
            2 + (i as u16 % 2) * (edge / 2),
            if i == 0 { "ALL" } else { t },
            edge / 2 - 3,
            if a.cat == i {
                style(Some(226))
            } else if a.hover == Some((2, i)) {
                style(Some(244))
            } else {
                normal
            },
        )
    }
    let page = (split - 7).max(1) as usize;
    let start = a.selected / page * page;
    for (i, index) in rows.iter().skip(start).take(page).enumerate() {
        put(
            f,
            6 + i as u16,
            edge + 2,
            &docs[*index].title,
            w - edge - 5,
            if a.selected == start + i {
                style(Some(51))
            } else if a.hover == Some((3, start + i)) {
                style(Some(244))
            } else {
                normal
            },
        )
    }
    let bw = (if a.view == 1 { half } else { w }) - 5;
    put(f, split, 2, " Source document ", bw, style(Some(244)));
    if !a.collection.is_empty() && a.opened != a.collection_opened {
        // Another document was opened or the view was closed.
        a.collection.clear();
    }
    if !a.collection.is_empty() && !a.info {
        let n = a.collection.len();
        let mut body: Vec<String> = Vec::new();
        a.collection_starts.clear();
        for (k, &i) in a.collection.iter().enumerate() {
            a.collection_starts.push(body.len());
            let d = &docs[i];
            body.extend(wrap(
                &format!("── [{}/{n}] {} ──", k + 1, d.title),
                bw as usize,
            ));
            body.extend(wrap(&d.source, bw as usize));
            body.push(String::new());
            body.extend(wrap(&d.display_body, bw as usize));
            body.push(String::new());
        }
        let visible = bottom.saturating_sub(split + 3).max(1) as usize;
        a.offset = a.offset.min(body.len().saturating_sub(visible));
        let current = a
            .collection_starts
            .iter()
            .rposition(|s| *s <= a.offset)
            .unwrap_or(0);
        a.opened = Some(a.collection[current]);
        a.collection_opened = a.opened;
        a.ai_source_shown = current + 1;
        put(
            f,
            split,
            2,
            &format!(
                " Sources · {}/{n} · lines {}–{}/{} ",
                current + 1,
                a.offset + 1,
                (a.offset + visible).min(body.len()),
                body.len()
            ),
            bw,
            style(Some(244)),
        );
        for (row, t) in body.iter().skip(a.offset).take(visible).enumerate() {
            let line = a.offset + row;
            let st = if a.collection_starts.contains(&line) {
                normal.add_modifier(Modifier::BOLD)
            } else {
                normal
            };
            put(f, split + 1 + row as u16, 2, t, bw, st)
        }
        put(f, bottom - 1, 20, "[Source file]", 15, normal);
        put(f, bottom - 1, 36, "[Info]", 6, normal);
        for (k, (x, label)) in source_tabs(n, w, a.view).into_iter().enumerate() {
            let st = if k == current {
                style(Some(51))
            } else {
                normal
            };
            put(f, bottom - 1, x, &label, str_width(&label), st);
        }
    } else if let Some(i) = a.opened {
        let d = &docs[i];
        put(
            f,
            split + 2,
            2,
            &d.title,
            bw,
            normal.add_modifier(Modifier::BOLD),
        );
        put(f, split + 3, 2, &d.source, bw, normal);
        let body = wrap(
            if a.info { &d.record } else { &d.display_body },
            bw as usize,
        );
        let visible = bottom.saturating_sub(split + 6).max(1) as usize;
        a.offset = a.offset.min(body.len().saturating_sub(visible));
        put(
            f,
            split,
            2,
            &format!(
                " Source document · Lines {}–{}/{} ",
                a.offset + 1,
                (a.offset + visible).min(body.len()),
                body.len()
            ),
            bw,
            style(Some(244)),
        );
        for (i, t) in body.iter().skip(a.offset).take(visible).enumerate() {
            put(f, split + 5 + i as u16, 2, t, bw, normal)
        }
        put(f, bottom - 1, 20, "[Source file]", 15, normal);
        put(
            f,
            bottom - 1,
            36,
            if a.info { "[Back]" } else { "[Info]" },
            6,
            normal,
        )
    } else {
        put(
            f,
            split + 2,
            2,
            "Select a document or press Enter.",
            bw,
            normal,
        )
    }
    put(f, bottom - 1, 2, "[Close document]", 16, style(Some(164)));
    if a.view == 1 {
        let pw = w - half - 4;
        let text = if bench || !ai.phase.is_empty() {
            if ai.text.is_empty() {
                format!("Lifecycle benchmark · {}", ai.phase)
            } else {
                ai.text.clone()
            }
        } else {
            AI_OFF_TEXT.into()
        };
        let lines = wrap(&answer_display(&text), (w - half - 5) as usize);
        // Answer on top, buttons and the question box at the bottom.
        let first = split + 1;
        let max = bottom.saturating_sub(first + 3).max(1) as usize;
        let skip = a.ai_offset.min(lines.len().saturating_sub(max));
        let phase = if ai.phase.is_empty() {
            "OFF"
        } else {
            &ai.phase
        };
        let range = if lines.len() > max {
            format!(
                " · lines {}–{}/{}",
                skip + 1,
                (skip + max).min(lines.len()),
                lines.len()
            )
        } else {
            String::new()
        };
        put(
            f,
            split,
            half + 2,
            &format!(" AI answer / {phase}{range} "),
            pw,
            style(Some(21)),
        );
        let mut bold = false;
        for t in &lines[..skip] {
            if t.trim().is_empty() {
                bold = false;
            }
            bold ^= t.matches("**").count() % 2 == 1;
        }
        for (i, t) in lines.iter().skip(skip).take(max).enumerate() {
            put_rich(
                f,
                first + i as u16,
                half + 2,
                t,
                w - half - 5,
                normal,
                &mut bold,
            )
        }
        for (x, label, _) in ai_buttons(phase, a.ai_source_count, a.ai_asked, a.ai_source_shown) {
            put(
                f,
                bottom - 2,
                half + 2 + x,
                &label,
                str_width(&label),
                normal,
            );
        }
        let question = if a.ai_editing {
            format!(" Ask > {}▏", a.ai_draft)
        } else {
            " Ask > click here or press [a], then type a question".into()
        };
        put(
            f,
            bottom - 1,
            half + 2,
            &question,
            pw,
            style(Some(if a.ai_editing { 254 } else { 250 })),
        );
        if bench {
            put(
                f,
                h - 2,
                1,
                "Lifecycle benchmark · Driver-controlled",
                w - 3,
                muted,
            )
        } else if a.ai_editing {
            put(f, h - 2, half + 2, "[Enter] Send · [Esc] Close", pw, muted)
        }
    }
    put(f, h - 1, 1, &a.notice, w - 3, normal);
    underline_hover(f, a, w, h, rows.len());
}
/// Hover feedback for every clickable button or label, like the top tabs:
/// underline the cells of the hovered target. List rows (categories,
/// documents) keep their background highlight instead.
fn underline_hover(f: &mut Frame, a: &App, w: u16, h: u16, count: usize) {
    if let Some(target) = a.hover.filter(|t| !matches!(t.0, 2 | 3)) {
        let y = a.hover_row;
        if y < h {
            for x in 0..w {
                if hit(x, y, w, h, a, count) == Some(target) {
                    let cell = &mut f.buffer_mut()[(x, y)];
                    cell.modifier.insert(Modifier::UNDERLINED);
                }
            }
        }
    }
}
fn hit(x: u16, y: u16, w: u16, h: u16, a: &App, count: usize) -> Option<(u8, usize)> {
    if w < 90 || h < 24 {
        return None;
    }
    if y == 0 && x >= w - 24 {
        return Some((8, 0));
    }
    if y == hint_row(w) && a.view < 2 {
        let mut at = 1;
        for (i, (t, key)) in hints(a.editing).iter().enumerate() {
            let width = str_width(t);
            if key.is_some() && x >= at && x < at + width {
                return Some((15, i));
            }
            at += width + 2;
        }
    }
    if y == 1 {
        for (i, (left, t)) in tabs(a.view).iter().enumerate() {
            if x >= *left && x < *left + t.len() as u16 {
                return Some((0, i));
            }
        }
    }
    if a.view == 2 {
        return a
            .status_buttons
            .iter()
            .find(|(bx, by, bw, _)| y == *by && x >= *bx && x < bx + bw)
            .map(|(_, _, _, kind)| (*kind, 0));
    }
    let (edge, half, split, bottom) = geometry(w, h, a.view);
    if a.view == 1 && x >= half + 2 && x < w - 2 {
        if y == bottom - 1 {
            return Some((9, 0));
        }
        if y == bottom - 2 {
            let rel = x - (half + 2);
            for (at, label, kind) in ai_buttons(
                &a.ai_phase,
                a.ai_source_count,
                a.ai_asked,
                a.ai_source_shown,
            ) {
                if rel >= at && rel < at + str_width(&label) {
                    return Some((kind, 0));
                }
            }
        }
    }
    let sy = if w >= 115 { 1 } else { 2 };
    let sx = if w >= 115 {
        tabs(a.view)
            .last()
            .map(|(x, t)| x + t.len() as u16 + 1)
            .unwrap()
    } else {
        1
    };
    if (a.editing || !a.query.is_empty()) && y == sy && x >= sx {
        return Some((1, 0));
    }
    if (6..6 + CATS.len().div_ceil(2) as u16).contains(&y) && x >= 2 && x < edge - 1 {
        let index = ((y - 6) * 2 + if x < 2 + edge / 2 { 0 } else { 1 }) as usize;
        return (index < CATS.len()).then_some((2, index));
    }
    let page = (split - 7).max(1) as usize;
    let start = a.selected / page * page;
    if (6..split - 1).contains(&y) && x > edge && x < w - 2 && start + ((y - 6) as usize) < count {
        return Some((3, start + (y - 6) as usize));
    }
    if y == bottom - 1 && !a.collection.is_empty() {
        for (k, (at, label)) in source_tabs(a.collection.len(), w, a.view)
            .iter()
            .enumerate()
        {
            if x >= *at && x < at + str_width(label) {
                return Some((14, k));
            }
        }
    }
    if y == bottom - 1 {
        if (2..18).contains(&x) {
            return Some((4, 0));
        }
        if (20..35).contains(&x) {
            return Some((5, 0));
        }
        if (36..42).contains(&x) {
            return Some((6, 0));
        }
    }
    None
}
fn windows_source_script(path: &str, page: u64) -> String {
    let path = path.replace('\'', "''");
    if page == 0 {
        return format!("$ErrorActionPreference='Stop'; Start-Process -FilePath '{path}'");
    }
    // Shell-opening a .pdf path drops #page. Edge's PDF viewer accepts a file URI
    // with a page fragment, including WSL's UNC paths and Korean filenames.
    format!(
        "$ErrorActionPreference='Stop'; $sosSource='{path}'; \
         $sosUri=([Uri]::new($sosSource)).AbsoluteUri+'#page={page}'; \
         $sosEdge=@(\"${{env:ProgramFiles(x86)}}\\Microsoft\\Edge\\Application\\msedge.exe\",\"$env:ProgramFiles\\Microsoft\\Edge\\Application\\msedge.exe\") | Where-Object {{ Test-Path $_ }} | Select-Object -First 1; \
         if ($sosEdge) {{ Start-Process -FilePath $sosEdge -ArgumentList ('\"'+$sosUri+'\"') }} \
         else {{ Start-Process -FilePath $sosSource; exit 10 }}"
    )
}
fn powershell(script: &str) -> Command {
    let b = script
        .encode_utf16()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<_>>();
    let mut c = Command::new("powershell.exe");
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &STANDARD.encode(b),
    ]);
    c
}
/// LICENSES next to the app (release) or in the project (development).
fn licenses_dir(content: &Path) -> PathBuf {
    let data = layout::data_root(content);
    let mut dir = data.parent().map(Path::to_path_buf).unwrap_or(data);
    for _ in 0..3 {
        if dir.join("LICENSES").is_dir() {
            return dir.join("LICENSES");
        }
        match dir.parent() {
            Some(p) => dir = p.to_path_buf(),
            None => break,
        }
    }
    dir.join("LICENSES")
}
fn open_folder(path: &Path) -> String {
    if !path.is_dir() {
        return format!("Folder not found: {}", path.display());
    }
    let opener = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    match Command::new(opener)
        .arg(layout::plain(path.to_path_buf()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => format!("Opened the folder: {}", path.display()),
        Err(e) => format!("Could not open the folder ({e}): {}", path.display()),
    }
}
fn open_pdf(d: &Doc, _pdf: &Path) -> String {
    let result = (|| -> Result<bool, Box<dyn std::error::Error>> {
        let mut windows_fallback = false;
        let mut cmd = if let Ok(handler) = env::var("BROWSER") {
            let mut parts = shell_words::split(&handler)?;
            if parts.is_empty() {
                return Err("Empty opener".into());
            }
            let has = parts.iter().any(|p| p.contains("%s"));
            for p in &mut parts {
                *p = p.replace("%s", &d.original_uri)
            }
            if !has {
                parts.push(d.original_uri.clone())
            }
            let mut c = Command::new(&parts[0]);
            c.args(&parts[1..]);
            c
        } else if cfg!(windows) {
            windows_fallback = true;
            let path = layout::plain(d.original_path.clone());
            let s = windows_source_script(path.to_str().ok_or("Source path")?, d.spread);
            powershell(&s)
        } else if fs::read_to_string("/proc/sys/kernel/osrelease")
            .unwrap_or_default()
            .to_lowercase()
            .contains("microsoft")
            && Command::new("powershell.exe")
                .arg("-Version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok()
        {
            windows_fallback = true;
            let path = Command::new("wslpath")
                .args(["-w", d.original_path.to_str().ok_or("Source path")?])
                .output()?;
            if !path.status.success() {
                return Err("wslpath failed".into());
            }
            let s = windows_source_script(String::from_utf8(path.stdout)?.trim(), d.spread);
            powershell(&s)
        } else {
            let mut c = Command::new(if cfg!(target_os = "macos") {
                "open"
            } else {
                "xdg-open"
            });
            c.arg(&d.original_uri);
            c
        };
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(s) = child.try_wait()? {
                return if s.success() {
                    Ok(d.spread > 0)
                } else if windows_fallback && s.code() == Some(10) {
                    Ok(false)
                } else {
                    Err("viewer failed".into())
                };
            }
            if Instant::now() > end {
                child.kill()?;
                child.wait()?;
                return Err("viewer timeout".into());
            }
            thread::sleep(Duration::from_millis(20))
        }
    })();
    match result {
        Ok(true) => format!("Source PDF requested · page {}", d.spread),
        Ok(false) if d.spread > 0 => format!(
            "Source opened · navigate to PDF page {} in your viewer",
            d.spread
        ),
        Ok(false) => "Source text opened".into(),
        Err(_) => "Source open failed: viewer unavailable or timed out.".into(),
    }
}
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), DisableMouseCapture, LeaveAlternateScreen);
    }
}
/// Headless real-model check for a new machine or OS (no terminal UI).
/// Prints one JSON line per step; exits non-zero on the first failure.
fn ai_check_run(
    docs: &[Doc],
    data: &Path,
    question: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    use ai_runtime::Controller;
    let emit = |v: serde_json::Value| {
        println!("{v}");
        let _ = io::Write::flush(&mut io::stdout());
    };
    let wait = |c: &mut Controller, phase: &str, secs: u64| -> Result<u128, String> {
        let start = Instant::now();
        loop {
            c.poll();
            // A headless check cannot answer the low-memory question; report it.
            if matches!(
                c.status.phase.as_str(),
                "ERROR" | "UNAVAILABLE" | "CONFIRM_MEMORY"
            ) {
                return Err(c.status.text.clone());
            }
            if c.status.phase == phase {
                return Ok(start.elapsed().as_millis());
            }
            if start.elapsed() > Duration::from_secs(secs) {
                return Err(format!(
                    "Timed out waiting for {phase} (now {})",
                    c.status.phase
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    };
    let mut c = Controller::new(data.to_path_buf(), ai_corpus(docs));
    emit(
        serde_json::json!({"step":"platform","platform":layout::platform(),"data":data.display().to_string(),"memory_check_skipped":env::var("SOS_AI_SKIP_MEMORY_CHECK").as_deref() == Ok("1")}),
    );
    if let Some(reason) = &c.unavailable {
        return Err(reason.clone().into());
    }
    c.start();
    let ms = wait(&mut c, "READY", 600)?;
    emit(
        serde_json::json!({"step":"ready","ms":ms,"note":"the first start includes hashing the model and engine"}),
    );
    c.submit(question.to_string());
    let ms = wait(&mut c, "READY", 900)?;
    let preview: String = c.status.text.chars().take(160).collect();
    emit(
        serde_json::json!({"step":"answer","ms":ms,"sources":c.status.sources.len(),"preview":preview}),
    );
    c.stop();
    let ms = wait(&mut c, "OFF", 15)?;
    emit(serde_json::json!({"step":"off","ms":ms}));
    c.start();
    let ms = wait(&mut c, "READY", 600)?;
    emit(
        serde_json::json!({"step":"ready_again","ms":ms,"note":"hashes are not recomputed within one run"}),
    );
    c.submit(question.to_string());
    thread::sleep(Duration::from_millis(500));
    c.stop();
    let ms = wait(&mut c, "OFF", 15)?;
    emit(serde_json::json!({"step":"cancel_during_answer","ms":ms}));
    emit(serde_json::json!({"step":"done"}));
    Ok(())
}
/// Headless evaluation run (dev/poc/model-evaluation/run_eval.py): starts the
/// model once, asks each question of a JSON-lines file (`id`, `question`) the
/// way the app does, and prints one JSON line per answer. An answer that stops
/// the engine is recorded and the model is started again; nothing is re-asked.
fn ai_eval_run(docs: &[Doc], data: &Path, input: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use ai_runtime::Controller;
    let wait = |c: &mut Controller, phases: &[&str], secs: u64| -> Result<String, String> {
        let start = Instant::now();
        loop {
            c.poll();
            if phases.contains(&c.status.phase.as_str()) {
                return Ok(c.status.phase.clone());
            }
            if matches!(c.status.phase.as_str(), "UNAVAILABLE" | "CONFIRM_MEMORY") {
                return Err(c.status.text.clone());
            }
            if start.elapsed() > Duration::from_secs(secs) {
                return Err(format!("Timed out (now {})", c.status.phase));
            }
            thread::sleep(Duration::from_millis(50));
        }
    };
    let mut c = Controller::new(data.to_path_buf(), ai_corpus(docs));
    if let Some(reason) = &c.unavailable {
        return Err(reason.clone().into());
    }
    let start_model = |c: &mut Controller| -> Result<(), String> {
        c.start();
        match wait(c, &["READY", "ERROR"], 600)?.as_str() {
            "READY" => Ok(()),
            _ => Err(c.status.text.clone()),
        }
    };
    start_model(&mut c)?;
    for line in fs::read_to_string(input)?
        .lines()
        .filter(|l| !l.trim().is_empty())
    {
        let row: serde_json::Value = serde_json::from_str(line)?;
        let question = row["question"].as_str().ok_or("Missing question")?;
        let started = Instant::now();
        c.submit(question.to_string());
        let phase = wait(&mut c, &["READY", "ERROR"], 900)?;
        println!(
            "{}",
            serde_json::json!({"id": row["id"], "question": question, "phase": phase,
                "text": c.status.text, "sources": c.status.sources,
                "generated": c.status.text.starts_with("AI-generated answer"),
                "ms": started.elapsed().as_millis()})
        );
        io::Write::flush(&mut io::stdout())?;
        if phase != "READY" {
            // A fatal error turns the AI off; `start` does nothing until the
            // worker has released its engine.
            let until = Instant::now() + Duration::from_secs(30);
            while c.running() && Instant::now() < until {
                c.poll();
                thread::sleep(Duration::from_millis(50));
            }
            start_model(&mut c)?;
        }
    }
    c.stop();
    wait(&mut c, &["OFF"], 15)?;
    Ok(())
}
/// Classic Windows console with a CJK font: measure which ambiguous-width
/// characters it draws two cells wide and spell them out in displayed text
/// (see `console_width`). Search still uses the original body.
fn narrow_for_console(docs: &mut [Doc]) {
    let candidates: std::collections::HashSet<char> = docs
        .iter()
        .flat_map(|d| {
            d.title
                .chars()
                .chain(d.display_body.chars())
                .chain(d.record.chars())
        })
        .filter(|c| console_width::is_ambiguous(*c))
        .collect();
    if console_width::init(candidates).is_empty() {
        return;
    }
    for d in docs {
        for field in [&mut d.title, &mut d.display_body, &mut d.record] {
            if let std::borrow::Cow::Owned(s) = console_width::text(field) {
                *field = s;
            }
        }
    }
}
/// Documents the AI may use. `kit_document` marks unadapted NHS copies: an
/// AI answer is an adaptation, so it shows them as kit documents and never
/// names the NHS (NHS website terms 3.6).
fn ai_corpus(docs: &[Doc]) -> Vec<serde_json::Value> {
    docs.iter()
        .map(|d| {
            serde_json::json!({"id":d.id,"title":d.title,"body":d.body,
                "original_uri":d.original_uri,"kit_document":d.kit_document})
        })
        .collect()
}
/// `s`: the first press gathers every linked source into one scrollable view
/// in the left pane; later presses jump to the next source in it.
fn open_ai_source(a: &mut App, docs: &[Doc], ids: &[String]) {
    if ids.is_empty() {
        a.notice = "No sources are linked. Use [/] search instead.".into();
        return;
    }
    let found: Vec<usize> = ids
        .iter()
        .filter_map(|id| docs.iter().position(|d| &d.id == id))
        .collect();
    if found.is_empty() {
        a.notice = "This document is not in the current list. Look for it with [/] search.".into();
        return;
    }
    a.info = false;
    if a.collection != found || a.opened != a.collection_opened {
        a.collection = found;
        a.collection_starts.clear();
        a.opened = Some(a.collection[0]);
        a.collection_opened = a.opened;
        a.offset = 0;
        a.ai_source_shown = 1;
    }
    a.notice = format!(
        "{} source(s) are collected on the left. Click [1] [2] … at the lower left or use ←/→ to move between them.",
        a.collection.len()
    );
}
fn run(docs: &[Doc], pdf: &Path, state: Option<&Path>) -> io::Result<()> {
    enable_raw_mode()?;
    let _g = Guard;
    execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
    let mut t = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    t.hide_cursor()?;
    let mut a = App::default();
    let mut ai = Ai::default();
    // The data folder holds content-library, models, runtime and assets.json.
    let root = layout::data_root(pdf);
    let corpus = ai_corpus(docs);
    let mut engine = ai_runtime::Controller::new(root, corpus);
    let mut dirty = true;
    let mut ai_raw = String::new();
    let mut last_sample = Instant::now() - Duration::from_secs(2);
    loop {
        if state.is_none() {
            if engine.poll() {
                dirty = true;
                a.ai_offset = 0;
                a.ai_source_shown = 0;
                a.collection.clear();
            }
            if a.ai_pending.is_some() {
                match engine.status.phase.as_str() {
                    "READY" => {
                        engine.submit(a.ai_pending.take().unwrap());
                        a.notice.clear();
                        dirty = true;
                    }
                    "STARTING" | "CONFIRM_MEMORY" | "CONFIRM_INSTALL" | "INSTALLING"
                    | "INSTALLED" => {}
                    _ => {
                        a.ai_pending = None;
                        a.notice = "The AI did not turn on, so the question was not sent. See the note in the AI answer panel.".into();
                        dirty = true;
                    }
                }
            }
            a.ai_source_count = engine.status.sources.len();
            a.ai_phase = engine.status.phase.clone();
            if ai.phase != engine.status.phase || ai_raw != engine.status.text {
                ai.phase = engine.status.phase.clone();
                ai_raw = engine.status.text.clone();
                ai.text = console_width::text(&ai_raw).into_owned();
                dirty = true;
            }
        }
        if let Some(p) = state {
            let n = fs::read(p)
                .ok()
                .and_then(|b| serde_json::from_slice::<Ai>(&b).ok())
                .unwrap_or_default();
            if n != ai {
                ai = n;
                dirty = true
            }
        }
        // Sample available memory once a second for the Status chart; the
        // Status view redraws with each sample.
        if last_sample.elapsed() >= Duration::from_secs(1) {
            last_sample = Instant::now();
            if let Some(kb) = ai_runtime::available_memory_kib() {
                a.mem_history.push_back(kb);
                while a.mem_history.len() > 60 {
                    a.mem_history.pop_front();
                }
            }
            if a.view == 2 {
                dirty = true;
            }
        }
        if !dirty && !event::poll(Duration::from_millis(100))? {
            continue;
        }
        let rows = browse(docs, &a.query, CATS[a.cat]);
        a.cat_total = if a.query.is_empty() {
            rows.len()
        } else {
            browse(docs, "", CATS[a.cat]).len()
        };
        a.selected = a.selected.min(rows.len().saturating_sub(1));
        if a.view == 2 {
            a.status = status_sections(pdf, docs, &engine, &a.mem_history);
        }
        if dirty {
            t.draw(|f| {
                draw(f, &mut a, docs, &rows, &ai, state.is_some());
                console_width::fix_buffer(f.buffer_mut());
            })?;
            dirty = false
        }
        if a.map_installing {
            // The "installing" notice is on screen; checking large files takes a while.
            let data = layout::data_root(pdf);
            let maps_dir = maps::data_path(pdf);
            let _ = fs::create_dir_all(&maps_dir);
            let free = ai_pack::free_space(&maps_dir);
            map_files_install(&mut a, &data, &maps_dir, free);
            dirty = true;
            continue;
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        let mut ev = event::read()?;
        if let Event::Mouse(m) = &ev {
            if m.kind == MouseEventKind::Down(MouseButton::Left) {
                let (w, h) = crossterm::terminal::size()?;
                if let Some(code) =
                    hint_hit(m.column, m.row, w, h, a.editing).filter(|_| a.view < 2)
                {
                    a.ai_editing = false;
                    ev = Event::Key(crossterm::event::KeyEvent::new(
                        code,
                        crossterm::event::KeyModifiers::NONE,
                    ));
                }
            }
        }
        match ev {
            Event::Resize(_, _) => dirty = true,
            Event::Key(mut k)
                if k.kind == KeyEventKind::Press || k.kind == KeyEventKind::Repeat =>
            {
                if k.modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL)
                    && matches!(k.code, KeyCode::Char('j') | KeyCode::Char('m'))
                {
                    k.code = KeyCode::Enter;
                }
                if k.modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL)
                    && k.code == KeyCode::Char('c')
                {
                    break;
                }
                // Enter/Esc also work while a Korean input method is composing,
                // which can hold back a single y/n key.
                if matches!(
                    engine.status.phase.as_str(),
                    "CONFIRM_MEMORY" | "CONFIRM_INSTALL"
                ) && !a.ai_editing
                    && !a.editing
                    && matches!(
                        k.code,
                        KeyCode::Char('y' | 'Y' | 'n' | 'N') | KeyCode::Enter | KeyCode::Esc
                    )
                {
                    if matches!(k.code, KeyCode::Char('y' | 'Y') | KeyCode::Enter) {
                        engine.confirm();
                        a.notice.clear();
                    } else {
                        engine.decline();
                        a.ai_pending = None;
                        a.notice = "The AI was not turned on.".into();
                    }
                    a.view = 1;
                    a.ai_offset = 0;
                    dirty = true;
                    continue;
                }
                if a.ai_editing {
                    match k.code {
                        KeyCode::Enter => send_question(&mut a, &mut engine),
                        KeyCode::Esc => a.ai_editing = false,
                        KeyCode::Backspace => {
                            a.ai_draft.pop();
                        }
                        KeyCode::Char(c) if a.ai_draft.chars().count() < 1000 => a.ai_draft.push(c),
                        _ => {}
                    }
                } else if a.editing {
                    match k.code {
                        KeyCode::Enter => {
                            a.query = a.draft.clone();
                            a.editing = false;
                            a.selected = 0;
                            a.opened = None
                        }
                        KeyCode::Esc => a.editing = false,
                        KeyCode::Backspace => {
                            a.draft.pop();
                        }
                        KeyCode::Char(c) => a.draft.push(c),
                        _ => {}
                    }
                } else {
                    match k.code {
                        KeyCode::Char('q') => break,
                        KeyCode::Enter if a.map_install.is_some() => {
                            a.notice = "Checking and installing the map files…".into();
                            a.map_installing = true
                        }
                        KeyCode::Esc if a.map_install.is_some() => {
                            a.map_install = None;
                            a.notice = "The map files were not installed.".into()
                        }
                        KeyCode::Char('f') if a.view == 0 && CATS[a.cat] == "Maps" => {
                            let data = layout::data_root(pdf);
                            map_files_prepare(&mut a, &data, &ai_pack::search_dirs(&data))
                        }
                        KeyCode::Char('p') if state.is_none() => {
                            engine.toggle();
                            a.view = 1;
                            a.ai_editing = false;
                            a.ai_offset = 0;
                        }
                        KeyCode::Char('a') if state.is_none() => {
                            a.view = 1;
                            a.ai_editing = true;
                        }
                        KeyCode::Char('s') if a.view == 1 => {
                            open_ai_source(&mut a, docs, &engine.status.sources);
                        }
                        KeyCode::Char('1') => a.view = 0,
                        KeyCode::Char('2') => {
                            a.view = if a.view == 1 { 0 } else { 1 };
                            // Opening the AI pane focuses its question box.
                            a.ai_editing = a.view == 1 && state.is_none();
                        }
                        KeyCode::Char('3') => a.view = 2,
                        KeyCode::Char('g') if a.view == 2 => {
                            a.notice = maps::reset_software_gl(pdf)
                        }
                        KeyCode::Char('l') if a.view == 2 => {
                            a.notice = open_folder(&licenses_dir(pdf))
                        }
                        KeyCode::Char('c') => copy_current(&mut a, docs, &ai_raw),
                        KeyCode::Char('4') => a.notice = maps::launch(pdf),
                        KeyCode::Char('/') if a.view < 2 => {
                            a.draft = a.query.clone();
                            a.editing = true
                        }
                        KeyCode::Tab if a.view < 2 => {
                            a.cat = (a.cat + 1) % CATS.len();
                            a.selected = 0;
                            a.opened = None
                        }
                        KeyCode::Right if !a.collection.is_empty() => {
                            let next = a.ai_source_shown.min(a.collection.len() - 1);
                            show_source(&mut a, docs, next);
                        }
                        KeyCode::Left if !a.collection.is_empty() => {
                            let prev = a.ai_source_shown.saturating_sub(2);
                            show_source(&mut a, docs, prev);
                        }
                        KeyCode::Down => {
                            a.selected = (a.selected + 1).min(rows.len().saturating_sub(1))
                        }
                        KeyCode::Up => a.selected = a.selected.saturating_sub(1),
                        KeyCode::Enter if !rows.is_empty() => {
                            a.opened = Some(rows[a.selected]);
                            a.offset = 0;
                            a.info = false;
                            a.notice.clear()
                        }
                        KeyCode::Esc => {
                            a.opened = None;
                            a.notice.clear()
                        }
                        KeyCode::Char('i') if a.opened.is_some() => {
                            a.info = !a.info;
                            a.offset = 0
                        }
                        KeyCode::Char('o') => {
                            if let Some(i) = a.opened {
                                a.notice = open_pdf(&docs[i], pdf)
                            }
                        }
                        KeyCode::PageDown => {
                            let (w, h) = crossterm::terminal::size()?;
                            let (_, _, split, bottom) = geometry(w, h, a.view);
                            a.offset += bottom.saturating_sub(split + 6).max(1) as usize
                        }
                        KeyCode::PageUp => {
                            let (w, h) = crossterm::terminal::size()?;
                            let (_, _, split, bottom) = geometry(w, h, a.view);
                            a.offset = a
                                .offset
                                .saturating_sub(bottom.saturating_sub(split + 6).max(1) as usize)
                        }
                        _ => {}
                    }
                }
                dirty = true;
            }
            Event::Mouse(m) => {
                let (w, h) = crossterm::terminal::size()?;
                let target = hit(m.column, m.row, w, h, &a, rows.len());
                if target != a.hover || (target.is_some() && m.row != a.hover_row) {
                    a.hover = target;
                    a.hover_row = m.row;
                    dirty = true
                }
                match m.kind {
                    MouseEventKind::Down(MouseButton::Left) => {
                        if let Some((kind, n)) = target {
                            if !matches!(kind, 8..=18) {
                                a.ai_editing = false;
                            }
                            match kind {
                                11 => copy_current(&mut a, docs, &ai_raw),
                                14 => show_source(&mut a, docs, n),
                                16 => engine.toggle(),
                                17 => a.notice = maps::reset_software_gl(pdf),
                                18 => a.notice = open_folder(&licenses_dir(pdf)),
                                12 => {
                                    engine.confirm();
                                    a.notice.clear();
                                }
                                13 => {
                                    engine.decline();
                                    a.ai_pending = None;
                                    a.notice = "The AI was not turned on.".into();
                                }
                                10 => open_ai_source(&mut a, docs, &engine.status.sources),
                                8 if state.is_none() => {
                                    engine.toggle();
                                    a.view = 1;
                                    a.ai_editing = false;
                                    a.ai_offset = 0;
                                }
                                9 if state.is_none() => {
                                    a.ai_editing = true;
                                    a.editing = false;
                                }
                                0 if n == 3 => a.notice = maps::launch(pdf),
                                0 => {
                                    a.view = if n == 1 {
                                        if a.view == 1 {
                                            0
                                        } else {
                                            1
                                        }
                                    } else {
                                        n as u8
                                    };
                                    a.editing = false;
                                    a.ai_editing = a.view == 1 && state.is_none();
                                }
                                1 => {
                                    a.draft = a.query.clone();
                                    a.editing = true
                                }
                                2 => {
                                    a.cat = n.min(CATS.len() - 1);
                                    a.selected = 0;
                                    a.opened = None;
                                    a.editing = false
                                }
                                3 => {
                                    a.selected = n;
                                    a.opened = Some(rows[n]);
                                    a.offset = 0;
                                    a.info = false;
                                    a.editing = false
                                }
                                4 => a.opened = None,
                                5 => {
                                    if let Some(i) = a.opened {
                                        a.notice = open_pdf(&docs[i], pdf)
                                    }
                                }
                                6 => {
                                    a.info = !a.info;
                                    a.offset = 0
                                }
                                _ => {}
                            }
                            dirty = true
                        }
                    }
                    MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                        let down = m.kind == MouseEventKind::ScrollDown;
                        if a.view == 1 && m.column > w / 2 && m.row > geometry(w, h, a.view).2 {
                            a.ai_offset = if down {
                                a.ai_offset.saturating_add(3)
                            } else {
                                a.ai_offset.saturating_sub(3)
                            };
                        } else if m.row > geometry(w, h, a.view).2 && a.opened.is_some() {
                            a.offset = if down {
                                a.offset + 3
                            } else {
                                a.offset.saturating_sub(3)
                            }
                        } else {
                            a.selected = if down {
                                (a.selected + 3).min(rows.len().saturating_sub(1))
                            } else {
                                a.selected.saturating_sub(3)
                            }
                        }
                        dirty = true
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(())
}
/// Project folder for tests. `SOS_TEST_PROJECT_ROOT` lets a test binary built
/// here run on another OS (e.g. Windows reading `\\wsl.localhost\...`).
#[cfg(test)]
pub(crate) fn project_root() -> PathBuf {
    env::var_os("SOS_TEST_PROJECT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut root: Option<PathBuf> = None;
    let mut state = None;
    let mut dump = false;
    let mut status_only = false;
    let mut ai_check = false;
    let mut ai_eval: Option<PathBuf> = None;
    let mut query = String::new();
    let mut cat = "All".to_string();
    let mut args = env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => root = Some(PathBuf::from(args.next().ok_or("Missing root")?)),
            "--ai-benchmark-state" => {
                state = Some(PathBuf::from(args.next().ok_or("Missing state")?))
            }
            "--dump" => dump = true,
            "--status" => status_only = true,
            "--ai-check" => ai_check = true,
            "--ai-eval" => ai_eval = Some(PathBuf::from(args.next().ok_or("Missing questions")?)),
            "--query" => query = args.next().ok_or("Missing query")?,
            "--category" => cat = args.next().ok_or("Missing category")?,
            _ => return Err(format!("Unknown argument: {a}").into()),
        }
    }
    let root = match root {
        Some(r) => r,
        None => layout::default_content_root()?,
    };
    if status_only {
        print!("{}", status::report(&root)?);
        return Ok(());
    }
    let (mut docs, pdf) = load(&root)?;
    if let Some(input) = ai_eval {
        return ai_eval_run(&docs, &layout::data_root(&root), &input);
    }
    if ai_check {
        let question = if query.is_empty() {
            "What should I do with the refrigerator door in a power outage?"
        } else {
            &query
        };
        return ai_check_run(&docs, &layout::data_root(&root), question);
    }
    if dump {
        let selected = search(&docs, &query, &cat);
        println!(
            "{}",
            serde_json::to_string(&selected.iter().map(|i| &docs[*i]).collect::<Vec<_>>())?
        )
    } else {
        if cfg!(windows) {
            narrow_for_console(&mut docs);
        }
        run(&docs, &pdf, state.as_deref())?
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    /// Three short English test documents (dev/fixtures/make-library-en.py).
    pub fn fixture_root() -> PathBuf {
        crate::project_root().join("dev/fixtures/library-en")
    }
    pub fn load_fixture_docs() -> Vec<Doc> {
        load(&fixture_root()).unwrap().0
    }
    /// A private copy of the fixture library that a test may damage.
    pub fn copy_fixture_to_temp(name: &str) -> PathBuf {
        fn copy(from: &Path, to: &Path) {
            fs::create_dir_all(to).unwrap();
            for e in fs::read_dir(from).unwrap() {
                let e = e.unwrap();
                let target = to.join(e.file_name());
                if e.file_type().unwrap().is_dir() {
                    copy(&e.path(), &target);
                } else {
                    fs::copy(e.path(), target).unwrap();
                }
            }
        }
        let to = env::temp_dir().join(format!("gsak-library-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&to);
        copy(&fixture_root(), &to);
        to
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fixture_root, load_fixture_docs};
    use ratatui::backend::TestBackend;

    #[test]
    fn answer_markdown_keeps_emphasis_as_bold_and_plain_list_markers() {
        assert_eq!(
            answer_display(
                "**Teens:**\n*   Write feelings down\n    *   Sub item\n- Already a dash"
            ),
            "**Teens:**\n- Write feelings down\n  - Sub item\n- Already a dash"
        );
        let mut terminal = Terminal::new(TestBackend::new(30, 2)).unwrap();
        terminal
            .draw(|f| {
                let mut bold = false;
                put_rich(f, 0, 0, "a **bold** b", 28, style(None), &mut bold);
                put_rich(f, 1, 0, "**open", 28, style(None), &mut bold);
                assert!(bold);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        let row: String = (0..12).map(|x| buf[(x, 0)].symbol().to_string()).collect();
        assert!(!row.contains('*'));
        assert!(buf[(2, 0)].modifier.contains(Modifier::BOLD));
        assert!(!buf[(0, 0)].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn ai_source_button_opens_original_even_after_off_or_failure() {
        let root = fixture_root();
        let (docs, _) = load(&root).unwrap();
        let id = docs[0].id.clone();
        let mut a = App {
            view: 1,
            ai_source_count: 1,
            ..App::default()
        };
        let (_, half, _, bottom) = geometry(120, 30, 1);
        let (at, _, kind) = ai_buttons("", 1, false, 0)[1].clone();
        assert_eq!(kind, 10);
        assert_eq!(
            hit(half + 2 + at, bottom - 2, 120, 30, &a, 1),
            Some((10, 0))
        );
        assert_eq!(hit(half + 3, bottom - 1, 120, 30, &a, 1), Some((9, 0)));
        for phase in ["READY", "ERROR", "OFF"] {
            open_ai_source(&mut a, &docs, &["missing".into(), id.clone()]);
            assert_eq!(a.opened, Some(0));
            assert!(!a.info);
            assert_eq!(a.offset, 0);
            let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
            terminal
                .draw(|f| {
                    draw(
                        f,
                        &mut a,
                        &docs,
                        &[0],
                        &Ai {
                            phase: phase.into(),
                            text: "An answer or an error note".into(),
                            ..Ai::default()
                        },
                        false,
                    )
                })
                .unwrap();
            let text = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            assert!(text.replace(' ', "").contains("[sViewsources·1]"));
            assert!(text.contains("[1]"));
            assert!(text.replace(' ', "").contains("Anansweroranerrornote"));
        }
        open_ai_source(&mut a, &docs, &[]);
        assert!(a.notice.contains("[/] search"));
    }

    #[test]
    fn hint_line_and_source_tabs_are_clickable() {
        // Hint line: each entry maps to its key; plain text does not.
        let row = hint_row(120);
        assert_eq!(hint_hit(1, row, 120, 30, false), Some(KeyCode::Char('/')));
        let x = hint_text(false).find("[Tab]").unwrap() as u16 + 1;
        assert_eq!(hint_hit(x, row, 120, 30, false), Some(KeyCode::Tab));
        let x = str_width(&hint_text(false)[..hint_text(false).find("[↑↓]").unwrap()]) + 1;
        assert_eq!(hint_hit(x, row, 120, 30, false), None);
        assert_eq!(hint_hit(1, row, 120, 30, true), None);
        assert_eq!(hint_hit(10, row, 120, 30, true), Some(KeyCode::Enter));
        assert_eq!(hint_hit(1, row + 1, 120, 30, false), None);
        // Source tabs: [1] [2] [3] right-aligned on the left pane, clear of [Info].
        let tabs = source_tabs(3, 120, 1);
        assert_eq!(
            tabs.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(),
            ["[1]", "[2]", "[3]"]
        );
        assert!(tabs[0].0 >= 43 && tabs[2].0 + 3 <= 2 + 60 - 5);
        let a = App {
            view: 1,
            collection: vec![0, 1, 2],
            ..App::default()
        };
        let (_, _, _, bottom) = geometry(120, 30, 1);
        assert_eq!(hit(tabs[1].0, bottom - 1, 120, 30, &a, 3), Some((14, 1)));
    }

    #[test]
    fn status_buttons_are_underlined_on_hover() {
        let root = fixture_root();
        let (docs, _) = load(&root).unwrap();
        let mut a = App {
            view: 2,
            status: vec![Section {
                title: " AI ",
                color: 226,
                lines: vec![StatusLine::Button("[p AI on/off]".into(), 16)],
            }],
            ..App::default()
        };
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal
            .draw(|f| draw(f, &mut a, &docs, &[0], &Ai::default(), false))
            .unwrap();
        let (x, y, bw, kind) = a.status_buttons[0];
        assert_eq!(kind, 16);
        a.hover = hit(x + 1, y, 120, 30, &a, 1);
        a.hover_row = y;
        assert_eq!(a.hover, Some((16, 0)));
        terminal
            .draw(|f| draw(f, &mut a, &docs, &[0], &Ai::default(), false))
            .unwrap();
        let buf = terminal.backend().buffer();
        for cx in x..x + bw {
            assert!(
                buf[(cx, y)].modifier.contains(Modifier::UNDERLINED),
                "x={cx}"
            );
        }
        assert!(!buf[(x + bw, y)].modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn hovered_buttons_are_underlined_like_tabs() {
        let root = fixture_root();
        let (docs, _) = load(&root).unwrap();
        let row = hint_row(120);
        let x = hint_text(false).find("[Tab]").unwrap() as u16 + 2;
        let mut a = App {
            hover: hit(x, row, 120, 30, &App::default(), 1),
            hover_row: row,
            ..App::default()
        };
        assert_eq!(a.hover, Some((15, 1)));
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal
            .draw(|f| draw(f, &mut a, &docs, &[0], &Ai::default(), false))
            .unwrap();
        let buf = terminal.backend().buffer();
        let start = hint_text(false).find("[Tab]").unwrap() as u16 + 1;
        // The whole "[Tab] Category" entry is underlined, its neighbours are not.
        for x in start..start + str_width("[Tab] Category") {
            assert!(
                buf[(x, row)].modifier.contains(Modifier::UNDERLINED),
                "x={x}"
            );
        }
        assert!(!buf[(start - 2, row)]
            .modifier
            .contains(Modifier::UNDERLINED));
        assert!(!buf[(1, row)].modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn every_category_is_visible_and_clickable() {
        use ratatui::{backend::TestBackend, Terminal};
        for (w, h) in [(90, 24), (120, 30), (160, 50)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            let mut app = App::default();
            terminal
                .draw(|f| draw(f, &mut app, &[], &[], &Ai::default(), false))
                .unwrap();
            let (edge, _, split, _) = geometry(w, h, 0);
            for (i, cat) in CATS.iter().enumerate() {
                let x = 2 + (i as u16 % 2) * (edge / 2);
                let y = 6 + i as u16 / 2;
                assert!(y < split);
                assert_eq!(hit(x, y, w, h, &app, 0), Some((2, i)));
                let shown: String = (x..x + edge / 2 - 3)
                    .map(|col| terminal.backend().buffer()[(col, y)].symbol())
                    .collect();
                assert!(
                    shown
                        .replace(' ', "")
                        .contains(if i == 0 { "ALL" } else { cat }),
                    "{cat}: {shown}"
                );
            }
        }
    }
    #[test]
    fn windows_pdf_opener_keeps_page_and_quotes_paths() {
        // A non-ASCII folder name must survive quoting. gate:allow
        let script = windows_source_script(r"\\wsl.localhost\Ubuntu\한글 자료\it's.pdf", 74); // gate:allow
        assert!(script.contains("#page=74"));
        assert!(script.contains("it''s.pdf"));
        assert!(script.contains("AbsoluteUri"));
        assert!(script.contains("exit 10"));
        assert!(!windows_source_script(r"C:\source.txt", 0).contains("msedge"));
    }

    #[test]
    fn no_document_is_a_facility_and_place_queries_are_plain_text() {
        let docs = load_fixture_docs();
        assert!(docs.iter().all(|d| !d.id.starts_with("shelter:")));
        assert!(!CATS.iter().any(|c| c.to_lowercase().contains("facilit")));
        // The Korea edition sorted shelters by distance from `@place`; here it is only text.
        assert!(search(&docs, "@Gangnam station", "All").is_empty());
        assert_eq!(search(&docs, "rolling boil", "All").len(), 1);
    }

    #[test]
    fn non_english_search_input_is_accepted_and_finds_nothing() {
        let docs = load_fixture_docs();
        let korean = "\u{bb3c} \u{b053}\u{c774}\u{ae30}"; // "boiling water" in Hangul
        for q in [korean, "ماء مغلي", "水を沸かす", "पानी उबालना"] {
            assert!(search(&docs, q, "All").is_empty(), "{q}");
            assert!(str_width(q) >= 2, "{q}");
            // The search line is drawn with the query in it and must not panic.
            let mut app = App {
                query: q.into(),
                draft: q.into(),
                editing: true,
                ..Default::default()
            };
            let mut t = Terminal::new(TestBackend::new(90, 24)).unwrap();
            t.draw(|f| draw(f, &mut app, &docs, &[], &Ai::default(), false))
                .unwrap();
            let text: String = t
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(text.contains("No matches."), "{q}");
        }
        assert_eq!(search(&docs, "BOIL", "All").len(), 1);
    }

    #[test]
    fn status_view_always_shows_the_fixed_notice_and_the_licences_button() {
        let docs = load_fixture_docs();
        let engine =
            ai_runtime::Controller::new(PathBuf::from("/missing-sos-assets"), ai_corpus(&docs));
        // A long install path wraps the Location line; nothing below it may fall off.
        let long = env::temp_dir().join(format!(
            "gsak-status-{}/a-rather-long-folder-name-for-the-kit/GlobalSOSAtlasKit/data/content-library",
            std::process::id()
        ));
        fs::create_dir_all(&long).unwrap();
        fs::write(long.join("approved.json"), "[]").unwrap();
        for root in [fixture_root(), long.clone()] {
            for (w, h) in [(90, 24), (120, 30), (160, 50)] {
                let mut app = App {
                    view: 2,
                    status: status_sections(&root, &docs, &engine, &Default::default()),
                    ..Default::default()
                };
                let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                t.draw(|f| draw(f, &mut app, &docs, &[], &Ai::default(), false))
                    .unwrap();
                let text: String = t
                    .backend()
                    .buffer()
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect();
                let rows: Vec<String> = text
                    .chars()
                    .collect::<Vec<_>>()
                    .chunks(w as usize)
                    .map(|r| r.iter().collect::<String>().trim_end().to_string())
                    .collect();
                let at = format!("{w}x{h} {}\n{}", root.display(), rows.join("\n"));
                assert!(
                    text.contains(
                        "This is not a rescue service. If official guidance is available, follow it first."
                    ),
                    "{at}"
                );
                assert!(text.contains("[l Open licenses folder]"), "{at}");
                // The attribution may wrap in a narrow column.
                assert!(
                    text.contains("Map data © OpenStreetMap and Organic"),
                    "{at}"
                );
                assert!(text.contains("https://organicmaps.app"), "{at}");
                assert!(text.contains("https://openstreetmap.org/copyright"), "{at}");
                assert!(
                    !text.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)),
                    "{at}"
                );
            }
        }
        fs::remove_dir_all(long.ancestors().nth(4).unwrap()).unwrap();
    }

    #[test]
    fn the_header_ai_label_is_not_cut_off() {
        let docs = load_fixture_docs();
        for (w, h) in [(90, 24), (120, 30), (160, 50)] {
            for (phase, tail) in [
                ("UNAVAILABLE", "[p: why]"),
                ("OFF", "[p: AI ON]"),
                ("CONFIRM_MEMORY", "[Enter/Esc]"),
                ("INSTALLING", "[p: cancel]"),
                ("ANSWERING", "[p: AI OFF]"),
            ] {
                let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                let ai = Ai {
                    phase: phase.into(),
                    ..Ai::default()
                };
                t.draw(|f| draw(f, &mut App::default(), &docs, &[], &ai, false))
                    .unwrap();
                let top: String = (0..w)
                    .map(|x| t.backend().buffer()[(x, 0)].symbol())
                    .collect();
                assert!(top.contains(tail), "{w}x{h} {phase}: {top}");
            }
        }
    }

    #[test]
    fn wrap_breaks_between_words_and_only_splits_what_cannot_fit() {
        let text = "Only public material that may be redistributed, translated and edited";
        let lines = wrap(text, 20);
        assert_eq!(
            lines,
            [
                "Only public material",
                "that may be",
                "redistributed,",
                "translated and",
                "edited"
            ]
        );
        assert!(lines.iter().all(|l| str_width(l) <= 20));
        // A token longer than the line (address, path) is still split by characters.
        assert_eq!(
            wrap("see https://example.invalid/a/long/path now", 12),
            ["see", "https://exam", "ple.invalid/", "a/long/path", "now"]
        );
        // Text without spaces (CJK) keeps filling the line; indentation and blank lines stay.
        assert_eq!(
            wrap("\u{6c34}\u{3092}\u{6cb8}\u{304b}\u{3059}", 4),
            ["\u{6c34}\u{3092}", "\u{6cb8}\u{304b}", "\u{3059}"]
        );
        assert_eq!(
            wrap("  - item one two\n\nnext", 10),
            ["  - item", "one two", "", "next"]
        );
    }

    fn kit_with_catalog(name: &str, files: &[(&str, &[u8])]) -> (PathBuf, PathBuf, PathBuf) {
        use sha2::Digest;
        let base = env::temp_dir().join(format!("gsak-mapui-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (data, down) = (base.join("GlobalSOSAtlasKit/data"), base.join("Downloads"));
        fs::create_dir_all(data.join("content-library/maps")).unwrap();
        fs::create_dir_all(&down).unwrap();
        let mut text = String::from("# version 261110\n");
        for (file, body) in files {
            text.push_str(&format!(
                "{file}\t{}\t{:x}\n",
                body.len(),
                Sha256::digest(body)
            ));
        }
        fs::write(data.join(map_files::CATALOG_FILE), text).unwrap();
        (base, data, down)
    }

    #[test]
    fn map_files_are_found_confirmed_and_installed() {
        let (base, data, down) = kit_with_catalog("flow", &[("Andorra.mwm", b"andorra")]);
        let maps_dir = data.join("content-library/maps");
        let mut a = App::default();
        assert_eq!(
            map_files_status(&data, &maps_dir),
            "World base map + 0 of 1 region files (edition 261110)"
        );
        assert_eq!(
            map_files_status(&base.join("nowhere"), &maps_dir),
            "World base map only"
        );
        // Nothing downloaded yet.
        map_files_prepare(&mut a, &data, &[down.clone()]);
        assert_eq!(a.notice, map_files::NONE_FOUND);
        assert!(a.map_install.is_none());
        fs::write(down.join("Andorra.mwm"), b"andorra").unwrap();
        map_files_prepare(&mut a, &data, &[down.clone()]);
        assert_eq!(
            a.notice,
            "Found 1 map file(s), 0.1 MB. Press Enter to install, Esc to cancel."
        );
        assert_eq!(a.map_install.as_ref().unwrap().len(), 1);
        assert!(!maps_dir.join("261110/Andorra.mwm").exists());
        map_files_install(&mut a, &data, &maps_dir, Some(1 << 20));
        assert_eq!(
            a.notice,
            "Installed 1 map file(s). Open [4 Maps] to see them."
        );
        assert!(a.map_install.is_none());
        assert_eq!(
            fs::read(maps_dir.join("261110/Andorra.mwm")).unwrap(),
            b"andorra"
        );
        assert_eq!(
            map_files_status(&data, &maps_dir),
            "World base map + 1 of 1 region files (edition 261110)"
        );
        // A damaged download is reported and nothing stays pending.
        fs::write(down.join("Andorra.mwm"), b"ando").unwrap();
        map_files_prepare(&mut a, &data, &[down.clone()]);
        map_files_install(&mut a, &data, &maps_dir, None);
        assert_eq!(
            a.notice,
            "Andorra.mwm is damaged or incomplete. Download it again."
        );
        assert!(a.map_install.is_none());
        // Without the list the kit says so instead of guessing.
        fs::remove_file(data.join(map_files::CATALOG_FILE)).unwrap();
        map_files_prepare(&mut a, &data, &[down]);
        assert!(a.notice.contains("map file list"), "{}", a.notice);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_maps_category_offers_map_file_install_at_every_size() {
        let docs = load_fixture_docs();
        let maps = CATS.iter().position(|c| *c == "Maps").unwrap();
        for (w, h) in [(90, 24), (120, 30), (160, 50)] {
            let mut app = App {
                cat: maps,
                ..Default::default()
            };
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| draw(f, &mut app, &docs, &[], &Ai::default(), false))
                .unwrap();
            let text: String = t
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(
                text.contains("[f] Install map files you downloaded"),
                "{w}x{h}"
            );
            assert!(text.contains("[4] Open the map"), "{w}x{h}");
            assert!(!text.contains("No documents yet."), "{w}x{h}");
        }
    }

    fn doc(title: &str, cat: &str, body: &str) -> Doc {
        Doc {
            id: title.to_lowercase().replace(' ', "-"),
            title: title.into(),
            categories: vec![cat.into()],
            file: String::new(),
            body: body.into(),
            display_body: body.into(),
            record: String::new(),
            source: String::new(),
            original_uri: String::new(),
            spread: 0,
            original_path: PathBuf::new(),
            kit_document: false,
        }
    }

    #[test]
    fn ai_corpus_marks_nhs_documents_as_kit_documents() {
        // Through the real loader: the licence comes from record.json.
        let root = project_root().join("dev/content-library");
        if !root.join("approved.json").exists() {
            return;
        }
        let (docs, _) = load(&root).unwrap();
        let corpus = ai_corpus(&docs);
        let marked = |id: &str| {
            corpus
                .iter()
                .find(|d| d["id"] == id)
                .map(|d| d["kit_document"].clone())
        };
        assert_eq!(marked("nhs-fever-children"), Some(serde_json::json!(true)));
        assert_eq!(marked("nema-stay-informed"), Some(serde_json::json!(false)));
    }

    #[test]
    fn search_ranks_title_and_more_matching_words_first() {
        let docs = vec![
            doc(
                "Burns",
                "Health",
                "Do not boil anything. Use cool water on the burn.",
            ),
            doc(
                "Diarrhoea",
                "Health",
                "Drink water. Water that is boiled is safe.",
            ),
            doc(
                "Boil water notice",
                "Water",
                "Bring water to a rolling boil for one minute.",
            ),
        ];
        assert_eq!(search(&docs, "boil water", "All")[0], 2);
        assert_eq!(search(&docs, "tsunami", "All"), Vec::<usize>::new());
    }

    #[test]
    fn search_matches_whole_words_and_word_starts_only() {
        let docs = vec![
            doc("Landslides", "Evacuation", "We determine the risk."),
            doc(
                "War zones",
                "Evacuation",
                "Land mines and unexploded ordnance.",
            ),
        ];
        assert_eq!(search(&docs, "land mine", "All")[0], 1);
        assert!(
            !search(&docs, "mine", "All").contains(&0),
            "determine is not mine"
        );
        assert!(search(&docs, "bleed", "All").is_empty());
        let docs = vec![doc("Bleeding", "Health", "Press on the bleeding wound.")];
        assert_eq!(search(&docs, "bleed", "All"), vec![0]);
        assert_eq!(search(&docs, "wounds", "All"), vec![0]);
        let docs = vec![doc("No-cook food", "Food", "Food you do not need to cook.")];
        assert_eq!(search(&docs, "cooking", "All"), vec![0]);
    }

    #[test]
    fn search_accepts_sentences_and_curly_apostrophes() {
        let docs = vec![
            doc("Hypothermia", "Health", "Keep warm."),
            doc(
                "Severe bleeding",
                "Health",
                "If the bleeding doesn\u{2019}t stop, press harder on the deep cut.",
            ),
        ];
        assert_eq!(
            search(
                &docs,
                "what do I do if a deep cut won't stop bleeding",
                "All"
            ),
            vec![1]
        );
        assert_eq!(search(&docs, "doesn't", "All"), vec![1]);
        // A query made only of common words still searches for them.
        assert_eq!(search(&docs, "the", "All"), vec![1]);
    }

    #[test]
    fn search_weighs_rare_words_above_common_ones() {
        let docs = vec![
            doc(
                "What to do in an emergency",
                "Evacuation",
                "In an emergency, stay calm. Keep some food.",
            ),
            doc(
                "Supplies you need",
                "Food",
                "Store food and water. Food that keeps. Tinned food. In an emergency.",
            ),
            doc(
                "Chemical emergency",
                "Evacuation",
                "Emergency services will tell you.",
            ),
        ];
        assert_eq!(search(&docs, "emergency food", "All")[0], 1);
    }

    #[test]
    fn every_document_is_searchable_in_its_categories() {
        let docs = load_fixture_docs();
        for (index, doc) in docs.iter().enumerate() {
            for category in std::iter::once("All").chain(doc.categories.iter().map(String::as_str))
            {
                assert!(search(&docs, &doc.title, category).contains(&index));
                let word = doc
                    .body
                    .split_whitespace()
                    .find(|w| w.chars().count() > 2)
                    .unwrap();
                assert!(search(&docs, word, category).contains(&index));
            }
        }
        assert!(search(&docs, "zzznotawordxyz", "All").is_empty());
    }

    #[test]
    fn render_every_document_at_supported_sizes() {
        let docs = load_fixture_docs();
        let rows = search(&docs, "", "All");
        for (w, h) in [(90, 24), (120, 30), (160, 50)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            for index in 0..docs.len() {
                for view in 0..3 {
                    for info in [false, true] {
                        let mut app = App {
                            opened: Some(index),
                            selected: index,
                            view,
                            info,
                            ..Default::default()
                        };
                        terminal
                            .draw(|f| draw(f, &mut app, &docs, &rows, &Ai::default(), false))
                            .unwrap();
                        let buffer = terminal.backend().buffer();
                        let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
                        assert!(text.contains("GLOBAL SOS ATLAS KIT"));
                    }
                }
            }
        }
    }
}
