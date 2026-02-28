use std::collections::HashSet;
use std::io::{self, Stdout};
use std::path::{Path, PathBuf};
use std::process::Command as ProcCommand;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Row, Table, TableState, Wrap};
use ratatui::{Frame, Terminal};

use crate::model::TrashItem;
use crate::store::{self, Store};
use crate::trash;

#[derive(Debug, Clone)]
enum Action {
    DeletePermanent,
    EmptyTrash,
}

#[derive(Debug, Clone, Copy)]
enum SortMode {
    NameAsc,
    NameDesc,
}

#[derive(Debug, Clone, Copy)]
struct UiTheme {
    header_bg: Color,
    header_fg: Color,
    text_fg: Color,
    accent: Color,
    border: Color,
    selected_bg: Color,
    selected_fg: Color,
    row_alt_bg: Option<Color>,
}

impl UiTheme {
    fn dracula() -> Self {
        Self {
            header_bg: Color::Rgb(98, 114, 164),
            header_fg: Color::Rgb(248, 248, 242),
            text_fg: Color::Rgb(248, 248, 242),
            accent: Color::Rgb(139, 233, 253),
            border: Color::Rgb(98, 114, 164),
            selected_bg: Color::Rgb(189, 147, 249),
            selected_fg: Color::Rgb(29, 32, 39),
            row_alt_bg: Some(Color::Rgb(35, 39, 51)),
        }
    }

    fn alucard() -> Self {
        Self {
            header_bg: Color::Rgb(100, 74, 201),
            header_fg: Color::White,
            text_fg: Color::Rgb(45, 51, 72),
            accent: Color::Rgb(15, 123, 158),
            border: Color::Rgb(139, 148, 190),
            selected_bg: Color::Rgb(124, 96, 224),
            selected_fg: Color::White,
            row_alt_bg: Some(Color::Rgb(239, 238, 255)),
        }
    }
}

