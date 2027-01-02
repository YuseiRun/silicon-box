use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, Gauge, List, ListItem, ListState, Paragraph, Wrap,
    },
};

use crate::{
    app::{
        ACCOUNT_FIELDS, App, DEFAULT_EXTRACT_COMMAND, DEFAULT_KEYS, DiskVerdict, Editor,
        INITIAL_DISK, INITIAL_RAM, Job, NetMode, Step, SudoMode, UpdateState, UsbRuleAction,
        default_extract_dest, default_vm_dir, ssh_default_label,
    },
    generate, host,
    input::{Mode, TextInput},
    packages::{PackageCheck, Source},
    profiles, theme,
};

const SIDEBAR_WIDTH: u16 = 32;

fn dim() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

fn bold() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

fn accent() -> Style {
    Style::default().fg(theme::theme().accent)
}

fn heading(text: &str) -> Line<'static> {
    Line::from(Span::styled(
        text.to_string(),
        accent().add_modifier(Modifier::BOLD),
    ))
}

fn push_error(lines: &mut Vec<Line<'static>>, app: &App) {
    if let Some(err) = &app.error {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("  ! {err}"),
            Style::default().fg(theme::theme().error),
        )));
    }
}

fn mask(value: &str, shown: bool) -> String {
    if shown {
        value.to_string()
    } else {
        "*".repeat(value.chars().count())
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.eye_hits = [None, None];

    let area = frame.area();
    let outer = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(accent());
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    draw_banner(frame, app, area);

    let show_logo = inner.height >= 20 && inner.width >= 51;
    let rows = Layout::vertical([
        Constraint::Length(if show_logo { 6 } else { 0 }),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);

    if show_logo {
        draw_logo(frame, rows[0]);
    }

    let body = rows[1];
    match app.step {
        Step::Installing => draw_installing(frame, app, body),
        Step::Done => draw_done(frame, app, body),
        Step::Start => draw_start(frame, app, body),
        Step::List => draw_list(frame, app, body),
        Step::Settings => draw_settings(frame, app, body),
        Step::Updates => draw_updates(frame, app, body),
        Step::Themes => draw_themes(frame, app, body),
        Step::Defaults => draw_defaults(frame, app, body),
        Step::DefaultEdit => draw_default_edit(frame, app, body),
        Step::Profiles => draw_profiles(frame, app, body),
        Step::ProfileSelect => draw_profile_select(frame, app, body),
        Step::ProfileName => draw_profile_name(frame, app, body),
        Step::ProfileConflict => draw_profile_conflict(frame, app, body),
        Step::VmMenu => draw_vm_menu(frame, app, body),
        Step::UsbSudo => draw_usb_sudo(frame, app, body),
        Step::ExpandSize => draw_expand(frame, app, body),
        _ => {
            let cols = Layout::horizontal([Constraint::Min(30), Constraint::Length(SIDEBAR_WIDTH)])
                .split(body);
            match app.step {
                Step::DiskSize => draw_disk_size(frame, app, cols[0]),
                Step::RamSize => draw_ram(frame, app, cols[0]),
                Step::Network => draw_network(frame, app, cols[0]),
                Step::UsbAsk => draw_usb_ask(frame, app, cols[0]),
                Step::UsbSelect => draw_usb_select(frame, app, cols[0]),
                Step::Account => draw_account(frame, app, cols[0]),
                Step::SudoCommands => draw_sudo_commands(frame, app, cols[0]),
                Step::GitAsk => draw_git_ask(frame, app, cols[0]),
                Step::SshKey => draw_ssh_key(frame, app, cols[0]),
                Step::GuiAsk => draw_gui_ask(frame, app, cols[0]),
                Step::EditorAsk => draw_editor_ask(frame, app, cols[0]),
                Step::ToolSelect => draw_tool_select(frame, app, cols[0]),
                Step::ToolAdd => draw_tool_add(frame, app, cols[0]),
                Step::Packages => draw_packages(frame, app, cols[0]),
                Step::CacheAsk => draw_cache_ask(frame, app, cols[0]),
                Step::FileName => draw_filename(frame, app, cols[0]),
                Step::Nickname => draw_nickname(frame, app, cols[0]),
                Step::EditNickname => draw_edit_nickname(frame, app, cols[0]),
                Step::EditSudo => draw_edit_sudo(frame, app, cols[0]),
                Step::ConnectScript => draw_connect_script(frame, app, cols[0]),
                Step::Confirm => draw_confirm(frame, app, cols[0]),
                Step::DeleteVm => draw_delete_vm(frame, app, cols[0]),
                Step::ConfirmDelete => draw_confirm_delete(frame, app, cols[0]),
                Step::DuplicateConfirm => draw_duplicate_confirm(frame, app, cols[0]),
                Step::DuplicateName => draw_duplicate_name(frame, app, cols[0]),
                Step::UpdateRulesConfirm => draw_update_rules_confirm(frame, app, cols[0]),
                Step::EditMenu => draw_edit_menu(frame, app, cols[0]),
                Step::EditUsb => draw_edit_usb(frame, app, cols[0]),
                Step::EditNet => draw_edit_net(frame, app, cols[0]),
                Step::EditMemory => draw_edit_memory(frame, app, cols[0]),
                Step::ImportPath => draw_import(frame, app, cols[0]),
                Step::RelinkPath => draw_relink(frame, app, cols[0]),
                Step::ExtractPath => draw_extract_path(frame, app, cols[0]),
                Step::ExtractDest => draw_extract_dest(frame, app, cols[0]),
                Step::ExtractCommand => draw_extract_command(frame, app, cols[0]),
                Step::InjectPaths => draw_inject_paths(frame, app, cols[0]),
                Step::InjectDest => draw_inject_dest(frame, app, cols[0]),
                _ => {}
            }
            draw_sidebar(frame, app, cols[1]);
        }
    }

    if let Some(path) = &app.extract_overwrite {
        draw_toast(
            frame,
            body,
            "Overwrite?",
            vec![Line::from(Span::styled(
                format!("{path} already exists and will be overwritten."),
                Style::default().fg(theme::theme().error),
            ))],
            Line::from(vec![
                Span::styled("[Enter]", accent().add_modifier(Modifier::BOLD)),
                Span::raw(" continue   "),
                Span::styled("[Esc]", accent().add_modifier(Modifier::BOLD)),
                Span::raw(" go back"),
            ]),
        );
    }

    if app.app_update.visible() {
        draw_app_update(frame, app, body);
    }

    draw_footer(frame, app, rows[2]);
}

fn fmt_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else {
        format!("{} KB", bytes / 1024)
    }
}

fn draw_app_update(frame: &mut Frame, app: &App, area: Rect) {
    use crate::update::CURRENT_VERSION;

    let update = &app.app_update;
    let mut gauge: Option<(f64, String)> = None;
    let (title, lines, hint) = match &update.state {
        UpdateState::Checking { manual: true, .. } => (
            "Checking for updates",
            vec![Line::from("Contacting GitHub for the latest release...")],
            "[Esc] cancel",
        ),
        UpdateState::Prompt(available) => (
            "Update available",
            vec![
                Line::from(Span::styled(
                    format!(
                        "silicon-box {} is available (you have {}).",
                        available.tag, CURRENT_VERSION
                    ),
                    bold(),
                )),
                Line::from(""),
                Line::from("Download it, verify the checksum, and install it?"),
            ],
            "[y] update now   [n] not now",
        ),
        UpdateState::Downloading { .. } => {
            let ratio = if update.total > 0 {
                (update.progress as f64 / update.total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let label = if update.total > 0 {
                format!(
                    "{} / {} ({:.0}%)",
                    fmt_bytes(update.progress),
                    fmt_bytes(update.total),
                    ratio * 100.0
                )
            } else {
                fmt_bytes(update.progress)
            };
            gauge = Some((ratio, label));
            (
                "Downloading update",
                vec![
                    Line::from(update.phase.clone()),
                    Line::from(""),
                    Line::from(Span::styled(
                        "Only the download and checksum verification run here.",
                        dim(),
                    )),
                ],
                "[Esc] cancel",
            )
        }
        UpdateState::Installing { .. } => (
            "Installing update",
            vec![Line::from("Replacing the application files...")],
            "please wait",
        ),
        UpdateState::Admin { error, update, .. } => {
            let mut lines = vec![
                Line::from(format!(
                    "Installing {} needs administrator permission.",
                    update.tag
                )),
                Line::from(""),
                Line::from(vec![
                    Span::styled("sudo password: ", bold()),
                    Span::styled(
                        format!("{}_", mask(&update_password(app), false)),
                        Style::default().fg(theme::theme().input),
                    ),
                ]),
            ];
            if let Some(err) = error {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    err.clone(),
                    Style::default().fg(theme::theme().error),
                )));
            }
            (
                "Administrator permission",
                lines,
                "[Enter] install   [Esc] cancel",
            )
        }
        UpdateState::Restart {
            update: ready,
            plan,
        } => {
            let text = if plan.staged.is_some() {
                format!(
                    "{} was downloaded and verified. Restart to install it now?",
                    ready.tag
                )
            } else {
                format!(
                    "{} is installed. Restart now? If you say no, it will be used next launch.",
                    ready.tag
                )
            };
            (
                "Update ready",
                vec![Line::from(text)],
                "[y] restart now   [n] later",
            )
        }
        UpdateState::Message { title, lines } => (
            title.as_str(),
            lines.iter().map(|line| Line::from(line.clone())).collect(),
            "[Enter/Esc] close",
        ),
        _ => ("Update", vec![Line::from("Working...")], "[Esc] close"),
    };

    let width = area.width.saturating_sub(4).clamp(20, 72).min(area.width);
    let gauge_rows = if gauge.is_some() { 2 } else { 0 };
    let height = ((lines.len() as u16 + gauge_rows + 2).max(4)).min(area.height);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(accent().add_modifier(Modifier::BOLD))
        .title(format!(" {title} "));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if gauge.is_some() {
        let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(2)]).split(inner);
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), rows[0]);
        if let Some((ratio, label)) = gauge {
            let gauge = Gauge::default().ratio(ratio).label(label).gauge_style(
                Style::default()
                    .fg(theme::theme().accent)
                    .bg(theme::theme().input),
            );
            frame.render_widget(gauge, rows[1]);
        }
    } else {
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
    }

    let mut spans = vec![Span::raw(" ")];
    spans.push(Span::styled(
        format!(" {hint} "),
        Style::default().add_modifier(Modifier::DIM),
    ));
    let hint = Line::from(spans);
    let hint_width = (hint.width() as u16).min(rect.width.saturating_sub(2));
    if hint_width > 0 {
        let x = rect.x + 1 + rect.width.saturating_sub(2).saturating_sub(hint_width) / 2;
        let hint_area = Rect::new(x, rect.y + rect.height - 1, hint_width, 1);
        frame.render_widget(Paragraph::new(hint), hint_area);
    }
}

fn update_password(app: &App) -> String {
    app.app_update.password.value.clone()
}

/// Floating message drawn on top of the current view. The key hint is drawn
/// on the bottom border (like the banner on the main frame), so a wrapping
/// message can never push it out of the box.
fn draw_toast(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    lines: Vec<Line<'static>>,
    hint: Line<'static>,
) {
    let width = area.width.saturating_sub(4).min(70).max(20).min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height + 2),
        width,
        height,
    );

    frame.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(
            Style::default()
                .fg(theme::theme().error)
                .add_modifier(Modifier::BOLD),
        )
        .title(format!(" {title} "));
    frame.render_widget(
        Paragraph::new(lines).block(block).wrap(Wrap { trim: true }),
        rect,
    );

    // one space of padding on each side so the hint reads as a gap in the border
    let mut spans = vec![Span::raw(" ")];
    spans.extend(hint.spans);
    spans.push(Span::raw(" "));
    let hint = Line::from(spans);
    let hint_width = (hint.width() as u16).min(rect.width.saturating_sub(2));
    if hint_width > 0 {
        let x = rect.x + 1 + rect.width.saturating_sub(2).saturating_sub(hint_width) / 2;
        let hint_area = Rect::new(x, rect.y + rect.height - 1, hint_width, 1);
        frame.render_widget(Paragraph::new(hint), hint_area);
    }
}

