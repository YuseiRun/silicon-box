use std::{io, time::Duration};

use ratatui::{
    backend::CrosstermBackend,
    crossterm::{
        cursor::MoveTo,
        event::{
            self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
            EnableMouseCapture, Event, KeyEventKind, MouseButton, MouseEventKind,
        },
        execute,
        style::Print,
        terminal::{
            disable_raw_mode, enable_raw_mode, Clear, ClearType, EnterAlternateScreen,
            LeaveAlternateScreen,
        },
    },
    Terminal,
};

mod app;
mod disk;
mod generate;
mod host;
mod input;
mod packages;
mod profiles;
mod registry;
mod theme;
mod ui;
mod usb;

fn main() -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let mut app = app::App::new(usb::scan());
    app.ensure_presets();
    let result = run(&mut terminal, &mut app);

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        DisableBracketedPaste
    )?;
    terminal.show_cursor()?;

    if result.is_ok() {
        // leave a clean screen behind (scrollback keeps the VM output)
        execute!(io::stdout(), Clear(ClearType::All), MoveTo(0, 0))?;
    }

    result
}

/// Reset the terminal state the VM might have left behind: SGR, charsets,
/// scroll region, autowrap, cursor and mouse reporting.
const TERMINAL_RESET: &str =
    "\x1b[0m\x1b(B\x1b)B\x0f\x1b[r\x1b[?7h\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1015l";

fn run<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    app: &mut app::App,
) -> io::Result<()> {
    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;
        app.poll_install();
        app.poll_tools();

        if let Some(script) = app.pending_run.take() {
            // suspend the TUI and let the VM own the terminal
            disable_raw_mode()?;
            execute!(
                io::stdout(),
                LeaveAlternateScreen,
                DisableMouseCapture,
                DisableBracketedPaste
            )?;
            terminal.show_cursor()?;

            let status = std::process::Command::new("bash").arg(&script).status();

            // sanitize whatever the VM left behind, then drop pending input
            execute!(io::stdout(), Print(TERMINAL_RESET))?;
            while event::poll(Duration::ZERO)? {
                let _ = event::read()?;
            }

            // resume the TUI
            enable_raw_mode()?;
            execute!(
                io::stdout(),
                EnterAlternateScreen,
                EnableMouseCapture,
                EnableBracketedPaste
            )?;
            terminal.clear()?;
            terminal.autoresize()?;
            app.set_run_finished(status);
            continue;
        }

        if app.quit {
            return Ok(());
        }
        if event::poll(Duration::from_millis(100))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.handle_key(key),
                Event::Paste(text) => app.handle_paste(&text),
                Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                    app.handle_mouse(mouse.column, mouse.row);
                }
                _ => {}
            }
        }
    }
}