fn detect_dark_mode() -> bool {
    if let Ok(mode) = std::env::var("ZSH_THEME_MODE") {
        let mode = mode.trim().to_ascii_lowercase();
        if mode == "dark" {
            return true;
        }
        if mode == "light" {
            return false;
        }
    }
    ProcCommand::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn resolve_theme() -> UiTheme {
    let mode = std::env::var("CORBEILLE_THEME")
        .unwrap_or_else(|_| "auto".to_string())
        .to_lowercase();
    match mode.as_str() {
        "dark" | "dracula" => UiTheme::dracula(),
        "light" | "alucard" => UiTheme::alucard(),
        _ => {
            if detect_dark_mode() {
                UiTheme::dracula()
            } else {
                UiTheme::alucard()
            }
        }
    }
}

#[derive(Debug, Clone)]
enum DialogKind {
    Confirm(Action),
    Info,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuOp {
    DeletePermanent,
    EmptyTrash,
    Quit,
    SortAsc,
    SortDesc,
    ToggleManagedOnly,
    Refresh,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuGroup {
    Actions,
    Tri,
    Filtre,
    Fermer,
}

#[derive(Debug, Clone)]
struct FooterButton {
    row: u16,
    start: u16,
    end: u16,
    op: MenuOp,
}

#[derive(Debug, Clone, Copy)]
enum DialogButtonAction {
    Confirm,
    Cancel,
    Close,
}

#[derive(Debug, Clone)]
struct DialogButton {
    row: u16,
    start: u16,
    end: u16,
    action: DialogButtonAction,
}

#[derive(Debug, Clone)]
struct Dialog {
    title: String,
    message: String,
    kind: DialogKind,
}

struct App {
    all_items: Vec<TrashItem>,
    items: Vec<TrashItem>,
    selected: usize,
    show_details: bool,
    show_menu: bool,
    dialog: Option<Dialog>,
    status: String,
    sort_mode: SortMode,
    filter_managed_only: bool,
    table_area: Rect,
    pending_action: Option<Action>,
    busy: bool,
    spinner_tick: usize,
    theme: UiTheme,
    menu_anchor: Option<(u16, u16)>,
    menu_area: Rect,
    menu_hover_group: MenuGroup,
    submenu_group: Option<MenuGroup>,
    submenu_area: Rect,
    submenu_hover: Option<MenuOp>,
    action_area: Rect,
    action_buttons: Vec<FooterButton>,
    footer_area: Rect,
    footer_buttons: Vec<FooterButton>,
    quit_requested: bool,
    marked_paths: HashSet<PathBuf>,
    dialog_area: Rect,
    dialog_buttons: Vec<DialogButton>,
    dialog_focus: DialogButtonAction,
}

impl App {
    fn new(items: Vec<TrashItem>, theme: UiTheme) -> Self {
        let mut app = Self {
            all_items: items.clone(),
            items,
            selected: 0,
            show_details: true,
            show_menu: false,
            dialog: None,
            status: String::new(),
            sort_mode: SortMode::NameAsc,
            filter_managed_only: false,
            table_area: Rect::default(),
            pending_action: None,
            busy: false,
            spinner_tick: 0,
            theme,
            menu_anchor: None,
            menu_area: Rect::default(),
            menu_hover_group: MenuGroup::Actions,
            submenu_group: Some(MenuGroup::Actions),
            submenu_area: Rect::default(),
            submenu_hover: Some(MenuOp::Refresh),
            action_area: Rect::default(),
            action_buttons: Vec::new(),
            footer_area: Rect::default(),
            footer_buttons: Vec::new(),
            quit_requested: false,
            marked_paths: HashSet::new(),
            dialog_area: Rect::default(),
            dialog_buttons: Vec::new(),
            dialog_focus: DialogButtonAction::Confirm,
        };
        app.apply_view(None);
        app
    }

    fn refresh(&mut self, store: &Store) -> Result<()> {
        let selected_path = self.selected_item().map(|it| it.trash_path.clone());
        self.all_items = trash::list_items(store)?;
        self.apply_view(selected_path);
        Ok(())
    }

    fn apply_view(&mut self, selected_path: Option<PathBuf>) {
        let mut items = self.all_items.clone();
        match self.sort_mode {
            SortMode::NameAsc => {
                items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            }
            SortMode::NameDesc => {
                items.sort_by(|a, b| b.name.to_lowercase().cmp(&a.name.to_lowercase()));
            }
        }
        if self.filter_managed_only {
            items.retain(|it| it.managed);
        }
        for (i, item) in items.iter_mut().enumerate() {
            item.id = i + 1;
        }
        self.items = items;
        self.selected = match selected_path {
            Some(path) => self
                .items
                .iter()
                .position(|it| it.trash_path == path)
                .unwrap_or(0),
            None => 0,
        };
        if !self.items.is_empty() && self.selected >= self.items.len() {
            self.selected = self.items.len() - 1;
        }
        self.marked_paths
            .retain(|path| self.items.iter().any(|it| &it.trash_path == path));
    }

    fn set_sort_mode(&mut self, mode: SortMode) {
        let selected_path = self.selected_item().map(|it| it.trash_path.clone());
        self.sort_mode = mode;
        self.apply_view(selected_path);
        self.status = match self.sort_mode {
            SortMode::NameAsc => "Tri actif: nom A->Z".to_string(),
            SortMode::NameDesc => "Tri actif: nom Z->A".to_string(),
        };
    }

    fn toggle_managed_filter(&mut self) {
        let selected_path = self.selected_item().map(|it| it.trash_path.clone());
        self.filter_managed_only = !self.filter_managed_only;
        self.apply_view(selected_path);
        self.status = if self.filter_managed_only {
            "Filtre actif: elements geres uniquement.".to_string()
        } else {
            "Filtre desactive: tous les elements.".to_string()
        };
    }

    fn row_index_at(&self, x: u16, y: u16) -> Option<usize> {
        let area = self.table_area;
        if self.items.is_empty() || area.height < 4 || x <= area.x || x >= area.x + area.width - 1 {
            return None;
        }
        let row_start = area.y.saturating_add(2);
        let row_end = area.y + area.height - 1;
        if y < row_start || y >= row_end {
            return None;
        }
        let idx = (y - row_start) as usize;
        if idx < self.items.len() {
            Some(idx)
        } else {
            None
        }
    }

    fn is_select_column(&self, x: u16) -> bool {
        let area = self.table_area;
        if area.width < 8 || x <= area.x || x >= area.x + area.width - 1 {
            return false;
        }
        let start = area.x.saturating_add(1);
        let end = start.saturating_add(5);
        x >= start && x < end
    }

    fn select_row_at(&mut self, x: u16, y: u16) -> bool {
        if let Some(idx) = self.row_index_at(x, y) {
            self.selected = idx;
            true
        } else {
            false
        }
    }

    fn toggle_mark_current(&mut self) -> bool {
        let Some(item) = self.selected_item() else {
            return false;
        };
        let path = item.trash_path.clone();
        if self.marked_paths.contains(&path) {
            self.marked_paths.remove(&path);
            false
        } else {
            self.marked_paths.insert(path);
            true
        }
    }

    fn toggle_mark_at(&mut self, x: u16, y: u16) -> bool {
        let Some(idx) = self.row_index_at(x, y) else {
            return false;
        };
        self.selected = idx;
        let path = self.items[idx].trash_path.clone();
        if self.marked_paths.contains(&path) {
            self.marked_paths.remove(&path);
        } else {
            self.marked_paths.insert(path);
        }
        true
    }

    fn selected_item(&self) -> Option<&TrashItem> {
        self.items.get(self.selected)
    }

    fn move_up(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.selected = self.selected.saturating_sub(1);
    }

    fn move_down(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.selected = (self.selected + 1).min(self.items.len() - 1);
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        self.dialog_focus = match dialog.kind {
            DialogKind::Confirm(_) => DialogButtonAction::Confirm,
            DialogKind::Info | DialogKind::Error => DialogButtonAction::Close,
        };
        self.dialog = Some(dialog);
    }

    fn start_empty_trash(&mut self) {
        self.open_dialog(Dialog {
            title: "Purge corbeille".to_string(),
            message: "Vider toute la corbeille maintenant ?".to_string(),
            kind: DialogKind::Confirm(Action::EmptyTrash),
        });
    }

    fn start_delete_permanent(&mut self) {
        if !self.marked_paths.is_empty() {
            self.open_dialog(Dialog {
                title: "Suppression definitive".to_string(),
                message: format!(
                    "Supprimer definitivement {} document(s) marque(s) de la corbeille ?",
                    self.marked_paths.len()
                ),
                kind: DialogKind::Confirm(Action::DeletePermanent),
            });
            return;
        }

        let Some(item) = self.selected_item() else {
            self.status = "Corbeille vide.".to_string();
            return;
        };
        self.open_dialog(Dialog {
            title: "Suppression definitive".to_string(),
            message: format!("Supprimer definitivement '{}' de la corbeille ?", item.name),
            kind: DialogKind::Confirm(Action::DeletePermanent),
        });
    }

    fn apply_action(&mut self, action: Action, store: &mut Store, store_path: &Path) -> Result<()> {
        match action {
            Action::DeletePermanent => {
                let targets: Vec<PathBuf> = if self.marked_paths.is_empty() {
                    self.selected_item()
                        .map(|item| vec![item.trash_path.clone()])
                        .unwrap_or_default()
                } else {
                    self.marked_paths.iter().cloned().collect()
                };
                if targets.is_empty() {
                    self.status = "Aucun document a supprimer.".to_string();
                    return Ok(());
                }

                let (deleted, skipped, warnings) = trash::delete_selected(&targets, store)?;
                self.marked_paths.clear();
                store.save(store_path)?;
                self.refresh(store)?;
                self.status = format!(
                    "Suppression definitive: {} supprime(s), {} ignore(s).",
                    deleted, skipped
                );
                if !warnings.is_empty() {
                    self.open_dialog(Dialog {
                        title: "Suppression definitive".to_string(),
                        message: warnings.join("\n"),
                        kind: DialogKind::Info,
                    });
                }
            }
            Action::EmptyTrash => {
                trash::empty_trash(store)?;
                store.save(store_path)?;
                self.refresh(store)?;
                self.status = "Corbeille videe.".to_string();
            }
        }
        Ok(())
    }

    fn queue_action(&mut self, action: Action) {
        self.pending_action = Some(action);
        self.busy = true;
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
        self.status = "Operation en cours...".to_string();
    }

    fn spinner_char(&self) -> char {
        const FRAMES: [char; 4] = ['|', '/', '-', '\\'];
        FRAMES[self.spinner_tick % FRAMES.len()]
    }

    fn open_context_menu(&mut self, at: Option<(u16, u16)>) {
        self.menu_anchor = at.or_else(|| {
            if self.table_area.height < 4 {
                return None;
            }
            let y = self
                .table_area
                .y
                .saturating_add(2)
                .saturating_add(self.selected as u16);
            Some((self.table_area.x.saturating_add(4), y))
        });
        self.show_menu = true;
        self.menu_hover_group = MenuGroup::Actions;
        self.submenu_group = Some(MenuGroup::Actions);
        self.submenu_hover = submenu_items(MenuGroup::Actions).first().map(|(_, op)| *op);
    }
}

struct Tui {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl Tui {
    fn new() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok(Self { terminal })
    }

    fn draw(&mut self, app: &mut App) -> Result<()> {
        self.terminal.draw(|f| render(f, app))?;
        Ok(())
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            self.terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        );
        let _ = self.terminal.show_cursor();
    }
}

fn render(frame: &mut Frame<'_>, app: &mut App) {
    let actions_height = 3u16;
    let footer_height = 4u16;
    let details_height = if app.show_details { 7 } else { 0 };
    let reserved = actions_height
        .saturating_add(details_height)
        .saturating_add(footer_height);
    let remaining = frame.area().height.saturating_sub(reserved);
    let desired_table_height = if app.items.is_empty() {
        6
    } else {
        (app.items.len() as u16).saturating_add(3).max(6)
    };
    let table_height = desired_table_height.min(remaining.max(3));

    let mut constraints = vec![
        Constraint::Length(table_height),
        Constraint::Length(actions_height),
    ];
    if app.show_details {
        constraints.push(Constraint::Length(details_height));
    }
    constraints.push(Constraint::Length(footer_height));
    constraints.push(Constraint::Min(0));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(frame.area());

    let rows: Vec<Row<'_>> = app
        .items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let origin = item
                .original_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "-".to_string());
            let base = if idx % 2 == 0 {
                Style::default().fg(app.theme.text_fg)
            } else {
                match app.theme.row_alt_bg {
                    Some(color) => Style::default().bg(color).fg(app.theme.text_fg),
                    None => Style::default().fg(app.theme.text_fg),
                }
            };
            Row::new(vec![
                if app.marked_paths.contains(&item.trash_path) {
                    "[x]".to_string()
                } else {
                    "[ ]".to_string()
                },
                item.id.to_string(),
                item.name.clone(),
                if item.managed {
                    "oui".to_string()
                } else {
                    "non".to_string()
                },
                origin,
            ])
            .style(base)
        })
        .collect();

    app.table_area = chunks[0];
    if app.items.is_empty() {
        let empty =
            Paragraph::new("Corbeille vide.\nSupprime un fichier avec `corbeille delete ...`.")
                .style(Style::default().fg(app.theme.text_fg))
                .alignment(Alignment::Center)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(app.theme.border))
                        .title(format!("Corbeille ({})", app.items.len())),
                );
        frame.render_widget(empty, chunks[0]);
    } else {
        let table = Table::new(
            rows,
            [
                Constraint::Length(5),
                Constraint::Length(4),
                Constraint::Percentage(24),
                Constraint::Length(8),
                Constraint::Percentage(64),
            ],
        )
        .header(
            Row::new(vec!["SEL", "ID", "NOM", "GERE", "ORIGINE"]).style(
                Style::default()
                    .bg(app.theme.header_bg)
                    .fg(app.theme.header_fg)
                    .add_modifier(Modifier::BOLD),
            ),
        )
        .row_highlight_style(
            Style::default()
                .bg(app.theme.selected_bg)
                .fg(app.theme.selected_fg)
                .add_modifier(Modifier::BOLD),
        )
        .column_spacing(1)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.border))
                .title(format!("Corbeille ({})", app.items.len())),
        );

        let mut table_state = TableState::default();
        table_state.select(Some(app.selected));
        frame.render_stateful_widget(table, chunks[0], &mut table_state);
    }

    let (action_line, action_buttons) = action_bar_content(app.theme, chunks[1].width);
    app.action_area = chunks[1];
    app.action_buttons = action_buttons;
    let actions = Paragraph::new(vec![action_line])
        .style(Style::default().fg(app.theme.text_fg))
        .block(
            Block::default()
                .title("Actions")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.border)),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(actions, chunks[1]);

    let mut footer_idx = 2;
    if app.show_details {
        let detail_lines = if let Some(item) = app.selected_item() {
            let origin = item
                .original_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "origine inconnue".to_string());
            let date = item
                .deleted_at
                .as_ref()
                .map(|d| d.to_rfc3339())
                .unwrap_or_else(|| "inconnue".to_string());
            vec![
                Line::from(format!("Nom: {}", item.name)),
                Line::from(format!("Corbeille: {}", item.trash_path.display())),
                Line::from(format!("Origine: {origin}")),
                Line::from(format!(
                    "Indexe: {} | Supprime le: {date}",
                    if item.managed { "oui" } else { "non" }
                )),
            ]
        } else {
            vec![Line::from("Corbeille vide.")]
        };
        let details = Paragraph::new(detail_lines)
            .style(Style::default().fg(app.theme.text_fg))
            .block(
                Block::default()
                    .title("Details")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(app.theme.border)),
            )
            .wrap(Wrap { trim: false });
        frame.render_widget(details, chunks[2]);
        footer_idx = 3;
    }

    let (footer_lines, footer_buttons) = footer_content(
        app.theme,
        chunks[footer_idx].width,
        app.busy,
        app.spinner_char(),
        &app.status,
    );
    app.footer_area = chunks[footer_idx];
    app.footer_buttons = footer_buttons;
    let footer = Paragraph::new(footer_lines)
        .style(Style::default().fg(app.theme.text_fg))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.border))
                .title("Raccourcis"),
        )
        .wrap(Wrap { trim: false });
    frame.render_widget(footer, chunks[footer_idx]);

    if app.show_menu {
        let area = contextual_menu_rect(frame.area(), app.menu_anchor, 22, 7);
        app.menu_area = area;
        frame.render_widget(Clear, area);
        let menu = Paragraph::new(menu_group_lines(app.theme, app.menu_hover_group))
            .style(Style::default().fg(app.theme.text_fg))
            .block(
                Block::default()
                    .title("Menu contextuel")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(app.theme.border)),
            )
            .wrap(Wrap { trim: true });
        frame.render_widget(menu, area);

        if let Some(group) = app.submenu_group {
            if !matches!(group, MenuGroup::Fermer) {
                let submenu_lines = submenu_lines(app.theme, group, app.submenu_hover);
                let sub_h =
                    (submenu_lines.len() as u16 + 2).min(frame.area().height.saturating_sub(2));
                let sub_w = submenu_max_width(&submenu_lines)
                    .saturating_add(2)
                    .min(frame.area().width.saturating_sub(2));
                let sub_x = (area.x + area.width + 1)
                    .min(frame.area().x + frame.area().width.saturating_sub(sub_w + 1));
                let sub_y = area
                    .y
                    .min(frame.area().y + frame.area().height.saturating_sub(sub_h + 1));
                let sub_area = Rect::new(sub_x, sub_y, sub_w.max(18), sub_h.max(4));
                app.submenu_area = sub_area;
                frame.render_widget(Clear, sub_area);
                let sub = Paragraph::new(submenu_lines)
                    .style(Style::default().fg(app.theme.text_fg))
                    .block(
                        Block::default()
                            .title(submenu_title(group))
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(app.theme.border)),
                    )
                    .wrap(Wrap { trim: true });
                frame.render_widget(sub, sub_area);
            }
        }
    }

    if let Some(dialog) = &app.dialog {
        let confirm = matches!(dialog.kind, DialogKind::Confirm(_));
        let message_lines: Vec<String> = if dialog.message.is_empty() {
            vec![String::new()]
        } else {
            dialog.message.lines().map(|s| s.to_string()).collect()
        };
        let confirm_label = "[ Confirmer ]";
        let cancel_label = "[ Annuler ]";
        let ok_label = "[ OK ]";
        let buttons_width = if confirm {
            (confirm_label.chars().count() + 3 + cancel_label.chars().count()) as u16
        } else {
            ok_label.chars().count() as u16
        };
        let message_width = message_lines
            .iter()
            .map(|line| line.chars().count() as u16)
            .max()
            .unwrap_or(0);
        let inner_w = message_width.max(buttons_width).max(34);
        let area_w = inner_w
            .saturating_add(2)
            .min(frame.area().width.saturating_sub(2))
            .max(30);
        let area_h = (message_lines.len() as u16)
            .saturating_add(4)
            .min(frame.area().height.saturating_sub(2))
            .max(6);
        let area = centered_rect_size(area_w, area_h, frame.area());
        frame.render_widget(Clear, area);

        let inner_width = area.width.saturating_sub(2);
        let mut lines: Vec<Line<'static>> = message_lines
            .iter()
            .map(|line| Line::from(line.clone()))
            .collect();
        lines.push(Line::from(""));

        let mut dialog_buttons = Vec::new();
        let button_row = lines.len() as u16;
        if confirm {
            let combo = format!("{confirm_label}   {cancel_label}");
            let combo_w = combo.chars().count() as u16;
            let pad = inner_width.saturating_sub(combo_w) / 2;
            let mut spans = Vec::new();
            if pad > 0 {
                spans.push(Span::raw(" ".repeat(pad as usize)));
            }
            let c_start = pad;
            let c_end = c_start.saturating_add(confirm_label.chars().count() as u16);
            let confirm_focused = matches!(app.dialog_focus, DialogButtonAction::Confirm);
            spans.push(Span::styled(
                confirm_label.to_string(),
                confirm_button_style(confirm_focused),
            ));
            spans.push(Span::raw("   "));
            let a_start = c_end.saturating_add(3);
            let a_end = a_start.saturating_add(cancel_label.chars().count() as u16);
            let cancel_focused = matches!(app.dialog_focus, DialogButtonAction::Cancel);
            spans.push(Span::styled(
                cancel_label.to_string(),
                cancel_button_style(cancel_focused),
            ));
            dialog_buttons.push(DialogButton {
                row: button_row,
                start: c_start,
                end: c_end,
                action: DialogButtonAction::Confirm,
            });
            dialog_buttons.push(DialogButton {
                row: button_row,
                start: a_start,
                end: a_end,
                action: DialogButtonAction::Cancel,
            });
            lines.push(Line::from(spans));
        } else {
            let ok_w = ok_label.chars().count() as u16;
            let pad = inner_width.saturating_sub(ok_w) / 2;
            let mut spans = Vec::new();
            if pad > 0 {
                spans.push(Span::raw(" ".repeat(pad as usize)));
            }
            let o_start = pad;
            let o_end = o_start.saturating_add(ok_w);
            let ok_focused = matches!(app.dialog_focus, DialogButtonAction::Close);
            spans.push(Span::styled(
                ok_label.to_string(),
                info_button_style(ok_focused),
            ));
            dialog_buttons.push(DialogButton {
                row: button_row,
                start: o_start,
                end: o_end,
                action: DialogButtonAction::Close,
            });
            lines.push(Line::from(spans));
        }

        app.dialog_area = area;
        app.dialog_buttons = dialog_buttons;
        let popup = Paragraph::new(lines)
            .block(
                Block::default()
                    .title(dialog.title.clone())
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(app.theme.border)),
            )
            .wrap(Wrap { trim: false });
        frame.render_widget(popup, area);
    } else {
        app.dialog_area = Rect::default();
        app.dialog_buttons.clear();
    }
}