fn draw_logo(frame: &mut Frame, area: Rect) {
    const TEXT: &str = "SILICON BOX";
    let colors = theme::theme().logo;

    let width = TEXT.chars().count() * 4 - 1;
    if (area.width as usize) < width + 2 {
        let line = Line::from(Span::styled(TEXT, accent().add_modifier(Modifier::BOLD))).centered();
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let mut lines = Vec::new();
    for (row, color) in colors.iter().enumerate() {
        let mut text = String::new();
        for (i, c) in TEXT.chars().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            text.push_str(letter(c)[row]);
        }
        lines.push(
            Line::from(Span::styled(
                text,
                Style::default().fg(*color).add_modifier(Modifier::BOLD),
            ))
            .centered(),
        );
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn letter(c: char) -> [&'static str; 5] {
    match c {
        'S' => ["███", "█  ", "███", "  █", "███"],
        'I' => ["███", " █ ", " █ ", " █ ", "███"],
        'L' => ["█  ", "█  ", "█  ", "█  ", "███"],
        'C' => ["███", "█  ", "█  ", "█  ", "███"],
        'O' => ["███", "█ █", "█ █", "█ █", "███"],
        'N' => ["█ █", "███", "█ █", "█ █", "█ █"],
        'E' => ["███", "█  ", "███", "█  ", "███"],
        'B' => ["██ ", "█ █", "██ ", "█ █", "██ "],
        'X' => ["█ █", "█ █", " █ ", "█ █", "█ █"],
        ' ' => [" ", " ", " ", " ", " "],
        _ => ["   ", "   ", "   ", "   ", "   "],
    }
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// How long each banner message is shown.
pub const BANNER_ROTATE_MS: u128 = 7000;
const BANNER_FADE_MS: u128 = 900;

/// Fade in/out level for the banner: 0 (invisible) ..= 5 (full).
pub fn banner_level(millis: u128) -> u8 {
    let phase = millis % BANNER_ROTATE_MS;
    let level = if phase < BANNER_FADE_MS {
        phase * 6 / BANNER_FADE_MS
    } else if phase + BANNER_FADE_MS > BANNER_ROTATE_MS {
        (BANNER_ROTATE_MS - phase) * 6 / BANNER_FADE_MS
    } else {
        6
    };
    level.min(5) as u8
}

fn shade(rgb: (u8, u8, u8), level: u8) -> Color {
    let scale = level as u16 * 255 / 5;
    Color::Rgb(
        (rgb.0 as u16 * scale / 255) as u8,
        (rgb.1 as u16 * scale / 255) as u8,
        (rgb.2 as u16 * scale / 255) as u8,
    )
}

/// One frame of the rotating bottom banner. `width` is the full frame width.
pub fn banner_line(millis: u128, width: u16) -> Line<'static> {
    const STAR: [char; 6] = ['✶', '✸', '✹', '✺', '✹', '✸'];
    const GEAR: [char; 4] = ['✢', '✣', '✤', '✥'];
    const PULSE: [u8; 4] = [80, 160, 255, 160];

    let level = banner_level(millis);
    let (icon, color, text) = match (millis / BANNER_ROTATE_MS) as usize % 3 {
        0 => (
            STAR[(millis / 400) as usize % STAR.len()],
            (255, 220, 0),
            "If you like this Project, please star on Github",
        ),
        1 => {
            let pulse = PULSE[(millis / 250) as usize % PULSE.len()];
            (
                '♥',
                (pulse, 40, 40),
                "If you want you can donate to this project, see how within the README",
            )
        }
        _ => (
            GEAR[(millis / 300) as usize % GEAR.len()],
            (0, 220, 255),
            "You can turn off this banner in settings",
        ),
    };

    let icon_span = Span::styled(
        format!(" {icon} "),
        Style::default()
            .fg(shade(color, level))
            .add_modifier(Modifier::BOLD),
    );
    let text_span = Span::styled(
        format!("{text} "),
        Style::default().fg(shade((220, 220, 220), level)),
    );
    let full = format!(" {icon} {text} ");
    if (width as usize) >= full.chars().count() + 4 {
        Line::from(vec![icon_span, text_span])
    } else {
        Line::from(icon_span)
    }
}

/// Overwrite the centered part of the bottom border with the banner.
fn draw_banner(frame: &mut Frame, app: &App, area: Rect) {
    if !app.banner || matches!(app.step, Step::Installing | Step::Confirm) {
        return;
    }
    let millis = now_millis();
    if banner_level(millis) == 0 {
        return;
    }
    let line = banner_line(millis, area.width);
    let width = (line.width() as u16).min(area.width);
    let x = area.x + 1 + area.width.saturating_sub(2).saturating_sub(width) / 2;
    let rect = Rect::new(x, area.y + area.height.saturating_sub(1), width, 1);
    frame.render_widget(Paragraph::new(line), rect);
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let hints = match app.step {
        Step::Start => "j/k: choose   Enter: select   Esc: quit",
        Step::List => "j/k: choose   Enter: open/import/update   y/n: remove missing   h/Esc: back",
        Step::Settings => "j/k: choose   Enter: select   h/Esc: back",
        Step::Updates => "r: check again   d: download the new ISO   h/Esc: back",
        Step::Themes => "j/k: preview   Enter: keep   h/Esc: revert",
        Step::Defaults => "j/k: choose   Enter: edit   h/Esc: back",
        Step::DefaultEdit => "type a value   Enter: save   h/Esc: cancel",
        Step::Profiles => {
            "j/k: choose   Left/Right: min/recommended   Enter: edit   n: new   d: delete   h/Esc: back"
        }
        Step::ProfileSelect => {
            "j/k: choose   Left/Right: min/recommended   Enter: use this profile   h/Esc: back"
        }
        Step::ProfileName => "type a name   Tab: start from   Enter: save   h/Esc: back",
        Step::ProfileConflict => "o: overwrite   v: add a version   Esc: back",
        Step::VmMenu => "j/k: choose   Enter: select   h/Esc: back",
        Step::DeleteVm => "j/k: choose   Enter: select   h/Esc: back",
        Step::ConfirmDelete => "y: delete   n/Esc: cancel",
        Step::DuplicateConfirm => "y: continue   n/Esc: cancel",
        Step::DuplicateName => "type a name   Enter: duplicate   Esc: back",
        Step::UpdateRulesConfirm => "y: update every VM   n/Esc: cancel",
        Step::ImportPath => "type a path   Tab: complete   Enter: import   h/Esc: back",
        Step::RelinkPath => "type the new path   Enter: reconnect   h/Esc: back",
        Step::ExtractPath => {
            "type a path   Up/Down: history   Tab: focus   Ctrl-E: command   Enter: next"
        }
        Step::ExtractDest => "type a path   Tab: complete   Enter: extract   h/Esc: back",
        Step::ExtractCommand => {
            "Enter: save for this VM   Ctrl-G: all VMs   Ctrl-D: reset   Esc: cancel"
        }
        Step::InjectPaths => "type paths   Tab: complete   Enter: check / continue   h/Esc: back",
        Step::InjectDest => "type a path   Enter: inject   h/Esc: back",
        Step::DiskSize => "Enter: next   h/Esc: back   Ctrl-U: clear",
        Step::RamSize => "Enter: next   h/Esc: back   Ctrl-U: clear",
        Step::Network => "j/k: choose   Enter: next   h/Esc: back",
        Step::UsbAsk => "y/n   h/Esc: back",
        Step::GitAsk => "y/n   h/Esc: back",
        Step::SshKey => "j/k: choose   Enter: select   n: new key   h/Esc: back",
        Step::GuiAsk => "y/n   h/Esc: back",
        Step::EditorAsk => "j/k: choose   Enter: next   h/Esc: back",
        Step::ToolSelect => "j/k: choose   a: add a package   Enter: next   h/Esc: back",
        Step::ToolAdd => "type a package   Enter: add   h/Esc: back",
        Step::UsbSelect => "j/k: move   Space: toggle   Enter: done   h/Esc: back",
        Step::Account => "Tab/j/k: field   i/Enter: edit   Space: reveal   Esc: normal/back",
        Step::SudoCommands => "type commands   Enter: next   h/Esc: back   Ctrl-U: clear",
        Step::Packages => "type packages   Enter: check / continue   h/Esc: back",
        Step::CacheAsk => "y/n: answer   d: don't ask again   h/Esc: back",
        Step::FileName => "Enter: accept   h/Esc: back   Ctrl-U: clear",
        Step::Nickname => "type a nickname   Enter: next   h/Esc: back",
        Step::EditNickname => "type a nickname   Enter: save   h/Esc: back",
        Step::EditSudo => "type commands   Enter: apply   h/Esc: back   Ctrl-U: clear",
        Step::ConnectScript => "j/k: choose   Enter: connect   h/Esc: back",
        Step::Confirm => "Enter: create the VM now   s: only save scripts   h/Esc: back",
        Step::EditMenu => "j/k: choose   Enter: select   h/Esc: back",
        Step::EditUsb => "j/k: move   Space: toggle   Enter: apply   h/Esc: back",
        Step::UsbSudo => "type the sudo password   Enter: run   Esc: skip",
        Step::EditNet => "j/k: choose   Enter: apply   h/Esc: back",
        Step::EditMemory => "type GiB   Enter: apply   h/Esc: back   Ctrl-U: clear",
        Step::ExpandSize => "Enter: expand   h/Esc: back   Ctrl-U: clear",
        Step::Installing => match app.install.as_ref().map(|state| state.job) {
            Some(Job::Expand) => "expanding the disk... this takes a few minutes",
            Some(Job::EditNet) => "updating connectivity... this takes a minute",
            Some(Job::EditSsh) => "updating the SSH key... this takes a minute",
            Some(Job::EditSudo) => "updating sudo commands... this takes a minute",
            Some(Job::Extract) => "extracting files from the VM... this takes a few minutes",
            Some(Job::UpdateIso) => "downloading the new Arch ISO...",
            Some(Job::UpdateRules) => "updating VM rules... this takes a few minutes",
            _ => "installing the VM... this can take 10-20 minutes",
        },
        Step::Done => {
            if app.iso_removal_prompt.is_some() {
                "y: remove the old ISO   n: keep it   Esc: exit"
            } else {
                "Esc: exit   any other key: back to the menu"
            }
        }
    };
    let text = if app.vim_mode {
        format!(" [{}]  {hints}", app.current_mode().label())
    } else {
        format!(" {hints}")
    };
    frame.render_widget(Paragraph::new(text).style(dim()), area);
}

fn draw_start(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(3),
        Constraint::Min(1),
    ])
    .split(area);

    frame.render_widget(
        Paragraph::new(vec![
            heading("Welcome"),
            Line::from(""),
            Line::from("Create a new VM or add space to an existing one."),
        ]),
        rows[0],
    );

    let items = vec![
        ListItem::new("New      - create a new VM"),
        ListItem::new("List     - boot, edit or extract from a VM"),
        ListItem::new("Settings - keyboard mode, defaults"),
    ];
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.start_index));
    frame.render_stateful_widget(list, rows[1], &mut state);

    let mut info = Vec::new();
    if let Some((path, size)) = &app.found_vm {
        info.push(Line::from(Span::styled(
            format!(
                "Found in this folder: {} ({} GiB)",
                path.file_name().unwrap_or_default().to_string_lossy(),
                size >> 30
            ),
            dim(),
        )));
    }
    push_error(&mut info, app);
    frame.render_widget(Paragraph::new(info).wrap(Wrap { trim: false }), rows[2]);
}

fn draw_expand(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![heading("Expand VM"), Line::from("")];
    match &app.found_vm {
        Some((path, size)) => {
            lines.push(recap_line("Disk", &path.display().to_string()));
            lines.push(recap_line("Current size", &format!("{} GiB", size >> 30)));
        }
        None => lines.push(Line::from(Span::styled(
            "No .qcow2 VM found in this folder.",
            Style::default().fg(theme::theme().error),
        ))),
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("New TOTAL size: ", bold()),
        Span::styled(
            format!("{}_", app.expand_input),
            Style::default()
                .fg(theme::theme().input)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  GiB", dim()),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "The disk grows on the host; the partition and filesystem are grown",
        dim(),
    )));
    lines.push(Line::from(Span::styled(
        "offline from the Arch ISO appliance - the installed VM is never booted.",
        dim(),
    )));
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_list(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(1),
        Constraint::Length(if app.confirm_remove.is_some() {
            5
        } else if app.notice.is_some() {
            1
        } else {
            0
        }),
    ])
    .split(area);

    frame.render_widget(
        Paragraph::new(vec![
            heading("VMs"),
            Line::from(""),
            Line::from(vec![
                Span::styled("Registry: ", dim()),
                Span::raw("~/.local/share/silicon-box/registry.db"),
            ]),
            Line::from(""),
        ]),
        rows[0],
    );

    let mut items: Vec<ListItem> = app
        .vms
        .iter()
        .map(|vm| {
            if vm.exists() {
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{:<20} ", vm.name),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(vm.path.display().to_string(), dim()),
                ]))
            } else {
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{:<20} ", vm.name),
                        Style::default()
                            .fg(theme::theme().error)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{}  (not found - recommend removing)", vm.path.display()),
                        Style::default().fg(theme::theme().error),
                    ),
                ]))
            }
        })
        .collect();
    items.push(ListItem::new(Line::from(vec![
        Span::styled("+ Import ", accent().add_modifier(Modifier::BOLD)),
        Span::raw("a QEMU VM file (.qcow2)"),
    ])));
    items.push(ListItem::new(Line::from(vec![
        Span::styled("Update VM rules ", accent().add_modifier(Modifier::BOLD)),
        Span::raw("harden existing VMs (accounts, sudo and firewall)"),
    ])));

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::BOTTOM)
                .border_style(dim()),
        )
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.list_index));
    frame.render_stateful_widget(list, rows[1], &mut state);

    if app.confirm_remove.is_some() {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    "This does not delete the image, it only removes it from the in-app list.",
                    Style::default().fg(theme::theme().input),
                )),
                Line::from(Span::styled(
                    "If you want to delete a VM you will need to locate and delete it.",
                    Style::default().fg(theme::theme().input),
                )),
                Line::from(""),
                Line::from(vec![
                    Span::styled("[r]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" reconnect     "),
                    Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" remove from list     "),
                    Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" keep"),
                ]),
            ])
            .wrap(Wrap { trim: false }),
            rows[2],
        );
    } else if let Some(notice) = &app.notice {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                notice.clone(),
                Style::default().fg(theme::theme().success),
            )))
            .wrap(Wrap { trim: false }),
            rows[2],
        );
    }
}

