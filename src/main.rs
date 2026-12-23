use std::{io, time::Duration};

use ratatui::{
    Terminal,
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
            Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
            enable_raw_mode,
        },
    },
};

mod app;
mod disk;
mod generate;
mod host;
mod input;
mod packages;
mod platform;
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
const TERMINAL_RESET: &str = "\x1b[0m\x1b(B\x1b)B\x0f\x1b[r\x1b[?7h\x1b[?25h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1015l";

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

            let status = match platform::bash() {
                Some(bash) => std::process::Command::new(bash).arg(&script).status(),
                None => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "bash not found - install Git for Windows (https://git-scm.com) to run the VM scripts",
                )),
            };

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
            handle_event(app, event::read()?);
        }
    }
}

/// Forward one terminal event to the app.
fn handle_event(app: &mut app::App, event: Event) {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => app.handle_key(key),
        Event::Paste(text) => app.handle_paste(&text),
        Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
            app.handle_mouse(mouse.column, mouse.row);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{
        backend::TestBackend,
        crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent},
    };

    fn temp_app() -> app::App {
        let path = std::env::temp_dir().join(format!(
            "silicon-box-main-test-{}-{:?}.db",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let registry = registry::Registry::open_at(&path).ok();
        let mut app = app::App::with_registry(vec![], registry);
        app.work_dir = Some(std::env::temp_dir());
        app
    }

    #[test]
    fn run_draws_once_and_stops_on_quit() {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut app = temp_app();
        app.quit = true;
        run(&mut terminal, &mut app).unwrap();
    }

    #[test]
    fn events_are_dispatched_to_the_app() {
        let mut app = temp_app();

        // a key press reaches the app (Esc on the start screen quits)
        handle_event(
            &mut app,
            Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        );
        assert!(app.quit);

        // a key release is ignored
        let mut app = temp_app();
        let mut release = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        handle_event(&mut app, Event::Key(release));
        assert!(!app.quit);

        // a paste replays as keystrokes: letters reach the app, \r and
        // control characters are dropped
        handle_event(&mut app, Event::Paste("a\r\x01b".into()));
        assert!(!app.quit);

        // a left click reaches the app (ignored outside the account screen)
        handle_event(
            &mut app,
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            }),
        );

        // a resize and a mouse move are ignored
        handle_event(&mut app, Event::Resize(10, 10));
        handle_event(
            &mut app,
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            }),
        );
    }

    #[test]
    fn terminal_reset_clears_the_common_modes() {
        // SGR, charset, scroll region, autowrap, cursor and mouse reporting
        for escape in [
            "\x1b[0m",
            "\x1b(B",
            "\x1b)B",
            "\x1b[r",
            "\x1b[?7h",
            "\x1b[?25h",
            "\x1b[?1000l",
            "\x1b[?1006l",
        ] {
            assert!(TERMINAL_RESET.contains(escape), "{escape:?}");
        }
    }
}