fn action_bar_content(theme: UiTheme, width: u16) -> (Line<'static>, Vec<FooterButton>) {
    let accent_sep = Style::default().fg(theme.border);
    let defs = [
        ("Rafraichir", MenuOp::Refresh),
        ("Suppr def doc(s)", MenuOp::DeletePermanent),
        ("Tout vider", MenuOp::EmptyTrash),
    ];

    let mut button_len = 0u16;
    let mut spans = Vec::new();
    let mut raw_buttons = Vec::new();
    for (idx, (label, op)) in defs.iter().enumerate() {
        if idx == 1 {
            spans.push(Span::styled("  |  ", accent_sep));
            button_len = button_len.saturating_add(5);
        } else if idx > 0 {
            spans.push(Span::raw(" "));
            button_len = button_len.saturating_add(1);
        }
        let txt = format!("[ {label} ]");
        let len = txt.chars().count() as u16;
        raw_buttons.push((button_len, button_len.saturating_add(len), *op));
        spans.push(Span::styled(txt, button_style_for(theme, *op)));
        button_len = button_len.saturating_add(len);
    }

    let inner_w = width.saturating_sub(2);
    let pad = inner_w.saturating_sub(button_len) / 2;
    let mut line_spans = Vec::new();
    if pad > 0 {
        line_spans.push(Span::raw(" ".repeat(pad as usize)));
    }
    line_spans.extend(spans);
    let buttons = raw_buttons
        .into_iter()
        .map(|(start, end, op)| FooterButton {
            row: 0,
            start: start.saturating_add(pad),
            end: end.saturating_add(pad),
            op,
        })
        .collect();
    (Line::from(line_spans), buttons)
}