fn draw_settings(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![heading("Settings"), Line::from("")]),
        rows[0],
    );

    let items = vec![
        ListItem::new("Set defaults"),
        ListItem::new(format!("Profile stats: {}", app.stats_mode.label())),
        ListItem::new(if app.cache_prompt_skip {
            "Cache cleanup prompt: don't ask (always clean)"
        } else {
            "Cache cleanup prompt: ask"
        }),
        ListItem::new("Check for system / ISO updates"),
        ListItem::new("Check for app updates"),
        ListItem::new(format!("Theme: {}", theme::THEMES[app.theme_index].name)),
        ListItem::new(format!(
            "Keyboard mode: {}",
            if app.vim_mode { "Vim" } else { "Regular" }
        )),
        ListItem::new(format!("Banner: {}", if app.banner { "on" } else { "off" })),
        ListItem::new("Back"),
    ];
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.settings_index));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_updates(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Check for updates"),
            Line::from(Span::styled(
                "r: check again   d: download the new ISO   h/Esc: back",
                dim(),
            )),
        ]),
        rows[0],
    );

    let mut lines: Vec<Line> = Vec::new();

    lines.push(Line::from(Span::styled(
        "System packages",
        accent().add_modifier(Modifier::BOLD),
    )));
    if let Some(err) = &app.pacman_updates_error {
        lines.push(Line::from(Span::styled(
            format!("  ! {err}"),
            Style::default().fg(theme::theme().error),
        )));
    } else if app.pacman_updates.is_empty() {
        lines.push(Line::from(Span::styled(
            "  up to date",
            Style::default().fg(theme::theme().success),
        )));
    } else {
        lines.push(Line::from(format!(
            "  {} package(s) can be updated:",
            app.pacman_updates.len()
        )));
        for name in app.pacman_updates.iter().take(8) {
            lines.push(Line::from(format!("    {name}")));
        }
        if app.pacman_updates.len() > 8 {
            lines.push(Line::from(Span::styled(
                format!("    ... and {} more", app.pacman_updates.len() - 8),
                dim(),
            )));
        }
    }
    lines.push(Line::from(Span::styled(
        "  AUR packages are not checked (no yay on the host).",
        dim(),
    )));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Arch ISO",
        accent().add_modifier(Modifier::BOLD),
    )));
    lines.push(recap_line("ISO folder", &app.iso_dir.display().to_string()));
    lines.push(recap_line(
        "Installed",
        &app.iso_local_date
            .clone()
            .unwrap_or_else(|| "none".to_string()),
    ));
    if let Some(err) = &app.iso_check_error {
        lines.push(Line::from(Span::styled(
            format!("  ! {err}"),
            Style::default().fg(theme::theme().error),
        )));
    } else if let Some(latest) = &app.iso_latest_date {
        lines.push(recap_line("Mirror", latest));
        if app.can_download_iso() {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  new ISO {latest} available "),
                    Style::default()
                        .fg(theme::theme().input)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("- press d to download it", dim()),
            ]));
        } else {
            lines.push(Line::from(Span::styled(
                "  up to date",
                Style::default().fg(theme::theme().success),
            )));
        }
    }

    if let Some(notice) = &app.notice {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            notice.clone(),
            Style::default().fg(theme::theme().success),
        )));
    }
    push_error(&mut lines, app);

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), rows[1]);
}

fn draw_themes(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Theme"),
            Line::from(Span::styled(
                "Move to preview, Enter to keep, Esc to revert.",
                dim(),
            )),
        ]),
        rows[0],
    );
    let items: Vec<ListItem> = theme::THEMES
        .iter()
        .map(|theme| ListItem::new(theme.name))
        .collect();
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.theme_index));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_defaults(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading(&format!("Defaults - {}", app.defaults_scope_name())),
            Line::from(Span::styled(
                "Values pre-filled in the New VM wizard.",
                dim(),
            )),
        ]),
        rows[0],
    );

    let mut items: Vec<ListItem> = DEFAULT_KEYS
        .iter()
        .enumerate()
        .map(|(index, (_, label))| {
            let value = app.default_value(index);
            let shown = if index == 4 {
                if value.is_empty() {
                    "No default password has been set".to_string()
                } else {
                    "****".to_string()
                }
            } else if index == 6 && value.is_empty() {
                default_vm_dir().display().to_string()
            } else if index == 7 && value.is_empty() {
                DEFAULT_EXTRACT_COMMAND.to_string()
            } else if index == 8 && value.is_empty() {
                generate::default_iso_dir().display().to_string()
            } else if index == 9 && value.is_empty() {
                default_extract_dest()
            } else if DEFAULT_KEYS[index].0 == "default_ssh_key" {
                ssh_default_label(&value)
            } else if value.is_empty() {
                "(not set)".to_string()
            } else {
                value
            };
            ListItem::new(format!("{:<18} {}", label, shown))
        })
        .collect();
    items.push(ListItem::new("Reset all to app defaults"));
    items.push(ListItem::new("Back"));

    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.defaults_index));
    frame.render_stateful_widget(list, rows[1], &mut state);

    let mut status: Vec<Line> = Vec::new();
    if let Some(notice) = &app.notice {
        status.push(Line::from(Span::styled(
            format!("  {notice}"),
            Style::default().fg(theme::theme().success),
        )));
    }
    push_error(&mut status, app);
    frame.render_widget(Paragraph::new(status).wrap(Wrap { trim: false }), rows[2]);
}

fn draw_default_edit(frame: &mut Frame, app: &App, area: Rect) {
    let label = DEFAULT_KEYS[app.defaults_index].1;
    let value = if app.default_edit_masked {
        "*".repeat(app.default_edit_input.chars().count())
    } else {
        app.default_edit_input.clone()
    };

    let mut lines = vec![
        heading(&format!("Default: {label}")),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{value}_"),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    if app.default_edit_masked {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "The password is stored masked in the list.",
            dim(),
        )));
    }
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

const PROFILE_NAME_WIDTH: usize = 24;
const PROFILE_VARIANT_WIDTH: usize = 21;
const PROFILE_STORAGE_WIDTH: usize = 9;
const PROFILE_RAM_WIDTH: usize = 7;
const PROFILE_FIXED_WIDTH: usize = PROFILE_NAME_WIDTH
    + 1
    + PROFILE_VARIANT_WIDTH
    + 1
    + PROFILE_STORAGE_WIDTH
    + 1
    + PROFILE_RAM_WIDTH
    + 1;

/// Clip or pad text to a fixed display width.
fn fit_width(text: &str, width: usize) -> String {
    let mut out: String = text.chars().take(width).collect();
    let len = out.chars().count();
    if len < width {
        out.push_str(&" ".repeat(width - len));
    }
    out
}

fn profile_table_header(content_width: usize) -> Line<'static> {
    let packages_width = content_width.saturating_sub(PROFILE_FIXED_WIDTH);
    Line::from(Span::styled(
        format!(
            "  {:<name$} {:<variant$} {:<storage$} {:<ram$} {}",
            "Name",
            "Profile",
            "Storage",
            "RAM",
            fit_width("Packages", packages_width),
            name = PROFILE_NAME_WIDTH,
            variant = PROFILE_VARIANT_WIDTH,
            storage = PROFILE_STORAGE_WIDTH,
            ram = PROFILE_RAM_WIDTH,
        ),
        bold(),
    ))
}

fn profile_values(app: &App, id: Option<i64>) -> (String, String, String) {
    let disk = app
        .profile_setting_for(id, "default_disk")
        .unwrap_or_else(|| INITIAL_DISK.to_string());
    let ram = app
        .profile_setting_for(id, "default_ram")
        .unwrap_or_else(|| INITIAL_RAM.to_string());
    let packages = app
        .profile_setting_for(id, "default_packages")
        .unwrap_or_default();
    (format!("{disk} GiB"), format!("{ram} GiB"), packages)
}

fn active_variant_style() -> Style {
    let theme = theme::theme();
    Style::default()
        .fg(theme.text)
        .bg(theme.muted)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
}

fn normal_variant_style() -> Style {
    Style::default().fg(theme::theme().text)
}

fn profile_variant_spans(app: &App, row: &profiles::ProfileRow<i64>) -> Vec<Span<'static>> {
    let normal = normal_variant_style();
    let Some(_) = row.language else {
        return vec![Span::styled(fit_width("-", PROFILE_VARIANT_WIDTH), normal)];
    };
    if !row.has_both() {
        let label = if row.min.is_some() {
            "min"
        } else {
            "recommended"
        };
        return vec![Span::styled(
            fit_width(label, PROFILE_VARIANT_WIDTH),
            normal,
        )];
    }
    let active = app.profile_row_variant(row).unwrap_or(app.stats_mode);
    let active_style = active_variant_style();
    let min_style = if active == profiles::Variant::Min {
        active_style
    } else {
        normal
    };
    let rec_style = if active == profiles::Variant::Recommended {
        active_style
    } else {
        normal
    };
    vec![
        Span::styled("‹ ", normal),
        Span::styled("min", min_style),
        Span::styled(" | ", normal),
        Span::styled("recommended", rec_style),
        Span::styled(" ›", normal),
    ]
}

fn profile_row_line(
    app: &App,
    row: &profiles::ProfileRow<i64>,
    name: &str,
    content_width: usize,
) -> Line<'static> {
    let packages_width = content_width.saturating_sub(PROFILE_FIXED_WIDTH);
    let id = app.profile_row_id(row);
    let (storage, ram, packages) = profile_values(app, id);
    let mut spans = vec![
        Span::raw(fit_width(name, PROFILE_NAME_WIDTH)),
        Span::raw(" "),
    ];
    spans.extend(profile_variant_spans(app, row));
    spans.push(Span::raw(format!(
        " {:<storage$} {:<ram$} {}",
        fit_width(&storage, PROFILE_STORAGE_WIDTH),
        fit_width(&ram, PROFILE_RAM_WIDTH),
        fit_width(&packages, packages_width),
        storage = PROFILE_STORAGE_WIDTH,
        ram = PROFILE_RAM_WIDTH,
    )));
    Line::from(spans)
}

fn generic_profile_row() -> profiles::ProfileRow<i64> {
    profiles::ProfileRow {
        name: profiles::GENERIC_NAME.to_string(),
        language: None,
        min: None,
        recommended: None,
    }
}

fn draw_profile_select(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Step 1/16 - Profile"),
            Line::from(Span::styled(
                "Pick the defaults this VM starts from; Left/Right switches a preset's variant.",
                dim(),
            )),
            Line::from(""),
        ]),
        rows[0],
    );

    let content_width = area.width.saturating_sub(2) as usize;
    frame.render_widget(Paragraph::new(profile_table_header(content_width)), rows[1]);

    let generic = generic_profile_row();
    let mut items = vec![ListItem::new(profile_row_line(
        app,
        &generic,
        &profiles::GENERIC_NAME,
        content_width,
    ))];
    for row in app.profile_rows() {
        items.push(ListItem::new(profile_row_line(
            app,
            &row,
            &row.name,
            content_width,
        )));
    }
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.profile_select_index));
    frame.render_stateful_widget(list, rows[2], &mut state);
}

fn draw_profiles(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(if app.confirm_profile_remove.is_some() {
            3
        } else {
            0
        }),
        Constraint::Length(2),
    ])
    .split(area);

    frame.render_widget(
        Paragraph::new(vec![
            heading("Profiles"),
            Line::from(Span::styled(
                "Sets of defaults used when creating a new VM.",
                dim(),
            )),
            Line::from(""),
        ]),
        rows[0],
    );

    let content_width = area.width.saturating_sub(2) as usize;
    frame.render_widget(Paragraph::new(profile_table_header(content_width)), rows[1]);

    let generic = generic_profile_row();
    let mut items = vec![ListItem::new(profile_row_line(
        app,
        &generic,
        &profiles::GENERIC_NAME,
        content_width,
    ))];
    for row in app.profile_rows() {
        items.push(ListItem::new(profile_row_line(
            app,
            &row,
            &row.name,
            content_width,
        )));
    }
    items.push(ListItem::new(Line::from(Span::styled(
        "+ New profile",
        accent().add_modifier(Modifier::BOLD),
    ))));
    items.push(ListItem::new("Restore language presets"));
    items.push(ListItem::new("Back"));

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::BOTTOM)
                .border_style(dim()),
        )
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.profile_index));
    frame.render_stateful_widget(list, rows[2], &mut state);

    if let Some(id) = app.confirm_profile_remove {
        let name = app.profile_name(id).unwrap_or_default();
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    format!("Remove the profile \"{name}\"? Its saved values are deleted."),
                    Style::default().fg(theme::theme().input),
                )),
                Line::from(vec![
                    Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" remove     "),
                    Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" keep"),
                ]),
            ]),
            rows[3],
        );
    }

    let mut status: Vec<Line> = Vec::new();
    if let Some(notice) = &app.notice {
        status.push(Line::from(Span::styled(
            format!("  {notice}"),
            Style::default().fg(theme::theme().success),
        )));
    }
    push_error(&mut status, app);
    frame.render_widget(Paragraph::new(status).wrap(Wrap { trim: false }), rows[4]);
}