fn footer_content(
    theme: UiTheme,
    width: u16,
    busy: bool,
    spinner: char,
    status: &str,
) -> (Vec<Line<'static>>, Vec<FooterButton>) {
    let key_style = Style::default()
        .fg(theme.accent)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default().fg(theme.text_fg);
    let sep_style = Style::default().fg(theme.border);
    let shortcuts_text = if width < 142 {
        "[m] Menu | [clic droit] Contextuel | [Enter] Details | [Espace] Marquer | [r/R] Rafraichir | [d] Suppr def | [v] Tout vider"
    } else {
        "[m] Menu | [clic droit] Contextuel | [Enter] Details | [Espace] Marquer | [Shift/Ctrl+clic] Multi | [r/R] Rafraichir | [d] Suppr def | [v] Tout vider"
    };
    let quit_label = "[ ⏻ Quitter ]";
    let quit_len = quit_label.chars().count() as u16;
    let inner_w = width.saturating_sub(2);
    let max_left = inner_w.saturating_sub(quit_len.saturating_add(1));
    let left = truncate_to_width(shortcuts_text, max_left as usize);
    let left_len = left.chars().count() as u16;
    let pad = inner_w
        .saturating_sub(left_len.saturating_add(quit_len))
        .max(1);

    let mut lines = Vec::with_capacity(2);
    if busy && !status.trim().is_empty() {
        lines.push(Line::from(format!("{spinner} {status}")));
    } else {
        lines.push(Line::from(""));
    }
    let mut left_spans = colorize_shortcuts(&left, key_style, label_style, sep_style);
    left_spans.push(Span::raw(" ".repeat(pad as usize)));
    left_spans.push(Span::styled(quit_label.to_string(), quit_button_style()));
    lines.push(Line::from(left_spans));
    let buttons = vec![FooterButton {
        row: 1,
        start: left_len.saturating_add(pad),
        end: left_len.saturating_add(pad).saturating_add(quit_len),
        op: MenuOp::Quit,
    }];
    (lines, buttons)
}

fn button_style_for(theme: UiTheme, op: MenuOp) -> Style {
    match op {
        MenuOp::Refresh => Style::default()
            .fg(Color::Rgb(232, 250, 255))
            .bg(Color::Rgb(18, 120, 152))
            .add_modifier(Modifier::BOLD),
        MenuOp::DeletePermanent => Style::default()
            .fg(Color::Rgb(255, 242, 246))
            .bg(Color::Rgb(180, 119, 26))
            .add_modifier(Modifier::BOLD),
        MenuOp::EmptyTrash => Style::default()
            .fg(Color::Rgb(255, 242, 246))
            .bg(Color::Rgb(176, 35, 35))
            .add_modifier(Modifier::BOLD),
        MenuOp::Quit => Style::default()
            .fg(Color::Rgb(255, 242, 246))
            .bg(Color::Rgb(176, 35, 35))
            .add_modifier(Modifier::BOLD),
        _ => Style::default()
            .fg(theme.selected_fg)
            .bg(theme.selected_bg)
            .add_modifier(Modifier::BOLD),
    }
}

fn colorize_shortcuts(
    text: &str,
    key_style: Style,
    label_style: Style,
    sep_style: Style,
) -> Vec<Span<'static>> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        Label,
        Key,
    }

    let mut spans = Vec::new();
    let mut mode = Mode::Label;
    let mut buf = String::new();
    for ch in text.chars() {
        if ch == '[' {
            if !buf.is_empty() {
                spans.push(Span::styled(
                    std::mem::take(&mut buf),
                    if mode == Mode::Key {
                        key_style
                    } else {
                        label_style
                    },
                ));
            }
            mode = Mode::Key;
            buf.push(ch);
            continue;
        }
        if ch == ']' && mode == Mode::Key {
            buf.push(ch);
            spans.push(Span::styled(std::mem::take(&mut buf), key_style));
            mode = Mode::Label;
            continue;
        }
        if ch == '|' && mode == Mode::Label {
            if !buf.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut buf), label_style));
            }
            spans.push(Span::styled("|", sep_style));
            continue;
        }
        buf.push(ch);
    }
    if !buf.is_empty() {
        spans.push(Span::styled(
            buf,
            if mode == Mode::Key {
                key_style
            } else {
                label_style
            },
        ));
    }
    spans
}

fn quit_button_style() -> Style {
    Style::default()
        .fg(Color::Rgb(255, 242, 246))
        .bg(Color::Rgb(176, 35, 35))
        .add_modifier(Modifier::BOLD)
}

fn confirm_button_style(focused: bool) -> Style {
    let base = Style::default()
        .fg(Color::Rgb(236, 255, 242))
        .bg(Color::Rgb(30, 139, 72))
        .add_modifier(Modifier::BOLD);
    if focused {
        base.add_modifier(Modifier::UNDERLINED)
    } else {
        base
    }
}

fn cancel_button_style(focused: bool) -> Style {
    let base = Style::default()
        .fg(Color::Rgb(255, 242, 246))
        .bg(Color::Rgb(176, 35, 35))
        .add_modifier(Modifier::BOLD);
    if focused {
        base.add_modifier(Modifier::UNDERLINED)
    } else {
        base
    }
}