fn draw_profile_name(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("New profile"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Name: ", bold()),
            Span::styled(
                format!("{}_", app.profile_name_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Start from: ", bold()),
            Span::styled(app.seed_label(), accent()),
            Span::styled("   (Tab to change)", dim()),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "A duplicate name can be overwritten or saved as the next version (v2, v3...).",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_profile_conflict(frame: &mut Frame, app: &App, area: Rect) {
    let name = app
        .profile_conflict
        .as_ref()
        .map(|conflict| conflict.name.clone())
        .unwrap_or_default();
    let version = app.conflict_version_name();

    let lines = vec![
        heading("Name already used"),
        Line::from(""),
        Line::from(Span::styled(
            format!("A profile named \"{name}\" already exists."),
            Style::default().fg(theme::theme().input),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("[o]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" overwrite it with the values you picked     "),
            Span::styled("[v]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(format!(" save as \"{version}\"")),
        ]),
        Line::from(""),
        Line::from(Span::styled("Esc: go back", dim())),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_vm_menu(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).split(area);

    let location = app
        .found_vm
        .as_ref()
        .map(|(path, size)| format!("{}   ({} GiB)", path.display(), size >> 30))
        .unwrap_or_default();
    frame.render_widget(
        Paragraph::new(vec![heading("VM"), Line::from(""), Line::from(location)]),
        rows[0],
    );

    let items = vec![
        ListItem::new("Boot    - start the VM in this window"),
        ListItem::new("Edit    - expand, USB, connectivity, memory, nickname"),
        ListItem::new("Extract - copy a file or folder out of the VM"),
        ListItem::new("Inject  - send files or folders into the VM"),
        ListItem::new("Duplicate - copy the VM and its scripts under a new name"),
        ListItem::new("Delete  - remove it from the list or delete its files"),
        ListItem::new("Back"),
    ];
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.menu_index));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_completions(lines: &mut Vec<Line<'static>>, app: &App) {
    if app.completions.is_empty() {
        return;
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Completions (Up/Down to choose, Tab to accept):",
        dim(),
    )));
    for (index, completion) in app.completions.iter().enumerate() {
        let style = if index == app.completion_index {
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        lines.push(Line::from(Span::styled(format!("  {completion}"), style)));
    }
}

fn draw_relink(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Reconnect VM"),
        Line::from(""),
        Line::from("The image was moved - enter its new path:"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.relink_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_import(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Import VM"),
        Line::from(""),
        Line::from("Path to a .qcow2 file (absolute, or relative to here):"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.import_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    draw_completions(&mut lines, app);
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_inject_paths(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Inject files into the VM"),
        Line::from(""),
        Line::from("Files/folders to send (comma separated; folders may end with /):"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.inject_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
    ];

    draw_completions(&mut lines, app);

    if !app.inject_items.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("folder", Style::default().fg(theme::theme().accent)),
            Span::raw("   "),
            Span::styled("file", Style::default().fg(theme::theme().input)),
            Span::styled("   <- colors below", dim()),
        ]));
        for item in &app.inject_items {
            if !item.exists {
                lines.push(Line::from(Span::styled(
                    format!("  {} (not found)", item.path),
                    Style::default().fg(theme::theme().error),
                )));
            } else {
                let color = if item.is_dir {
                    theme::theme().accent
                } else {
                    theme::theme().input
                };
                let kind = if item.is_dir { "/" } else { "" };
                lines.push(Line::from(Span::styled(
                    format!("  {}{kind}", item.path),
                    Style::default().fg(color),
                )));
            }
        }
        lines.push(Line::from(""));
        if app.inject_input == app.inject_checked_for {
            lines.push(Line::from(Span::styled("Enter again to continue.", dim())));
        }
    }

    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_inject_dest(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Inject files into the VM"),
        Line::from(""),
        Line::from("Destination folder inside the VM:"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.inject_dest),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            format!(
                "{} item(s) will be copied.",
                app.inject_items.iter().filter(|item| item.exists).count()
            ),
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_extract_path(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![heading("Extract files"), Line::from("")];

    if !app.extractions.is_empty() {
        lines.push(Line::from(Span::styled(
            "Previous extractions (Up/Down: select   Enter: reuse   d: delete):",
            dim(),
        )));
        for (index, entry) in app.extractions.iter().enumerate() {
            let selected = !app.extract_input_focus && index == app.extract_index;
            let (mark, color) = if entry.success {
                ("✓", theme::theme().success)
            } else {
                ("✗", theme::theme().error)
            };
            let row_style = if selected {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            };
            lines.push(Line::from(vec![
                Span::styled(if selected { "> " } else { "  " }, accent()),
                Span::styled(
                    mark,
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!(" {}  ->  {}", entry.path, entry.dest), row_style),
            ]));
        }
        lines.push(Line::from(""));
    }

    lines.extend([
        Line::from("Path of the file or folder inside the VM (absolute):"),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                if app.extract_input_focus {
                    "  > "
                } else {
                    "    "
                },
                accent(),
            ),
            Span::styled(
                format!(
                    "{}{}",
                    app.extract_path,
                    if app.extract_input_focus { "_" } else { "" }
                ),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled("Command: ", dim()),
            Span::styled(
                app.extract_command.clone(),
                Style::default().fg(theme::theme().accent),
            ),
        ]),
    ]);

    if !app.extract_tail.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Last attempt:", dim())));
        for line in &app.extract_tail {
            lines.push(Line::from(Span::styled(
                format!("  {line}"),
                Style::default().fg(theme::theme().error),
            )));
        }
        if let Some(path) = &app.install_log_saved {
            lines.push(Line::from(Span::styled(
                format!("Full log saved to {}", path.display()),
                dim(),
            )));
        }
    }

    lines.extend([
        Line::from(""),
        Line::from(Span::styled(
            "Space needed on this computer: the size of the extracted data only",
            dim(),
        )),
        Line::from(Span::styled(
            "(no copy of the VM image is made - not 2x).",
            dim(),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Enter: continue   Tab: switch history / path   d: delete a history row",
            dim(),
        )),
    ]);
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_extract_dest(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Extract files"),
        Line::from(""),
        recap_line("From", &app.extract_path),
        Line::from(""),
        Line::from("Destination folder on this computer:"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.extract_dest),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    draw_completions(&mut lines, app);
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_extract_command(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Extract command"),
        Line::from(""),
        Line::from(
            "Runs as root in the appliance. Variables: $SRC, $OUT, $IMAGE_NAME, $EXTRACT_PATH",
        ),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.extract_command_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Enter: save for this VM   Ctrl-G: save for all VMs   Ctrl-D: reset   Esc: cancel",
            dim(),
        )),
        Line::from(Span::styled(
            format!("Built-in default: {DEFAULT_EXTRACT_COMMAND}"),
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

/// Host RAM line and the "above 50%" warning shared by the RAM screens.
fn ram_host_lines(app: &App, show_requirement: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let Some(total) = app.system_ram_gib else {
        return lines;
    };
    lines.push(Line::from(Span::styled(
        format!(
            "This computer has {total} GiB of RAM - 50% is {} GiB.",
            total / 2
        ),
        dim(),
    )));
    let Ok(gib) = app.memory_input.parse::<u64>() else {
        return lines;
    };
    if !app.ram_above_half(gib) {
        return lines;
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("{gib} GiB is more than 50% of this computer's {total} GiB."),
        Style::default().fg(theme::theme().error),
    )));
    if show_requirement {
        if let Some(min) = app.selected_min_ram() {
            lines.push(Line::from(Span::styled(
                format!("The selected profile needs at least {min} GiB of RAM."),
                Style::default().fg(theme::theme().error),
            )));
        }
    }
    if app.ram_confirm.is_some() {
        lines.push(Line::from(vec![
            Span::raw("Use it anyway?  "),
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" yes   "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" no"),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "Press Enter to confirm going above 50%.",
            dim(),
        )));
    }
    lines
}

fn draw_ram(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 3/16 - RAM"),
        Line::from(""),
        Line::from("How much RAM should the VM get?"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.memory_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  GiB", dim()),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "1-128 GiB. Keep it below the RAM of this computer.",
            dim(),
        )),
    ];
    lines.extend(ram_host_lines(app, true));
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_edit_memory(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Edit memory"),
        Line::from(""),
        Line::from("RAM for the VM in GiB (1-128):"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.memory_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  GiB", dim()),
        ]),
    ];
    lines.extend(ram_host_lines(app, false));
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_disk_size(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 2/16 - Disk size"),
        Line::from(""),
        Line::from("How large should the VM disk be?"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.disk_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  GiB", dim()),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "At least 6 GiB. The OS, Rust toolchain and opencode use ~5 GiB.",
            dim(),
        )),
    ];
    if let Some(free) = app.free_disk_gib {
        lines.push(Line::from(Span::styled(
            format!(
                "This computer has {free} GiB free - up to {} GiB is recommended for the VM.",
                app.recommended_disk().unwrap_or_default()
            ),
            dim(),
        )));
    }
    match app.disk_verdict() {
        Some(DiskVerdict::TooLarge) => {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "This VM does not fit on this computer - you will need to move to a new machine.",
                Style::default().fg(theme::theme().error),
            )));
        }
        Some(DiskVerdict::Tight) => {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "More than half of the free space: you won't be able to remove files using the TUI without that extra space.",
                Style::default().fg(theme::theme().warning),
            )));
            if app.storage_confirm.is_some() {
                lines.push(Line::from(vec![
                    Span::raw("Use it anyway?  "),
                    Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" yes   "),
                    Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" no"),
                ]));
            } else {
                lines.push(Line::from(Span::styled(
                    "Press Enter to confirm going above half.",
                    dim(),
                )));
            }
        }
        _ => {}
    }
    if let Some(left) = app.disk_left_gib() {
        if left < 10 {
            lines.push(Line::from(Span::styled(
                format!("Less than 10 GiB ({left} GiB) will be left on this computer - consider freeing up space on the host machine."),
                Style::default().fg(theme::theme().warning),
            )));
        }
    }
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_net_list(frame: &mut Frame, app: &App, area: Rect, title: &str) {
    let items: Vec<ListItem> = NetMode::ALL
        .iter()
        .map(|mode| ListItem::new(mode.label()))
        .collect();
    let list = List::new(items)
        .block(
            Block::default()
                .title(heading(title))
                .borders(Borders::BOTTOM)
                .border_style(dim()),
        )
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.net_index));
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_network(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![heading("Step 4/16 - Network access"), Line::from("")]),
        rows[0],
    );
    draw_net_list(frame, app, rows[1], "Network access");
}

fn draw_edit_net(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Edit connectivity"),
            Line::from(""),
            Line::from(vec![
                Span::styled("Currently selected: ", dim()),
                Span::raw(app.net_mode().label()),
            ]),
        ]),
        rows[0],
    );
    draw_net_list(frame, app, rows[1], "New connectivity");
}

fn draw_edit_menu(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Edit VM"),
            Line::from(""),
            Line::from(vec![
                Span::styled("Launch script: ", dim()),
                Span::raw(app.script_name.clone()),
            ]),
        ]),
        rows[0],
    );
    let items = vec![
        ListItem::new("Expand            - add space to the disk"),
        ListItem::new("Edit USBs         - pass USB devices through or remove them"),
        ListItem::new("Edit connectivity - change internet/LAN access"),
        ListItem::new("Edit memory       - change the RAM of the VM"),
        ListItem::new("Edit nickname     - rename the VM in the lists"),
        ListItem::new("Connect a launch script - use an existing boot script"),
        ListItem::new("Edit extract command - how files are copied out"),
        ListItem::new("Edit SSH key      - create or import an SSH key"),
        ListItem::new("Edit sudo commands - allowed sudo commands for the VM user"),
        ListItem::new("Back"),
    ];
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.edit_index));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_usb_ask(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 5/16 - USB devices"),
        Line::from(""),
        Line::from("Do you need access to specific USB devices?"),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" yes     "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" no"),
        ]),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_usb_list(frame: &mut Frame, app: &App, area: Rect, title: &str) {
    if app.usb_devices.is_empty() {
        frame.render_widget(
            Paragraph::new("No USB devices detected on this host."),
            area,
        );
        return;
    }

    let items: Vec<ListItem> = app
        .usb_devices
        .iter()
        .enumerate()
        .map(|(i, device)| {
            let mark = if app.usb_selected[i] { "[x]" } else { "[ ]" };
            ListItem::new(format!("{mark} {}", device.display()))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .title(heading(title))
                .borders(Borders::BOTTOM)
                .border_style(dim()),
        )
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.usb_cursor));
    frame.render_stateful_widget(list, area, &mut state);
}

fn draw_usb_select(frame: &mut Frame, app: &App, area: Rect) {
    draw_usb_list(frame, app, area, "Select USB devices");
}

fn draw_edit_usb(frame: &mut Frame, app: &App, area: Rect) {
    draw_usb_list(
        frame,
        app,
        area,
        "Edit USB devices - checked ones are passed through",
    );
}

fn draw_usb_sudo(frame: &mut Frame, app: &App, area: Rect) {
    let Some(prompt) = &app.usb_prompt else {
        return;
    };
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(area);
    let title = match prompt.action {
        UsbRuleAction::Install => "Install USB access rule",
        UsbRuleAction::Remove => "Remove USB access rule",
    };
    frame.render_widget(
        Paragraph::new(vec![heading(title), Line::from("")]),
        rows[0],
    );

    let command = match prompt.mode {
        SudoMode::Root => prompt.helper.display().to_string(),
        SudoMode::Cached => format!("sudo -n {}", prompt.helper.display()),
        SudoMode::Password => format!("sudo {}", prompt.helper.display()),
    };
    let mut lines = vec![
        Line::from(Span::styled("Will run:", dim())),
        Line::from(Span::styled(format!("  {command}"), accent())),
        Line::from(""),
        Line::from(vec![
            Span::styled("Why: ", bold()),
            Span::raw(match prompt.action {
                UsbRuleAction::Install => format!(
                    "it links {} to this VM's usb.rules and reloads udev, so QEMU can open the {} selected USB device(s).",
                    prompt.link.display(),
                    prompt.count
                ),
                UsbRuleAction::Remove => format!(
                    "it removes {} and reloads udev, so the USB devices go back to the host.",
                    prompt.link.display()
                ),
            }),
        ]),
        Line::from(""),
    ];
    if prompt.action == UsbRuleAction::Install {
        lines.push(Line::from(Span::styled(
            "Heads up: while the VM is running, the host cannot use those USB devices - unmount them on the host first.",
            Style::default().fg(theme::theme().warning),
        )));
        lines.push(Line::from(""));
    }
    if prompt.mode == SudoMode::Password {
        let base = Style::default().fg(theme::theme().input);
        let sel = Style::default().fg(Color::Black).bg(theme::theme().input);
        let mut spans = vec![Span::styled("sudo password: ", bold())];
        spans.extend(input_spans(&prompt.password, true, 32, base, sel));
        lines.push(Line::from(spans));
    }
    if let Some(err) = &prompt.error {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("  ! {err}"),
            Style::default().fg(theme::theme().error),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("[Enter]", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" run     "),
        Span::styled("[Esc]", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" skip (the rule stays as it is)"),
    ]));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), rows[1]);
}

fn input_spans(
    input: &TextInput,
    masked: bool,
    max: usize,
    base: Style,
    sel_style: Style,
) -> Vec<Span<'static>> {
    let chars: Vec<char> = input.value.chars().collect();
    let display: Vec<char> = if masked {
        vec!['*'; chars.len()]
    } else {
        chars
    };
    let len = display.len().min(max);

    // visual selection, or the cursor char in normal mode
    let highlight = input.selection().or_else(|| {
        if input.mode == Mode::Normal && len > 0 {
            let cursor = input.cursor.min(len - 1);
            Some((cursor, cursor + 1))
        } else {
            None
        }
    });

    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut i = 0;
    while i < len {
        let selected = highlight.map(|(a, b)| i >= a && i < b).unwrap_or(false);
        let mut run = String::new();
        while i < len {
            let sel = highlight.map(|(a, b)| i >= a && i < b).unwrap_or(false);
            if sel != selected {
                break;
            }
            run.push(display[i]);
            i += 1;
        }
        spans.push(Span::styled(run, if selected { sel_style } else { base }));
    }

    if input.mode == Mode::Insert && len < max {
        spans.push(Span::styled("_", base));
        i = len + 1;
    }
    if i < max {
        spans.push(Span::styled(" ".repeat(max - i), base));
    }
    spans
}