fn info_button_style(focused: bool) -> Style {
    let base = Style::default()
        .fg(Color::Rgb(236, 255, 242))
        .bg(Color::Rgb(75, 102, 200))
        .add_modifier(Modifier::BOLD);
    if focused {
        base.add_modifier(Modifier::UNDERLINED)
    } else {
        base
    }
}

fn truncate_to_width(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    if max_chars <= 1 {
        return String::new();
    }
    let mut out = String::new();
    let mut count = 0usize;
    for ch in input.chars() {
        if count + 1 >= max_chars {
            break;
        }
        out.push(ch);
        count += 1;
    }
    out.push('…');
    out
}

fn contextual_menu_rect(area: Rect, anchor: Option<(u16, u16)>, want_w: u16, want_h: u16) -> Rect {
    let menu_w = want_w.min(area.width.saturating_sub(2)).max(18);
    let menu_h = want_h.min(area.height.saturating_sub(2)).max(6);

    if let Some((ax, ay)) = anchor {
        let min_x = area.x.saturating_add(1);
        let min_y = area.y.saturating_add(1);
        let max_x = area
            .x
            .saturating_add(area.width.saturating_sub(menu_w).saturating_sub(1));
        let max_y = area
            .y
            .saturating_add(area.height.saturating_sub(menu_h).saturating_sub(1));
        let x = ax.saturating_sub(1).clamp(min_x, max_x.max(min_x));
        let y = ay.saturating_sub(1).clamp(min_y, max_y.max(min_y));
        return Rect::new(x, y, menu_w, menu_h);
    }

    centered_rect_size(
        area.width.saturating_mul(40) / 100,
        area.height.saturating_mul(30) / 100,
        area,
    )
}

fn centered_rect_size(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width.saturating_sub(2)).max(10);
    let h = height.min(area.height.saturating_sub(2)).max(5);
    let x = area.x + area.width.saturating_sub(w) / 2;
    let y = area.y + area.height.saturating_sub(h) / 2;
    Rect::new(x, y, w, h)
}

fn menu_group_lines(theme: UiTheme, hover: MenuGroup) -> Vec<Line<'static>> {
    let hovered = Style::default()
        .fg(theme.selected_fg)
        .bg(theme.selected_bg)
        .add_modifier(Modifier::BOLD);
    let normal = Style::default().fg(theme.text_fg);
    let line = |label: &'static str, group: MenuGroup| -> Line<'static> {
        if hover == group {
            Line::from(Span::styled(label, hovered))
        } else {
            Line::from(Span::styled(label, normal))
        }
    };
    vec![
        line("Actions  >", MenuGroup::Actions),
        line("Tri      >", MenuGroup::Tri),
        line("Filtre   >", MenuGroup::Filtre),
        line("Fermer", MenuGroup::Fermer),
    ]
}

fn submenu_items(group: MenuGroup) -> Vec<(&'static str, MenuOp)> {
    match group {
        MenuGroup::Actions => vec![
            ("Rafraichir l'inventaire", MenuOp::Refresh),
            (
                "Supprimer definitivement document(s)",
                MenuOp::DeletePermanent,
            ),
            ("Tout vider", MenuOp::EmptyTrash),
        ],
        MenuGroup::Tri => vec![
            ("Nom A->Z", MenuOp::SortAsc),
            ("Nom Z->A", MenuOp::SortDesc),
        ],
        MenuGroup::Filtre => vec![("Basculer: geres uniquement", MenuOp::ToggleManagedOnly)],
        MenuGroup::Fermer => vec![("Fermer", MenuOp::Close)],
    }
}

fn submenu_title(group: MenuGroup) -> &'static str {
    match group {
        MenuGroup::Actions => "Actions",
        MenuGroup::Tri => "Tri",
        MenuGroup::Filtre => "Filtre",
        MenuGroup::Fermer => "Fermer",
    }
}

fn submenu_lines(theme: UiTheme, group: MenuGroup, hover: Option<MenuOp>) -> Vec<Line<'static>> {
    let hovered = Style::default()
        .fg(theme.selected_fg)
        .bg(theme.selected_bg)
        .add_modifier(Modifier::BOLD);
    let normal = Style::default().fg(theme.text_fg);
    let mut lines = Vec::new();
    for (label, op) in submenu_items(group) {
        if hover == Some(op) {
            lines.push(Line::from(Span::styled(label, hovered)));
        } else {
            lines.push(Line::from(Span::styled(label, normal)));
        }
    }
    lines
}

fn submenu_max_width(lines: &[Line<'_>]) -> u16 {
    lines
        .iter()
        .map(|line| {
            line.spans
                .iter()
                .map(|span| span.content.chars().count() as u16)
                .sum::<u16>()
        })
        .max()
        .unwrap_or(16)
}

fn handle_dialog_key(app: &mut App, key: KeyEvent) -> Result<()> {
    let Some(dialog) = app.dialog.clone() else {
        return Ok(());
    };
    match dialog.kind {
        DialogKind::Confirm(action) => match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                app.dialog_focus = match app.dialog_focus {
                    DialogButtonAction::Confirm => DialogButtonAction::Cancel,
                    _ => DialogButtonAction::Confirm,
                };
            }
            KeyCode::Enter => match app.dialog_focus {
                DialogButtonAction::Confirm => {
                    app.dialog = None;
                    app.queue_action(action);
                }
                _ => {
                    app.dialog = None;
                    app.status = "Action annulee.".to_string();
                }
            },
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                app.dialog = None;
                app.queue_action(action);
            }
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                app.dialog = None;
                app.status = "Action annulee.".to_string();
            }
            _ => {}
        },
        DialogKind::Info | DialogKind::Error => match key.code {
            KeyCode::Enter | KeyCode::Esc => {
                app.dialog = None;
            }
            _ => {}
        },
    }
    Ok(())
}

fn apply_menu_op(app: &mut App, op: MenuOp, store: &Store) -> Result<()> {
    match op {
        MenuOp::DeletePermanent => app.start_delete_permanent(),
        MenuOp::EmptyTrash => app.start_empty_trash(),
        MenuOp::Quit => app.quit_requested = true,
        MenuOp::SortAsc => app.set_sort_mode(SortMode::NameAsc),
        MenuOp::SortDesc => app.set_sort_mode(SortMode::NameDesc),
        MenuOp::ToggleManagedOnly => app.toggle_managed_filter(),
        MenuOp::Refresh => {
            app.refresh(store)?;
            app.status = "Inventaire rafraichi.".to_string();
        }
        MenuOp::Close => {}
    }
    Ok(())
}

fn set_menu_group(app: &mut App, group: MenuGroup) {
    app.menu_hover_group = group;
    match group {
        MenuGroup::Fermer => {
            app.submenu_group = None;
            app.submenu_hover = None;
        }
        _ => {
            app.submenu_group = Some(group);
            app.submenu_hover = submenu_items(group).first().map(|(_, op)| *op);
        }
    }
}

fn menu_group_from_click(app: &App, x: u16, y: u16) -> Option<MenuGroup> {
    let area = app.menu_area;
    if x < area.x || x >= area.x + area.width || y < area.y || y >= area.y + area.height {
        return None;
    }
    let line = y.saturating_sub(area.y).saturating_sub(1);
    match line {
        0 => Some(MenuGroup::Actions),
        1 => Some(MenuGroup::Tri),
        2 => Some(MenuGroup::Filtre),
        3 => Some(MenuGroup::Fermer),
        _ => None,
    }
}

fn submenu_op_from_click(app: &App, x: u16, y: u16) -> Option<MenuOp> {
    let area = app.submenu_area;
    if x < area.x || x >= area.x + area.width || y < area.y || y >= area.y + area.height {
        return None;
    }
    let Some(group) = app.submenu_group else {
        return None;
    };
    let row = y.saturating_sub(area.y).saturating_sub(1) as usize;
    submenu_items(group).get(row).map(|(_, op)| *op)
}

fn action_op_from_click(app: &App, x: u16, y: u16) -> Option<MenuOp> {
    let area = app.action_area;
    if x <= area.x || x >= area.x + area.width - 1 || y <= area.y || y >= area.y + area.height - 1 {
        return None;
    }
    let local_y = y.saturating_sub(area.y).saturating_sub(1);
    let local_x = x.saturating_sub(area.x).saturating_sub(1);
    for btn in &app.action_buttons {
        if local_y == btn.row && local_x >= btn.start && local_x < btn.end {
            return Some(btn.op);
        }
    }
    None
}

fn footer_op_from_click(app: &App, x: u16, y: u16) -> Option<MenuOp> {
    let area = app.footer_area;
    if x <= area.x || x >= area.x + area.width - 1 || y <= area.y || y >= area.y + area.height - 1 {
        return None;
    }
    let local_y = y.saturating_sub(area.y).saturating_sub(1);
    let local_x = x.saturating_sub(area.x).saturating_sub(1);
    for btn in &app.footer_buttons {
        if local_y == btn.row && local_x >= btn.start && local_x < btn.end {
            return Some(btn.op);
        }
    }
    None
}

fn dialog_button_from_click(app: &App, x: u16, y: u16) -> Option<DialogButtonAction> {
    let area = app.dialog_area;
    if area.width == 0 || area.height == 0 {
        return None;
    }
    if x <= area.x || x >= area.x + area.width - 1 || y <= area.y || y >= area.y + area.height - 1 {
        return None;
    }
    let local_y = y.saturating_sub(area.y).saturating_sub(1);
    let local_x = x.saturating_sub(area.x).saturating_sub(1);
    for btn in &app.dialog_buttons {
        if local_y == btn.row && local_x >= btn.start && local_x < btn.end {
            return Some(btn.action);
        }
    }
    None
}

fn apply_dialog_button(app: &mut App, action: DialogButtonAction) {
    let Some(dialog) = app.dialog.clone() else {
        return;
    };
    app.dialog_focus = action;
    match action {
        DialogButtonAction::Confirm => {
            if let DialogKind::Confirm(op) = dialog.kind {
                app.dialog = None;
                app.queue_action(op);
            }
        }
        DialogButtonAction::Cancel => {
            app.dialog = None;
            app.status = "Action annulee.".to_string();
        }
        DialogButtonAction::Close => {
            app.dialog = None;
        }
    }
}