fn draw_account(frame: &mut Frame, app: &mut App, area: Rect) {
    const LABEL_W: usize = 16;
    const VALUE_W: usize = 20;

    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(4),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .split(area);

    frame.render_widget(
        Paragraph::new(vec![heading("Step 6/16 - Account"), Line::from("")]),
        rows[0],
    );

    for index in 0..4 {
        let y = rows[1].y + index as u16;
        if y >= rows[1].bottom() {
            break;
        }
        let row = Rect::new(rows[1].x, y, rows[1].width, 1);
        let focused = app.account_field == index;
        let pointer = if focused { "> " } else { "  " };
        let label = format!("{:<LABEL_W$}", ACCOUNT_FIELDS[index]);
        let base = Style::default().fg(theme::theme().input);
        let sel = Style::default().fg(Color::Black).bg(theme::theme().input);
        let mut spans = vec![
            Span::styled(pointer, if focused { accent() } else { dim() }),
            Span::styled(label, if focused { bold() } else { dim() }),
        ];
        match index {
            0 => spans.extend(input_spans(&app.username, false, VALUE_W, base, sel)),
            1 => spans.extend(input_spans(
                &app.password,
                !app.show_password,
                VALUE_W,
                base,
                sel,
            )),
            2 => spans.extend(input_spans(
                &app.root_password,
                !app.show_root_password,
                VALUE_W,
                base,
                sel,
            )),
            _ => spans.push(Span::styled(
                format!("{:<VALUE_W$}", if app.autologin { "yes" } else { "no" }),
                base,
            )),
        }
        if index == 1 || index == 2 {
            let shown = (index == 1 && app.show_password) || (index == 2 && app.show_root_password);
            let eye_x = row.x + 2 + LABEL_W as u16 + VALUE_W as u16 + 1;
            spans.push(Span::raw(" "));
            spans.push(Span::styled(
                "[👁]",
                Style::default().fg(if shown {
                    theme::theme().success
                } else {
                    theme::theme().muted
                }),
            ));
            app.eye_hits[index - 1] = Some(Rect::new(eye_x, y, 4, 1));
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), row);
    }

    let mode = format!("-- {} --", app.current_mode().label());
    frame.render_widget(
        Paragraph::new(Span::styled(mode, accent().add_modifier(Modifier::BOLD))),
        rows[2],
    );

    let mut error_lines = Vec::new();
    push_error(&mut error_lines, app);
    frame.render_widget(
        Paragraph::new(error_lines).wrap(Wrap { trim: false }),
        rows[3],
    );
}

fn draw_sudo_commands(frame: &mut Frame, app: &App, area: Rect) {
    let username = if app.username.value.trim().is_empty() {
        "the VM user"
    } else {
        app.username.value.trim()
    };
    let mut lines = vec![
        heading(&format!("Step 7/16 - sudo commands allowed by {username}")),
        Line::from(""),
        Line::from(Span::styled(
            "Commands this VM user may run with sudo (the user password is still required):",
            dim(),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.sudo_commands_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Comma-separated. Bare names use /usr/bin/ (default: poweroff, shutdown). Leave empty for no sudo commands.",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_edit_sudo(frame: &mut Frame, app: &App, area: Rect) {
    let username = if app.edit_sudo_user.trim().is_empty() {
        "the VM user"
    } else {
        app.edit_sudo_user.trim()
    };
    let mut lines = vec![
        heading(&format!("Edit sudo commands allowed by {username}")),
        Line::from(""),
        Line::from(Span::styled(
            "Commands this VM user may run with sudo (the user password is still required):",
            dim(),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.sudo_commands_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Comma-separated. Bare names use /usr/bin/. Leave empty for no sudo commands.",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_sidebar(frame: &mut Frame, app: &App, area: Rect) {
    let label = dim();
    let mut lines = vec![
        Line::from(Span::styled(
            "CONFIGURATION",
            accent().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];

    let size = match app.disk_gib {
        Some(gib) => format!("{gib} GiB"),
        None => format!("{}...", app.disk_input),
    };
    lines.push(Line::from(vec![
        Span::styled("VM size:    ", label),
        Span::raw(size),
    ]));
    lines.push(Line::from(vec![
        Span::styled("RAM:        ", label),
        Span::raw(format!("{} GiB", app.memory_gib.unwrap_or(4))),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Network:    ", label),
        Span::raw(app.net_mode().short()),
    ]));
    let usb = if !app.want_usb {
        "none".to_string()
    } else {
        match app.selected_usb_count() {
            0 => "none selected".to_string(),
            n => format!("{n} device(s)"),
        }
    };
    lines.push(Line::from(vec![
        Span::styled("USB:        ", label),
        Span::raw(usb),
    ]));
    lines.push(Line::from(vec![
        Span::styled("User:       ", label),
        Span::raw(app.username.value.clone()),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Auto login: ", label),
        Span::raw(if app.autologin { "yes" } else { "no" }),
    ]));
    lines.push(Line::from(vec![
        Span::styled("SSH key:    ", label),
        Span::raw(app.ssh_key.summary()),
    ]));
    lines.push(Line::from(vec![
        Span::styled("GUI tools:  ", label),
        Span::raw(if app.gui { "yes" } else { "no" }),
    ]));
    lines.push(Line::from(vec![
        Span::styled("Editor:     ", label),
        Span::raw(Editor::ALL[app.editor_index].label()),
    ]));
    let tool = app
        .tools
        .get(app.tool_index)
        .map(|tool| tool.label)
        .unwrap_or("opencode");
    lines.push(Line::from(vec![
        Span::styled("AI tool:    ", label),
        Span::raw(tool),
    ]));
    let pkg = if app.packages.is_empty() {
        "none".to_string()
    } else {
        app.packages.len().to_string()
    };
    lines.push(Line::from(vec![
        Span::styled("Packages:   ", label),
        Span::raw(pkg),
    ]));
    let script = if app.script_name.is_empty() {
        app.default_script.clone()
    } else {
        app.script_name.clone()
    };
    lines.push(Line::from(vec![
        Span::styled("Script:     ", label),
        Span::raw(script),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled("NETWORK OPTIONS", label)));
    for mode in NetMode::ALL {
        let marker = if mode == app.net_mode() { "> " } else { "  " };
        lines.push(Line::from(format!("{marker}{}", mode.short())));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(dim())
        .title(" Summary ");
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn recap_line(key: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{:<16}", key), dim()),
        Span::raw(value.to_string()),
    ])
}

fn package_line(package: &PackageCheck) -> Line<'static> {
    let (label, color) = match package.source {
        Source::Official => ("official repo", theme::theme().success),
        Source::Aur => ("AUR (yay will be installed)", theme::theme().input),
        Source::NotFound => ("not found - will be skipped", theme::theme().error),
        Source::Unknown => ("installed inside the VM", theme::theme().muted),
    };
    Line::from(vec![
        Span::styled(
            format!("  {:<24}", package.name),
            Style::default().fg(color),
        ),
        Span::styled(label, Style::default().fg(color)),
    ])
}

fn draw_git_ask(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 8/16 - Git"),
        Line::from(""),
        Line::from("Do you want to use git in the VM?"),
        Line::from(""),
    ];
    if app.git_config_prompt {
        lines.push(Line::from(vec![
            Span::raw("  git: "),
            Span::styled("yes", accent().add_modifier(Modifier::BOLD)),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(
            "Import your global git config (~/.gitconfig) into the VM?",
        ));
        lines.push(Line::from(""));
    }
    if app.git_ssh_prompt {
        lines.push(Line::from(vec![
            Span::raw("  git: "),
            Span::styled("yes", accent().add_modifier(Modifier::BOLD)),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(
            "Install openssh for pulling and pushing via SSH?",
        ));
        lines.push(Line::from(""));
    }
    lines.push(Line::from(vec![
        Span::raw("  "),
        Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" yes     "),
        Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" no"),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "git is installed on every VM; the config is copied into your home folder.",
        dim(),
    )));
    if let Some(warning) = &app.git_config_warning {
        lines.push(Line::from(Span::styled(
            warning.clone(),
            Style::default().fg(theme::theme().warning),
        )));
    }
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_ssh_key(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(1),
        Constraint::Length(5),
    ])
    .split(area);

    let title = match app.ssh_key_origin {
        crate::app::SshKeyOrigin::Wizard => "Step 9/16 - SSH key",
        crate::app::SshKeyOrigin::Edit => "Edit SSH key",
        crate::app::SshKeyOrigin::Defaults => "Default: SSH key",
    };
    frame.render_widget(
        Paragraph::new(vec![
            heading(title),
            Line::from(""),
            Line::from(Span::styled(
                "Pick an SSH key for the VM user. Private keys are never shown.",
                dim(),
            )),
        ]),
        rows[0],
    );

    let mut items = vec![
        ListItem::new("None              - do not add an SSH key"),
        ListItem::new("Create            - generate a new ed25519 key in the VM"),
    ];
    let home = app.ssh_home_dir();
    for entry in &app.ssh_key_entries {
        let comment = entry.comment.as_deref().unwrap_or("no comment");
        let path = host::display_path(&entry.path, &home);
        items.push(ListItem::new(format!(
            "{:<17} {:<11} {}   {}",
            entry.name,
            entry.source.label(),
            comment,
            path
        )));
    }

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::BOTTOM)
                .border_style(dim()),
        )
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.ssh_key_index));
    frame.render_stateful_widget(list, rows[1], &mut state);

    let mut help: Vec<Line> = Vec::new();
    help.push(Line::from(Span::styled(
        format!(
            "Keys: {} and the silicon-box library (n: new key).",
            host::display_path(&home.join(".ssh"), &home)
        ),
        dim(),
    )));
    if let Some(warning) = &app.ssh_key_warning {
        help.push(Line::from(Span::styled(
            warning.clone(),
            Style::default().fg(theme::theme().warning),
        )));
    }
    push_error(&mut help, app);
    frame.render_widget(Paragraph::new(help).wrap(Wrap { trim: false }), rows[2]);
}

fn draw_gui_ask(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 10/16 - GUI application"),
        Line::from(""),
        Line::from("Do you plan on making a GUI application?"),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" yes     "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" no"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "If yes, Weston Headless is recommended for headless testing with screenshots:",
            dim(),
        )),
        Line::from(Span::styled(
            "  weston --backend=headless-backend.so     (installs weston + mesa)",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_editor_ask(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Step 11/16 - Editor"),
            Line::from(""),
            Line::from("Which editor should the VM get?"),
        ]),
        rows[0],
    );
    let items: Vec<ListItem> = Editor::ALL
        .iter()
        .map(|editor| ListItem::new(editor.label()))
        .collect();
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.editor_index));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_tool_select(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Step 12/16 - AI coding tool"),
            Line::from(""),
            Line::from(Span::styled(
                if app.tools_loading {
                    "Checking which tools are available in pacman/AUR..."
                } else {
                    "Unavailable tools can still be selected - the installer skips them if they fail."
                },
                dim(),
            )),
        ]),
        rows[0],
    );

    let items: Vec<ListItem> = app
        .tools
        .iter()
        .map(|tool| {
            let source = match tool.source {
                Source::Official => "repo",
                Source::Aur => "AUR",
                Source::Unknown => "custom",
                Source::NotFound => "not found",
            };
            let item = ListItem::new(format!("{:<24} {} ({source})", tool.label, tool.package));
            if tool.available {
                item
            } else {
                item.style(Style::default().fg(theme::theme().error))
            }
        })
        .collect();
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.tool_index));
    frame.render_stateful_widget(list, rows[1], &mut state);

    if let Some(tool) = app.tools.get(app.tool_index) {
        if !tool.available && !app.tools_loading {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    format!(
                        "{} was not found - open an issue: https://github.com/YuseiRun/silicon-box/issues",
                        tool.package
                    ),
                    Style::default().fg(theme::theme().input),
                )))
                .wrap(Wrap { trim: false }),
                rows[2],
            );
        }
    }
}

fn draw_tool_add(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Add an AI coding tool"),
        Line::from(""),
        Line::from("Package name to install in the VM (pacman or AUR):"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.tool_add_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "If it cannot be installed inside the VM it is skipped with a warning.",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_packages(frame: &mut Frame, app: &App, area: Rect) {
    let lines = vec![
        heading("Step 13/16 - Packages"),
        Line::from(""),
        Line::from("Extra packages to install (comma separated, optional):"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.packages_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "They are installed inside the VM: pacman first, then the AUR.",
            dim(),
        )),
        Line::from(Span::styled("Enter: continue (empty = skip)", dim())),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_cache_ask(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 14/16 - Cache cleanup"),
        Line::from(""),
        Line::from("Clean up the unused yay/pacman cache to free space?"),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" yes (recommended)     "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" no     "),
            Span::styled("[d]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" don't ask again"),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Removes cached packages and the yay build folder inside the VM, not on this computer.",
            dim(),
        )),
        Line::from(Span::styled(
            "\"Don't ask again\" always cleans and can be reset in Settings.",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_filename(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 15/16 - Launch script"),
        Line::from(""),
        Line::from("Name of the script that will boot the VM:"),
        Line::from(""),
    ];

    if app.script_name.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(app.default_script.clone(), dim()),
            Span::styled("_", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled("  (default)", dim()),
        ]));
    } else {
        lines.push(Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.script_name),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Type to replace the default, Enter to accept.",
        dim(),
    )));
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_nickname(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Step 16/16 - Nickname"),
        Line::from(""),
        Line::from("Nickname shown in the VM lists:"),
        Line::from(""),
    ];
    if app.nickname_input.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(app.script_name.trim_end_matches(".sh").to_string(), dim()),
            Span::styled("_", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled("  (default: launch script name)", dim()),
        ]));
    } else {
        lines.push(Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.nickname_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    }
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_edit_nickname(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Edit nickname"),
        Line::from(""),
        Line::from("Nickname shown in the VM lists:"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.nickname_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_connect_script(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).split(area);
    frame.render_widget(
        Paragraph::new(vec![
            heading("Connect a launch script"),
            Line::from(""),
            Line::from(Span::styled("Boot scripts found in the VM folder:", dim())),
        ]),
        rows[0],
    );

    if app.scripts.is_empty() {
        frame.render_widget(
            Paragraph::new(
                "No boot script found here - create one first (e.g. via Edit -> Edit memory).",
            )
            .wrap(Wrap { trim: false }),
            rows[1],
        );
        return;
    }

    let items: Vec<ListItem> = app
        .scripts
        .iter()
        .map(|name| ListItem::new(name.clone()))
        .collect();
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.script_cursor));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_delete_vm(frame: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(3), Constraint::Min(1)]).split(area);
    let name = app.selected_vm_name();
    frame.render_widget(
        Paragraph::new(vec![
            heading("Delete VM"),
            Line::from(""),
            Line::from(
                app.found_vm
                    .as_ref()
                    .map(|(path, _)| path.display().to_string())
                    .unwrap_or_default(),
            ),
        ]),
        rows[0],
    );

    let items = vec![
        ListItem::new("Remove from Silicon-box (keep the files)"),
        ListItem::new(format!("Delete all files associated with {name}")),
        ListItem::new("Back"),
    ];
    let list = List::new(items)
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(theme::theme().accent)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    let mut state = ListState::default().with_selected(Some(app.delete_index));
    frame.render_stateful_widget(list, rows[1], &mut state);
}

fn draw_duplicate_confirm(frame: &mut Frame, app: &App, area: Rect) {
    let name = app.selected_vm_name();
    let gib = app.duplicate_gib.unwrap_or_default();
    let free = app.free_disk_gib.unwrap_or_default();
    let mut lines = vec![
        heading("Duplicate VM"),
        Line::from(""),
        Line::from(format!("Copy {name} ({gib} GiB)?")),
        Line::from(Span::styled(
            format!("This computer has {free} GiB free."),
            dim(),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "More than half of the free space: you won't be able to remove files using the TUI without that extra space.",
            Style::default().fg(theme::theme().warning),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" yes     "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" no"),
        ]),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_duplicate_name(frame: &mut Frame, app: &App, area: Rect) {
    let mut lines = vec![
        heading("Duplicate VM"),
        Line::from(""),
        Line::from("Name for the new VM:"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  > ", accent()),
            Span::styled(
                format!("{}_", app.duplicate_name_input),
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "The disk and scripts are copied into a folder named after the VM.",
            dim(),
        )),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_update_rules_confirm(frame: &mut Frame, app: &App, area: Rect) {
    let count = app.vms.iter().filter(|vm| vm.exists()).count();
    let mut lines = vec![
        heading("Update VM rules"),
        Line::from(""),
        Line::from(format!(
            "Harden the account, sudo and firewall rules of {count} existing VM(s) offline?"
        )),
        Line::from(""),
        Line::from(Span::styled(
            "This could cause issues within already created VMs. Please confirm you want to continue.",
            Style::default().fg(theme::theme().warning),
        )),
        Line::from(Span::styled(
            "The VMs are updated from the Arch ISO appliance and are never booted.",
            dim(),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" yes     "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" no"),
        ]),
    ];
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_confirm_delete(frame: &mut Frame, app: &App, area: Rect) {
    let name = app.selected_vm_name();
    let mut lines = vec![heading("Are you sure?"), Line::from("")];
    if app.delete_files {
        lines.push(Line::from(format!("Delete {name} and all of its files?")));
        if let Some((path, _)) = &app.found_vm {
            lines.push(Line::from(Span::styled(
                format!("{} and the files next to it", path.display()),
                dim(),
            )));
        }
        lines.push(Line::from(Span::styled(
            "This cannot be undone.",
            Style::default().fg(theme::theme().error),
        )));
    } else {
        lines.push(Line::from(format!("Remove {name} from Silicon-box?")));
        lines.push(Line::from(Span::styled(
            "Only the list entry is removed, the files stay on disk.",
            dim(),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" yes     "),
        Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" no"),
    ]));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_confirm(frame: &mut Frame, app: &App, area: Rect) {
    let disk = format!(
        "{} GiB  ({})",
        app.disk_gib.unwrap_or(10),
        app.wizard_disk_name()
    );
    let disk = match (app.free_disk_gib, app.disk_gib) {
        (Some(free), Some(gib)) if free.saturating_sub(gib) < 10 => {
            format!("{disk} - less than 10 GiB will be left on the host")
        }
        _ => disk,
    };
    let mut lines = vec![
        heading("Ready to build"),
        Line::from(""),
        recap_line("Folder", &app.wizard_vm_dir().display().to_string()),
        recap_line("Disk", &disk),
        recap_line("RAM", &format!("{} GiB", app.memory_gib.unwrap_or(4))),
        recap_line("Network", app.net_mode().label()),
    ];

    let selected = app.selected_usbs();
    if selected.is_empty() {
        lines.push(recap_line("USB", "none"));
    } else {
        for (i, device) in selected.iter().enumerate() {
            lines.push(recap_line(
                if i == 0 { "USB" } else { "" },
                &device.display(),
            ));
        }
    }

    lines.push(recap_line("User", &app.username.value));
    lines.push(recap_line(
        "User password",
        &mask(&app.password.value, false),
    ));
    lines.push(recap_line(
        "Root password",
        &mask(&app.root_password.value, false),
    ));
    lines.push(recap_line(
        "Auto login",
        if app.autologin { "yes" } else { "no" },
    ));
    let git = if !app.git {
        "no".to_string()
    } else {
        let mut text = if app.git_import_config && app.git_config.is_some() {
            "yes (global config imported)".to_string()
        } else if app.git_config_warning.is_some() {
            "yes (config not sent - use Inject)".to_string()
        } else {
            "yes".to_string()
        };
        if app.git_ssh {
            text.push_str(", openssh");
        }
        text
    };
    lines.push(recap_line("Git", &git));
    lines.push(recap_line("SSH key", &app.ssh_key.summary()));
    let cache = if !app.clean_cache {
        "no".to_string()
    } else if app.cache_prompt_skip {
        "yes (always)".to_string()
    } else {
        "yes".to_string()
    };
    lines.push(recap_line("Cache cleanup", &cache));
    lines.push(recap_line(
        "GUI tools",
        if app.gui {
            "yes (weston headless)"
        } else {
            "no"
        },
    ));
    lines.push(recap_line("Editor", Editor::ALL[app.editor_index].label()));
    let tool = app
        .tools
        .get(app.tool_index)
        .map(|tool| tool.label)
        .unwrap_or("opencode");
    lines.push(recap_line("AI tool", tool));
    let nickname = if app.nickname_input.trim().is_empty() {
        app.script_name.trim_end_matches(".sh").to_string()
    } else {
        app.nickname_input.clone()
    };
    lines.push(recap_line("Nickname", &nickname));
    lines.push(recap_line("Launch script", &app.script_name));
    lines.push(Line::from(""));
    if app.packages.is_empty() {
        lines.push(recap_line("Packages", "none"));
    } else {
        lines.push(Line::from(Span::styled(
            format!("{:<16}", "Packages"),
            dim(),
        )));
        for package in &app.packages {
            lines.push(package_line(package));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("Enter", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" = create the VM now    "),
        Span::styled("s", accent().add_modifier(Modifier::BOLD)),
        Span::raw(" = only save the scripts"),
    ]));
    if let Some(warning) = &app.git_config_warning {
        lines.push(Line::from(Span::styled(
            warning.clone(),
            Style::default().fg(theme::theme().warning),
        )));
    }
    push_error(&mut lines, app);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn draw_installing(frame: &mut Frame, app: &App, area: Rect) {
    let current = app.install.as_ref().map(|state| state.current).unwrap_or(0);
    let stages: &[&str] = app
        .install
        .as_ref()
        .map(|state| state.job.stages())
        .unwrap_or_else(|| Job::Install.stages());
    let log: &[String] = app
        .install
        .as_ref()
        .map(|state| state.log.as_slice())
        .unwrap_or_default();

    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(stages.len() as u16 + 2),
        Constraint::Min(5),
    ])
    .split(area);

    let ratio = (current as f64 / (stages.len() - 1) as f64).min(1.0);
    let spinning = app
        .install
        .as_ref()
        .map(|state| state.result.is_none())
        .unwrap_or(true);
    let spinner = if spinning {
        const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        Some(FRAMES[(millis / 100) as usize % FRAMES.len()])
    } else {
        None
    };

    let gauge = Gauge::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(accent())
                .title(" Progress "),
        )
        .gauge_style(
            Style::default()
                .fg(theme::theme().accent)
                .bg(Color::Black)
                .add_modifier(Modifier::BOLD),
        )
        .ratio(ratio)
        .label(Span::styled(
            match spinner {
                Some(frame) => format!("{:.0}%  {frame}", ratio * 100.0),
                None => format!("{:.0}%", ratio * 100.0),
            },
            Style::default().add_modifier(Modifier::BOLD),
        ));
    frame.render_widget(gauge, rows[0]);

    let mut stage_lines = Vec::new();
    for (i, name) in stages.iter().enumerate() {
        let (mark, style) = if i < current {
            ("[x]", Style::default().fg(theme::theme().success))
        } else if i == current {
            (
                ">>>",
                Style::default()
                    .fg(theme::theme().input)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            ("[ ]", dim())
        };
        stage_lines.push(Line::from(vec![
            Span::raw(format!(" {mark} ")),
            Span::styled(*name, style),
        ]));
    }
    frame.render_widget(
        Paragraph::new(stage_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(dim())
                .title(" Install steps "),
        ),
        rows[1],
    );

    let inner_height = rows[2].height.saturating_sub(2) as usize;
    let start = log.len().saturating_sub(inner_height);
    let log_lines: Vec<Line> = log[start..]
        .iter()
        .map(|line| Line::from(Span::styled(line.clone(), dim())))
        .collect();
    let stoppable = app
        .install
        .as_ref()
        .is_some_and(|state| matches!(state.job, Job::Extract | Job::Inject));
    frame.render_widget(
        Paragraph::new(log_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(dim())
                .title(if stoppable {
                    " Log (k: stop) "
                } else {
                    " Log "
                }),
        ),
        rows[2],
    );

    if app.quit_confirm {
        let operation = app
            .install
            .as_ref()
            .map(|state| state.job.operation())
            .unwrap_or("a VM task");
        draw_toast(
            frame,
            area,
            "Quit?",
            vec![
                Line::from(format!("Silicon Box is currently executing: {operation}")),
                Line::from("Press ctrl+c again to kill the current process and application"),
            ],
            Line::from(Span::styled(
                "[Ctrl+C] kill and quit   [any other key] keep going",
                dim(),
            )),
        );
    }
}

fn draw_done(frame: &mut Frame, app: &App, area: Rect) {
    let result = app.install.as_ref().and_then(|state| state.result.as_ref());
    let job = app
        .install
        .as_ref()
        .map(|state| state.job)
        .unwrap_or(Job::Install);
    let mut lines = Vec::new();

    match result {
        Some(Ok(())) => {
            lines.push(Line::from(Span::styled(
                job.success_title(),
                Style::default()
                    .fg(theme::theme().success)
                    .add_modifier(Modifier::BOLD),
            )));
            if job == Job::Install {
                lines.push(Line::from(""));
                lines.push(Line::from(vec![
                    Span::styled("Boot it with: ", dim()),
                    Span::styled(
                        format!("./{}", app.wizard_launch_script()),
                        accent().add_modifier(Modifier::BOLD),
                    ),
                ]));
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Login",
                    accent().add_modifier(Modifier::BOLD),
                )));
                lines.push(recap_line("User", &app.username.value));
                lines.push(recap_line("User password", &app.password.value));
                lines.push(recap_line("Root password", &app.root_password.value));
                lines.push(recap_line(
                    "Auto login",
                    if app.autologin { "yes" } else { "no" },
                ));
            } else if job == Job::Extract {
                lines.push(Line::from(""));
                lines.push(recap_line("From", &app.extract_path));
                lines.push(recap_line("To", &app.extract_dest));
            } else if job == Job::Inject {
                lines.push(Line::from(""));
                lines.push(recap_line("To", &app.inject_dest));
            } else if job == Job::EditNet {
                lines.push(Line::from(""));
                lines.push(recap_line("Network", app.net_mode().label()));
            } else if job == Job::EditSsh {
                lines.push(Line::from(""));
                lines.push(recap_line("SSH key", &app.ssh_key.summary()));
            } else if job == Job::EditSudo {
                lines.push(Line::from(""));
                lines.push(recap_line("Sudo commands", &app.sudo_commands_input));
            } else if job == Job::UpdateIso {
                lines.push(Line::from(""));
                lines.push(recap_line(
                    "ISO",
                    &app.iso_dir.join(generate::ISO_NAME).display().to_string(),
                ));
            } else if let Some((path, size)) = &app.found_vm {
                lines.push(Line::from(""));
                lines.push(recap_line(
                    "Disk",
                    &format!("{} ({} GiB)", path.display(), size >> 30),
                ));
            }
        }
        Some(Err(err)) => {
            let title = match job {
                Job::Install => "VM creation failed",
                Job::Expand => "Expand failed",
                Job::EditNet => "Connectivity update failed",
                Job::EditSsh => "SSH key update failed",
                Job::EditSudo => "Sudo commands update failed",
                Job::Extract => "Extract failed",
                Job::Inject => "Inject failed",
                Job::UpdateIso => "ISO update failed",
                Job::UpdateRules => "VM rules update failed",
            };
            lines.push(Line::from(Span::styled(
                title,
                Style::default()
                    .fg(theme::theme().error)
                    .add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(err.clone()));
            if job == Job::Install {
                if app.install_disk_removed {
                    lines.push(Line::from(Span::styled(
                        "The incomplete VM disk was removed.",
                        dim(),
                    )));
                }
                if let Some(path) = &app.install_log_saved {
                    lines.push(recap_line("Log", &path.display().to_string()));
                }
            }
            if job == Job::Extract {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!(
                        "Could not extract at {}. Ask AI to extract it - this application cannot do it at this point.",
                        app.extract_path
                    ),
                    Style::default().fg(theme::theme().input),
                )));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled("Last log lines:", dim())));
            if let Some(state) = &app.install {
                for line in state.log.iter().rev().take(8).rev() {
                    lines.push(Line::from(Span::styled(line.clone(), dim())));
                }
            }
            if app.confirm_delete_scripts {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    "Delete the generated scripts?",
                    Style::default()
                        .fg(theme::theme().input)
                        .add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(vec![
                    Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" delete them     "),
                    Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
                    Span::raw(" keep them"),
                ]));
            }
        }
        None => {
            let text = app
                .notice
                .clone()
                .unwrap_or_else(|| "Scripts generated.".to_string());
            lines.push(Line::from(Span::styled(
                text,
                Style::default()
                    .fg(theme::theme().success)
                    .add_modifier(Modifier::BOLD),
            )));
        }
    }

    lines.push(Line::from(""));
    if let Some(notice) = &app.notice {
        lines.push(Line::from(Span::styled(
            notice.clone(),
            Style::default().fg(theme::theme().success),
        )));
        lines.push(Line::from(""));
    }
    if let Some(warning) = &app.git_config_warning {
        lines.push(Line::from(Span::styled(
            warning.clone(),
            Style::default().fg(theme::theme().warning),
        )));
        lines.push(Line::from(""));
    }
    if let Some(old) = &app.iso_removal_prompt {
        lines.push(Line::from(Span::styled(
            format!("Remove the old ISO {}?", old.display()),
            Style::default()
                .fg(theme::theme().input)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(vec![
            Span::styled("[y]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" delete it     "),
            Span::styled("[n]", accent().add_modifier(Modifier::BOLD)),
            Span::raw(" keep it (it will not be used again)"),
        ]));
        lines.push(Line::from(""));
    }
    if let Some(files) = &app.generated {
        for file in files {
            lines.push(Line::from(format!("  {}", file.display())));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        if app.confirm_delete_scripts {
            "y/n: answer the question above"
        } else {
            "Esc: exit   any other key: back to the menu"
        },
        dim(),
    )));

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{App, InstallState, Job, Step},
        usb::UsbDevice,
    };
    use ratatui::{Terminal, backend::TestBackend};
    use std::sync::mpsc;

    fn app_at(step: Step) -> App {
        let mut app = App::new(vec![UsbDevice {
            vendor: "045e".into(),
            product: "02c4".into(),
            name: "Kinect".into(),
            bus: "4".into(),
            port: "6".into(),
            speed: "5000".into(),
        }]);
        app.step = step;
        app.disk_gib = Some(10);
        app
    }

    fn render(app: &mut App) -> String {
        let backend = TestBackend::new(100, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let area = buffer.area;
        let mut text = String::new();
        for y in 0..area.height {
            for x in 0..area.width {
                if let Some(cell) = buffer.cell((x, y)) {
                    text.push_str(cell.symbol());
                }
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn wizard_steps_render() {
        for step in [
            Step::DiskSize,
            Step::RamSize,
            Step::Network,
            Step::UsbAsk,
            Step::UsbSelect,
            Step::Account,
            Step::SudoCommands,
            Step::SshKey,
            Step::GuiAsk,
            Step::EditorAsk,
            Step::ToolSelect,
            Step::ToolAdd,
            Step::Packages,
            Step::CacheAsk,
            Step::FileName,
            Step::Confirm,
            Step::EditMenu,
            Step::EditUsb,
            Step::EditNet,
            Step::EditMemory,
            Step::ImportPath,
            Step::RelinkPath,
            Step::ExtractPath,
            Step::ExtractDest,
            Step::ExtractCommand,
            Step::InjectPaths,
            Step::InjectDest,
            Step::Nickname,
            Step::EditNickname,
            Step::EditSudo,
        ] {
            let mut app = app_at(step);
            let text = render(&mut app);
            assert!(text.contains("██"), "{step:?} missing logo");
            assert!(text.contains("CONFIGURATION"), "{step:?} missing sidebar");
        }
    }

    #[test]
    fn sudo_screens_render_commands_and_username() {
        let mut app = app_at(Step::SudoCommands);
        app.username = crate::input::TextInput::new("alice");
        app.sudo_commands_input = "poweroff, shutdown".into();
        let text = render(&mut app);
        assert!(text.contains("Step 7/16 - sudo commands allowed by alice"));
        assert!(text.contains("poweroff, shutdown_"));
        assert!(text.contains("password is still required"));

        app.step = Step::EditSudo;
        app.edit_sudo_user = "bob".into();
        app.sudo_commands_input = "/usr/bin/poweroff".into();
        let text = render(&mut app);
        assert!(text.contains("Edit sudo commands allowed by bob"));
        assert!(text.contains("/usr/bin/poweroff_"));

        // empty username has a readable fallback
        app.edit_sudo_user.clear();
        let text = render(&mut app);
        assert!(text.contains("Edit sudo commands allowed by the VM user"));
    }

    #[test]
    fn usb_sudo_screen_shows_the_command_and_warning() {
        use crate::app::{SudoMode, UsbRuleAction, UsbRulePrompt};
        use crate::input::TextInput;

        let mut app = app_at(Step::UsbSudo);
        app.usb_prompt = Some(UsbRulePrompt {
            helper: std::path::PathBuf::from("/vms/drobo/install-usb-rules.sh"),
            link: std::path::PathBuf::from("/etc/udev/rules.d/99-silicon-box-drobo.rules"),
            count: 2,
            action: UsbRuleAction::Install,
            mode: SudoMode::Password,
            password: TextInput::new("hunter2"),
            error: None,
            sudo: "sudo".into(),
        });
        let text = render(&mut app);
        assert!(text.contains("Install USB access rule"));
        assert!(text.contains("sudo /vms/drobo/install-usb-rules.sh"));
        assert!(text.contains("host cannot use those USB devices"));
        assert!(text.contains("*******"));
        assert!(!text.contains("hunter2"));
    }

    #[test]
    fn progress_screen_renders() {
        let mut app = app_at(Step::Installing);
        let (_tx, rx) = mpsc::channel();
        app.install = Some(InstallState {
            job: Job::Install,
            current: 4,
            log: vec!["### [guest] pacstrap".into()],
            rx,
            result: None,
            pid: Default::default(),
        });
        let text = render(&mut app);
        assert!(text.contains("Progress"));
        assert!(text.contains("Installing the base system"));
        assert!(text.contains("### [guest] pacstrap"));
    }

    #[test]
    fn done_screen_shows_credentials() {
        let mut app = app_at(Step::Done);
        app.username = crate::input::TextInput::new("sibox");
        app.password = crate::input::TextInput::new("hunter2");
        let (_tx, rx) = mpsc::channel();
        app.install = Some(InstallState {
            job: Job::Install,
            current: 8,
            log: vec![],
            rx,
            result: Some(Ok(())),
            pid: Default::default(),
        });
        let text = render(&mut app);
        assert!(text.contains("VM created successfully"));
        assert!(text.contains("sibox"));
    }

    #[test]
    fn start_and_expand_render() {
        let mut app = app_at(Step::Start);
        let text = render(&mut app);
        assert!(text.contains("New"));
        assert!(text.contains("List"));
        assert!(text.contains("Settings"));

        let mut app = app_at(Step::EditMenu);
        let text = render(&mut app);
        assert!(text.contains("Expand"));
        assert!(text.contains("Edit USBs"));
        assert!(text.contains("Edit connectivity"));

        let mut app = app_at(Step::ExpandSize);
        app.found_vm = Some((std::path::PathBuf::from("vm.qcow2"), 7 << 30));
        app.expand_input = "20".into();
        let text = render(&mut app);
        assert!(text.contains("Current size"));
        assert!(text.contains("7 GiB"));
        assert!(text.contains("20_"));
    }

    #[test]
    fn menu_steps_render() {
        for step in [
            Step::List,
            Step::Settings,
            Step::Updates,
            Step::VmMenu,
            Step::DeleteVm,
            Step::ConfirmDelete,
            Step::DuplicateConfirm,
            Step::DuplicateName,
            Step::UpdateRulesConfirm,
            Step::Defaults,
            Step::DefaultEdit,
            Step::ConnectScript,
            Step::Themes,
            Step::Profiles,
            Step::ProfileSelect,
            Step::ProfileName,
            Step::ProfileConflict,
        ] {
            let mut app = app_at(step);
            app.vms.clear();
            let text = render(&mut app);
            assert!(text.contains("██"), "{step:?} missing logo");
        }
    }

    #[test]
    fn duplicate_and_update_rules_screens_render() {
        let mut app = app_at(Step::List);
        let disk = std::env::temp_dir().join(format!(
            "silicon-box-ui-duplicate-{}.qcow2",
            std::process::id()
        ));
        std::fs::write(&disk, "x").unwrap();
        app.found_vm = Some((disk.clone(), 7 << 30));
        app.duplicate_gib = Some(7);
        app.free_disk_gib = Some(8);
        app.vms = vec![crate::registry::VmRecord {
            id: 1,
            name: "demo".into(),
            path: disk.clone(),
        }];
        app.selected_vm = Some(1);
        let text = render(&mut app);
        assert!(text.contains("Update VM rules"));
        assert!(text.contains("harden existing VMs"));

        app.step = Step::VmMenu;
        let text = render(&mut app);
        assert!(text.contains("Duplicate - copy the VM and its scripts under a new name"));

        app.step = Step::DuplicateConfirm;
        let text = render(&mut app);
        assert!(text.contains("Copy demo (7 GiB)?"));
        assert!(text.contains("8 GiB free"));

        app.step = Step::DuplicateName;
        app.duplicate_name_input = "copy".into();
        let text = render(&mut app);
        assert!(text.contains("> copy_"));

        app.step = Step::UpdateRulesConfirm;
        let text = render(&mut app);
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("This could cause issues within already created VMs. Please confirm")
        );
        assert!(flat.contains("you want to continue."));

        // progress and failure titles for the update-rules job
        let (_tx, rx) = mpsc::channel();
        app.step = Step::Installing;
        app.install = Some(InstallState {
            job: Job::UpdateRules,
            current: 1,
            log: vec![">> booting the appliance VM".into()],
            rx,
            result: None,
            pid: Default::default(),
        });
        assert!(render(&mut app).contains("updating VM rules"));
        let _ = std::fs::remove_file(&disk);
    }

    #[test]
    fn settings_shows_the_profile_stats_toggle() {
        let mut app = app_at(Step::Settings);
        let text = render(&mut app);
        assert!(text.contains("Profile stats: min"));
        app.stats_mode = crate::profiles::Variant::Recommended;
        let text = render(&mut app);
        assert!(text.contains("Profile stats: recommended"));
    }

    #[test]
    fn ram_step_warns_above_half_the_host_ram() {
        let mut app = app_at(Step::RamSize);
        app.system_ram_gib = Some(8);
        app.memory_input = "6".into();
        let text = render(&mut app);
        assert!(text.contains("50% is 4 GiB"));
        assert!(text.contains("more than 50%"));
        assert!(text.contains("Press Enter to confirm"));

        app.ram_confirm = Some(6);
        let text = render(&mut app);
        assert!(text.contains("Use it anyway?"));
        assert!(text.contains("[y]"));
    }

    #[test]
    fn git_step_renders_both_questions() {
        let mut app = app_at(Step::GitAsk);
        let text = render(&mut app);
        assert!(text.contains("use git in the VM"));
        assert!(!text.contains("Import your global"));

        app.git_config_prompt = true;
        let text = render(&mut app);
        assert!(text.contains("Import your global git config"));

        app.git_config_prompt = false;
        app.git_ssh_prompt = true;
        let text = render(&mut app);
        assert!(text.contains("openssh for pulling"));
    }

    #[test]
    fn cache_prompt_and_settings_state_render() {
        let mut app = app_at(Step::CacheAsk);
        let text = render(&mut app);
        assert!(text.contains("yes (recommended)"));
        assert!(text.contains("don't ask again"));

        let mut app = app_at(Step::Settings);
        assert!(render(&mut app).contains("Cache cleanup prompt: ask"));
        app.cache_prompt_skip = true;
        assert!(render(&mut app).contains("don't ask (always clean)"));
    }

    #[test]
    fn ssh_key_screen_renders_choices_without_key_material() {
        let mut app = app_at(Step::SshKey);
        app.ssh_home = Some(std::path::PathBuf::from("/home/me"));
        app.ssh_key_entries = vec![crate::host::SshKeyEntry {
            name: "id_ed25519".into(),
            path: std::path::PathBuf::from("/home/me/.ssh/id_ed25519"),
            public_path: None,
            comment: Some("me@laptop".into()),
            source: crate::host::SshKeySource::Host,
        }];
        app.ssh_key_index = 2;
        let text = render(&mut app);
        assert!(text.contains("Step 9/16 - SSH key"));
        assert!(text.contains("None"));
        assert!(text.contains("Create"));
        assert!(text.contains("id_ed25519"));
        assert!(text.contains("this machine"));
        assert!(text.contains("me@laptop"));
        assert!(text.contains("~/.ssh/id_ed25519"));
        assert!(text.contains("Keys: ~/.ssh"));
        assert!(!text.contains("PRIVATE KEY"));

        app.ssh_key_origin = crate::app::SshKeyOrigin::Edit;
        app.ssh_key_warning = Some("Saved SSH key is gone".into());
        app.error = Some("ssh-keygen failed".into());
        let text = render(&mut app);
        assert!(text.contains("Edit SSH key"));
        assert!(text.contains("Saved SSH key is gone"));
        assert!(text.contains("ssh-keygen failed"));

        app.ssh_key_origin = crate::app::SshKeyOrigin::Defaults;
        let text = render(&mut app);
        assert!(text.contains("Default: SSH key"));
    }

    #[test]
    fn ssh_default_is_shown_in_defaults_and_confirm() {
        let mut temp = crate::app::testing::temp_app("ui-ssh-default");
        let app = &mut temp.app;
        app.step = Step::Defaults;
        app.registry
            .as_ref()
            .unwrap()
            .set_setting("default_ssh_key", "create")
            .unwrap();
        let text = render(app);
        assert!(text.contains("SSH key"));
        assert!(text.contains("Create a new key in the VM"));

        app.registry
            .as_ref()
            .unwrap()
            .set_setting("default_ssh_key", "import:/keys/deploy")
            .unwrap();
        let text = render(app);
        assert!(text.contains("Import /keys/deploy"));

        let mut app = app_at(Step::Confirm);
        app.ssh_key = crate::app::SshKeyChoice::Create;
        let text = render(&mut app);
        assert!(text.contains("create a new key in the VM"));

        let mut app = app_at(Step::EditMenu);
        let text = render(&mut app);
        assert!(text.contains("Edit SSH key"));
    }

    #[test]
    fn confirm_recaps_git_and_its_warning() {
        let mut app = app_at(Step::Confirm);
        app.git = true;
        app.git_import_config = true;
        app.git_config = Some("[user]\n\tname = Test\n".into());
        let text = render(&mut app);
        assert!(text.contains("global config imported"));
        assert!(text.contains("Cache cleanup"));

        app.git_ssh = true;
        let text = render(&mut app);
        assert!(text.contains("global config imported), openssh"));

        app.git_config = None;
        app.git_config_warning = Some("Git config wasn't sent - use Inject to add it.".into());
        let text = render(&mut app);
        assert!(text.contains("use Inject"));

        app.free_disk_gib = Some(20);
        app.disk_gib = Some(15);
        let text = render(&mut app);
        assert!(text.contains("less than 10 GiB will be left"));
    }

    #[test]
    fn disk_step_shows_free_space_and_warnings() {
        let mut app = app_at(Step::DiskSize);
        app.free_disk_gib = Some(27);
        app.disk_input = "10".into();
        let text = render(&mut app);
        assert!(text.contains("27 GiB free"));
        assert!(text.contains("up to 13 GiB is recommended"));

        // tight: ask first
        app.disk_input = "20".into();
        let text = render(&mut app);
        assert!(text.contains("More than half of the free space"));
        assert!(text.contains("Press Enter to confirm"));
        app.storage_confirm = Some(20);
        let text = render(&mut app);
        assert!(text.contains("Use it anyway?"));

        // too large: blocked, plus the free-up-space advice
        app.storage_confirm = None;
        app.disk_input = "30".into();
        let text = render(&mut app);
        assert!(text.contains("does not fit"));
        assert!(text.contains("freeing up space"));
    }

    #[test]
    fn profile_screens_render() {
        let mut app = app_at(Step::Profiles);
        app.profiles = vec![crate::registry::ProfileRecord {
            id: 1,
            name: "Rust (min)".into(),
        }];
        let text = render(&mut app);
        assert!(text.contains("Generic Default"));
        assert!(text.contains("Name"));
        assert!(text.contains("Profile"));
        assert!(text.contains("Storage"));
        assert!(text.contains("Packages"));
        assert!(text.contains("Rust"));
        assert!(text.contains("min"));
        assert!(text.contains("New profile"));
        assert!(text.contains("Restore language presets"));

        let mut app = app_at(Step::ProfileName);
        app.profile_name_input = "my-rust".into();
        let text = render(&mut app);
        assert!(text.contains("my-rust"));
        assert!(text.contains("Start from"));

        let mut app = app_at(Step::ProfileConflict);
        app.profiles = vec![crate::registry::ProfileRecord {
            id: 1,
            name: "Rust".into(),
        }];
        app.profile_conflict = Some(crate::app::ProfileConflict {
            name: "Rust".into(),
            existing: 1,
            seed: crate::app::ProfileSeed::Generic,
        });
        let text = render(&mut app);
        assert!(text.contains("already exists"));
        assert!(text.contains("Rust v2"));
    }

    #[test]
    fn profile_picker_renders_table_with_recommended_defaults() {
        let mut temp = crate::app::testing::temp_app("ui-profile-table");
        let app = &mut temp.app;
        {
            let registry = app.registry.as_ref().unwrap();
            registry.set_setting("default_user", "sibox").unwrap();
        }
        app.ensure_presets();
        app.stats_mode = profiles::Variant::Recommended;
        app.system_ram_gib = Some(64);
        app.free_disk_gib = Some(200);
        app.profile_variants.clear();
        app.profile_select_index = 0;
        app.step = Step::ProfileSelect;
        let text = render(app);
        assert!(text.contains("Name"));
        assert!(text.contains("Profile"));
        assert!(text.contains("Storage"));
        assert!(text.contains("RAM"));
        assert!(text.contains("Packages"));
        assert!(text.contains("Rust"));
        assert!(text.contains("30 GiB"));
        assert!(text.contains("8 GiB"));
        assert!(text.contains("rustup"));
        assert!(text.contains("recommended"));
        assert!(text.contains('‹'));
        assert!(!text.contains("Rust (min)"));
        assert!(!text.contains("Rust (recommended)"));
    }

    #[test]
    fn active_profile_variant_uses_theme_text_and_highlights_with_underline() {
        let current = theme::theme();
        let active = active_variant_style();
        assert_eq!(active.fg, Some(current.text));
        assert_eq!(active.bg, Some(current.muted));
        assert!(active.add_modifier.contains(Modifier::BOLD));
        assert!(active.add_modifier.contains(Modifier::UNDERLINED));

        let normal = normal_variant_style();
        assert_eq!(normal.fg, Some(current.text));
        assert_eq!(normal.bg, None);
        assert_eq!(normal.add_modifier, Modifier::empty());

        // the inactive side uses normal theme text; only the active side is highlighted
        let mut temp = crate::app::testing::temp_app("ui-variant-spans");
        let app = &mut temp.app;
        app.stats_mode = profiles::Variant::Recommended;
        let row = profiles::ProfileRow {
            name: "Rust".into(),
            language: Some("Rust"),
            min: Some(1),
            recommended: Some(2),
        };
        let spans = profile_variant_spans(app, &row);
        assert_eq!(spans[1].content.as_ref(), "min");
        assert_eq!(spans[1].style, normal_variant_style());
        assert_eq!(spans[3].content.as_ref(), "recommended");
        assert_eq!(spans[3].style, active_variant_style());

        let single = profiles::ProfileRow {
            name: "Go".into(),
            language: Some("Go"),
            min: Some(3),
            recommended: None,
        };
        let spans = profile_variant_spans(app, &single);
        assert_eq!(spans[0].style, normal_variant_style());
    }

    #[test]
    fn updates_screen_shows_both_checks() {
        let mut app = app_at(Step::Updates);
        app.iso_dir = std::path::PathBuf::from("/tmp/isos");
        app.iso_local_date = Some("2026.11.01".into());
        app.iso_latest_date = Some("2026.12.01".into());
        app.pacman_updates = vec!["git".into(), "curl".into()];
        let text = render(&mut app);
        assert!(text.contains("System packages"));
        assert!(text.contains("2 package(s) can be updated"));
        assert!(text.contains("git"));
        assert!(text.contains("Arch ISO"));
        assert!(text.contains("/tmp/isos"));
        assert!(text.contains("new ISO 2026.12.01 available"));
    }

    #[test]
    fn done_screen_asks_about_the_old_iso() {
        let mut app = app_at(Step::Done);
        let (_tx, rx) = mpsc::channel();
        app.install = Some(InstallState {
            job: Job::Expand,
            current: 5,
            log: vec![],
            rx,
            result: Some(Ok(())),
            pid: Default::default(),
        });
        app.iso_removal_prompt = Some(std::path::PathBuf::from(
            "/tmp/archlinux-x86_64.iso.old-2026.12.22",
        ));
        let text = render(&mut app);
        assert!(text.contains("Remove the old ISO"));
        assert!(text.contains("[y]"));
        assert!(text.contains("[n]"));
    }

    #[test]
    fn filename_step_placeholder() {
        let mut app = app_at(Step::FileName);
        app.default_script = "run-10GB-I.sh".into();
        let text = render(&mut app);
        assert!(text.contains("run-10GB-I.sh"));
        assert!(text.contains("(default)"));

        app.script_name = "custom.sh".into();
        let text = render(&mut app);
        assert!(text.contains("custom.sh"));
        assert!(!text.contains("run-10GB-I.sh"));
    }

    #[test]
    fn inject_completions_render() {
        let mut app = app_at(Step::InjectPaths);
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| "/home/user".into());
        let notes = format!("{home}/notes.txt");
        let pics = format!("{home}/pics/");
        app.completions = vec![notes.clone(), pics.clone()];
        let text = render(&mut app);
        assert!(text.contains("Completions"));
        assert!(text.contains(&notes));
        assert!(text.contains(&pics));
    }

    #[test]
    fn overwrite_warning_is_a_toast() {
        let mut app = app_at(Step::ExtractDest);
        app.extract_overwrite = Some("/tmp/out/file.zip".into());
        let text = render(&mut app);
        assert!(text.contains("already exists"));
        assert!(text.contains("[Enter]"));
        assert!(text.contains("go back"));
    }

    #[test]
    fn banner_rotates_and_hides() {
        let text = |line: Line| -> String {
            line.spans
                .iter()
                .map(|span| span.content.to_string())
                .collect()
        };

        assert!(text(banner_line(3000, 100)).contains("star on Github"));
        assert!(text(banner_line(10000, 100)).contains("donate"));
        assert!(text(banner_line(17000, 100)).contains("turn off"));

        // fade in and out within the 7 s window
        assert_eq!(banner_level(0), 0);
        assert_eq!(banner_level(3500), 5);
        assert!(banner_level(6900) < 5);

        // too narrow: icon only
        assert!(!text(banner_line(3000, 20)).contains("Github"));

        // hidden on the creation screen
        let mut app = app_at(Step::Confirm);
        let rendered = render(&mut app);
        assert!(!rendered.contains("star on Github"));
        assert!(!rendered.contains("donate"));
        assert!(!rendered.contains("turn off"));

        // hidden when disabled
        let mut app = app_at(Step::Start);
        app.banner = false;
        let rendered = render(&mut app);
        assert!(!rendered.contains("star on Github"));
    }

    #[test]
    fn password_eye_has_hitbox() {
        let mut app = app_at(Step::Account);
        app.password = crate::input::TextInput::new("opencode");
        let text = render(&mut app);
        assert!(text.contains("****"));
        let hit = app.eye_hits[0].expect("password eye hitbox");
        app.handle_mouse(hit.x, hit.y);
        assert!(app.show_password);
    }

    #[test]
    fn extract_screen_shows_the_saved_log() {
        let mut app = app_at(Step::ExtractPath);
        app.extract_tail = vec!["### EXTRACT_NO_SPACE need=10 available=1".into()];
        app.install_log_saved = Some(std::path::PathBuf::from("/vms/drobo/drobo-extract.log"));
        let text = render(&mut app);
        assert!(text.contains("Last attempt:"));
        assert!(text.contains("Full log saved to /vms/drobo/drobo-extract.log"));
    }

    #[test]
    fn app_update_modals_render_every_phase() {
        use crate::app::UpdateState;
        use crate::update::{Os, StagedUpdate, Target, Update, Version, install::RestartPlan};

        let update = || Update {
            version: Version::parse("9.9.9").unwrap(),
            tag: "v9.9.9".into(),
            release_url: "https://example/release".into(),
            asset_name: "silicon-box-linux-x86_64".into(),
            asset_url: "https://example/bin".into(),
            asset_size: 2 * 1024 * 1024,
            checksum_url: "https://example/bin.sha256".into(),
        };
        let staged = || StagedUpdate {
            update: update(),
            file: std::path::PathBuf::from("/tmp/silicon-box-update/bin"),
            temp_dir: std::path::PathBuf::from("/tmp/silicon-box-update"),
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: std::path::PathBuf::from("/usr/bin/silicon-box"),
                bundle: None,
            },
        };

        let mut app = app_at(Step::Start);
        let (_tx, rx) = mpsc::channel();
        app.app_update.state = UpdateState::Checking { rx, manual: true };
        let text = render(&mut app);
        assert!(text.contains("Checking for updates"));
        assert!(text.contains("Contacting GitHub"));

        app.app_update.state = UpdateState::Prompt(update());
        let text = render(&mut app);
        assert!(text.contains("Update available"));
        assert!(text.contains("v9.9.9"));
        assert!(text.contains("[y] update now"));

        let (_tx, rx) = mpsc::channel();
        app.app_update.total = 200;
        app.app_update.progress = 50;
        app.app_update.phase = "Downloading...".into();
        app.app_update.state = UpdateState::Downloading {
            rx,
            _update: update(),
        };
        let text = render(&mut app);
        assert!(text.contains("Downloading update"));
        assert!(text.contains("25%"));

        let (_tx, rx) = mpsc::channel();
        app.app_update.state = UpdateState::Installing {
            rx,
            staged: staged(),
            update: update(),
        };
        assert!(render(&mut app).contains("Installing update"));

        app.app_update.password = crate::input::TextInput::new("hunter2");
        app.app_update.state = UpdateState::Admin {
            staged: staged(),
            update: update(),
            error: Some("Wrong sudo password".into()),
        };
        let text = render(&mut app);
        assert!(text.contains("Administrator permission"));
        assert!(text.contains("*******"));
        assert!(!text.contains("hunter2"));
        assert!(text.contains("Wrong sudo password"));

        for (plan, expect) in [
            (
                RestartPlan {
                    executable: std::path::PathBuf::from("/usr/bin/silicon-box"),
                    staged: None,
                    cleanup: vec![],
                    parent_pid: 7,
                },
                "is installed",
            ),
            (
                RestartPlan {
                    executable: std::path::PathBuf::from("C:\\silicon-box.exe"),
                    staged: Some(std::path::PathBuf::from("C:\\silicon-box.exe.new")),
                    cleanup: vec![],
                    parent_pid: 7,
                },
                "was downloaded and verified",
            ),
        ] {
            app.app_update.state = UpdateState::Restart {
                update: update(),
                plan,
            };
            let text = render(&mut app);
            assert!(text.contains("Update ready"));
            assert!(text.contains(expect));
        }

        app.app_update.state = UpdateState::Message {
            title: "No update".into(),
            lines: vec!["You already have the newest version.".into()],
        };
        let text = render(&mut app);
        assert!(text.contains("No update"));
        assert!(text.contains("[Enter/Esc] close"));
    }
}