fn handle_menu_key(app: &mut App, key: KeyEvent, store: &Store) -> Result<()> {
    let order = [
        MenuGroup::Actions,
        MenuGroup::Tri,
        MenuGroup::Filtre,
        MenuGroup::Fermer,
    ];
    match key.code {
        KeyCode::Esc => {
            app.show_menu = false;
            app.menu_anchor = None;
            app.submenu_group = None;
            app.submenu_hover = None;
        }
        KeyCode::Up => {
            let idx = order
                .iter()
                .position(|g| *g == app.menu_hover_group)
                .unwrap_or(0);
            let next = if idx == 0 { order.len() - 1 } else { idx - 1 };
            set_menu_group(app, order[next]);
        }
        KeyCode::Down => {
            let idx = order
                .iter()
                .position(|g| *g == app.menu_hover_group)
                .unwrap_or(0);
            let next = (idx + 1) % order.len();
            set_menu_group(app, order[next]);
        }
        KeyCode::Right => set_menu_group(app, app.menu_hover_group),
        KeyCode::Left => {
            app.submenu_group = None;
            app.submenu_hover = None;
        }
        KeyCode::Char('1') | KeyCode::Char('r') | KeyCode::Char('R') => {
            app.show_menu = false;
            apply_menu_op(app, MenuOp::Refresh, store)?;
        }
        KeyCode::Char('2') | KeyCode::Char('d') | KeyCode::Char('D') => {
            app.show_menu = false;
            apply_menu_op(app, MenuOp::DeletePermanent, store)?;
        }
        KeyCode::Char('3') | KeyCode::Char('v') | KeyCode::Char('V') => {
            app.show_menu = false;
            apply_menu_op(app, MenuOp::EmptyTrash, store)?;
        }
        KeyCode::Char('t') => apply_menu_op(app, MenuOp::SortAsc, store)?,
        KeyCode::Char('T') => apply_menu_op(app, MenuOp::SortDesc, store)?,
        KeyCode::Char('f') | KeyCode::Char('F') => {
            apply_menu_op(app, MenuOp::ToggleManagedOnly, store)?
        }
        KeyCode::Enter => {
            if app.menu_hover_group == MenuGroup::Fermer {
                app.show_menu = false;
                app.menu_anchor = None;
                app.submenu_group = None;
                app.submenu_hover = None;
            } else {
                if app.submenu_hover.is_none() {
                    set_menu_group(app, app.menu_hover_group);
                }
                if let Some(op) = app.submenu_hover {
                    app.show_menu = false;
                    app.menu_anchor = None;
                    app.submenu_group = None;
                    app.submenu_hover = None;
                    if !matches!(op, MenuOp::Close) {
                        apply_menu_op(app, op, store)?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn run_pending_action(app: &mut App, store: &mut Store, store_path: &Path) {
    let Some(action) = app.pending_action.take() else {
        return;
    };
    if let Err(err) = app.apply_action(action, store, store_path) {
        app.open_dialog(Dialog {
            title: "Erreur".to_string(),
            message: err.to_string(),
            kind: DialogKind::Error,
        });
    }
    app.busy = false;
}

fn handle_main_key(app: &mut App, key: KeyEvent, store: &Store) -> bool {
    match key.code {
        KeyCode::Char('q') => return true,
        KeyCode::Up | KeyCode::Char('k') => app.move_up(),
        KeyCode::Down | KeyCode::Char('j') => app.move_down(),
        KeyCode::Char('g') => app.selected = 0,
        KeyCode::Char('G') => {
            if !app.items.is_empty() {
                app.selected = app.items.len() - 1;
            }
        }
        KeyCode::Enter => app.show_details = !app.show_details,
        KeyCode::Char(' ') => {
            let marked = app.toggle_mark_current();
            app.status = if marked {
                "Ligne marquee.".to_string()
            } else {
                "Marquage retire.".to_string()
            };
        }
        KeyCode::Char('m') | KeyCode::Char('M') => app.open_context_menu(None),
        KeyCode::Char('r') | KeyCode::Char('R') => {
            if app.refresh(store).is_ok() {
                app.status = "Inventaire rafraichi.".to_string();
            }
        }
        KeyCode::Char('d') | KeyCode::Char('D') => app.start_delete_permanent(),
        KeyCode::Char('v') | KeyCode::Char('V') => app.start_empty_trash(),
        _ => {}
    }
    false
}

fn handle_mouse(app: &mut App, mouse: MouseEvent, store: &Store) -> Result<()> {
    if app.dialog.is_some() {
        match mouse.kind {
            MouseEventKind::Moved => {
                if let Some(action) = dialog_button_from_click(app, mouse.column, mouse.row) {
                    app.dialog_focus = action;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(action) = dialog_button_from_click(app, mouse.column, mouse.row) {
                    apply_dialog_button(app, action);
                }
            }
            _ => {}
        }
        return Ok(());
    }

    match mouse.kind {
        MouseEventKind::ScrollUp => app.move_up(),
        MouseEventKind::ScrollDown => app.move_down(),
        MouseEventKind::Moved => {
            if app.show_menu {
                if let Some(group) = menu_group_from_click(app, mouse.column, mouse.row) {
                    set_menu_group(app, group);
                } else if let Some(op) = submenu_op_from_click(app, mouse.column, mouse.row) {
                    app.submenu_hover = Some(op);
                }
            } else {
                let _ = app.select_row_at(mouse.column, mouse.row);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if app.show_menu {
                if let Some(group) = menu_group_from_click(app, mouse.column, mouse.row) {
                    if group == MenuGroup::Fermer {
                        app.show_menu = false;
                        app.menu_anchor = None;
                        app.submenu_group = None;
                        app.submenu_hover = None;
                    } else {
                        set_menu_group(app, group);
                    }
                } else if let Some(op) = submenu_op_from_click(app, mouse.column, mouse.row) {
                    app.show_menu = false;
                    app.menu_anchor = None;
                    app.submenu_group = None;
                    app.submenu_hover = None;
                    if !matches!(op, MenuOp::Close) {
                        apply_menu_op(app, op, store)?;
                    }
                } else {
                    app.show_menu = false;
                    app.menu_anchor = None;
                    app.submenu_group = None;
                    app.submenu_hover = None;
                }
            } else if let Some(op) = action_op_from_click(app, mouse.column, mouse.row) {
                apply_menu_op(app, op, store)?;
            } else if let Some(op) = footer_op_from_click(app, mouse.column, mouse.row) {
                apply_menu_op(app, op, store)?;
            } else {
                if app.is_select_column(mouse.column) {
                    let _ = app.toggle_mark_at(mouse.column, mouse.row);
                } else if mouse
                    .modifiers
                    .intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL)
                {
                    let _ = app.toggle_mark_at(mouse.column, mouse.row);
                } else {
                    let _ = app.select_row_at(mouse.column, mouse.row);
                }
            }
        }
        MouseEventKind::Down(MouseButton::Middle) => {
            let _ = app.toggle_mark_at(mouse.column, mouse.row);
        }
        MouseEventKind::Down(MouseButton::Right) => {
            if app.select_row_at(mouse.column, mouse.row) {
                app.open_context_menu(Some((mouse.column, mouse.row)));
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn run_tui() -> Result<()> {
    let store_path = store::default_store_path()?;
    let mut store = Store::load(&store_path)?;
    let items = trash::list_items(&store)?;
    let mut app = App::new(items, resolve_theme());
    let mut tui = Tui::new()?;

    loop {
        if app.quit_requested {
            break;
        }
        if app.pending_action.is_some() {
            tui.draw(&mut app)?;
            run_pending_action(&mut app, &mut store, &store_path);
            continue;
        }
        tui.draw(&mut app)?;
        if !event::poll(Duration::from_millis(200))? {
            continue;
        }

        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if app.dialog.is_some() {
                    handle_dialog_key(&mut app, key)?;
                    continue;
                }
                if app.show_menu {
                    handle_menu_key(&mut app, key, &store)?;
                    continue;
                }

                if handle_main_key(&mut app, key, &store) {
                    break;
                }
            }
            Event::Mouse(mouse) => handle_mouse(&mut app, mouse, &store)?,
            Event::Resize(_, _) => {}
            Event::FocusGained | Event::FocusLost | Event::Paste(_) => {}
            Event::Key(_) => {}
        }
    }

    Ok(())
}
