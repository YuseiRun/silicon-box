//! The account screen: username, passwords and autologin.

use super::*;

impl App {
    pub(super) fn credentials_error(&self) -> Option<(usize, String)> {
        let name = &self.username.value;
        let valid_name = !name.is_empty()
            && name != "root"
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid_name {
            return Some((
                0,
                "Username: letters, digits, _ or - only (and not root).".into(),
            ));
        }
        if self.password.value.is_empty() {
            return Some((1, "User password cannot be empty.".into()));
        }
        if self.root_password.value.is_empty() {
            return Some((2, "Root password cannot be empty.".into()));
        }
        None
    }

    pub(super) fn account_input(&self) -> Option<&TextInput> {
        match self.account_field {
            0 => Some(&self.username),
            1 => Some(&self.password),
            2 => Some(&self.root_password),
            _ => None,
        }
    }

    pub(super) fn account_input_mut(&mut self) -> Option<&mut TextInput> {
        match self.account_field {
            0 => Some(&mut self.username),
            1 => Some(&mut self.password),
            2 => Some(&mut self.root_password),
            _ => None,
        }
    }

    /// Mode shown in the footer while in vim mode.
    pub fn current_mode(&self) -> Mode {
        match self.step {
            Step::Account => self
                .account_input()
                .map(|input| input.mode)
                .unwrap_or(Mode::Normal),
            Step::DiskSize
            | Step::RamSize
            | Step::ExpandSize
            | Step::Packages
            | Step::FileName
            | Step::ProfileName
            | Step::ImportPath
            | Step::ExtractPath
            | Step::ExtractDest
            | Step::UsbSudo => Mode::Insert,
            _ => Mode::Normal,
        }
    }

    pub(super) fn focus_field(&mut self, field: usize) {
        self.account_field = field;
        if self.vim_mode {
            if let Some(input) = self.account_input_mut() {
                input.mode = Mode::Normal;
            }
        }
    }

    pub(super) fn handle_account_key(&mut self, key: KeyEvent) {
        let code = key.code;
        let vim = self.vim_mode;

        match code {
            KeyCode::Tab => {
                self.focus_field((self.account_field + 1) % 4);
                return;
            }
            KeyCode::BackTab => {
                self.focus_field((self.account_field + 3) % 4);
                return;
            }
            KeyCode::Up | KeyCode::Down => {
                let delta = if code == KeyCode::Up { 3 } else { 1 };
                self.focus_field((self.account_field + delta) % 4);
                return;
            }
            _ => {}
        }

        if self.account_field == 3 {
            match code {
                KeyCode::Char(' ') => self.autologin = !self.autologin,
                KeyCode::Char('y') | KeyCode::Char('Y') => self.autologin = true,
                KeyCode::Char('n') | KeyCode::Char('N') => self.autologin = false,
                KeyCode::Enter => match self.credentials_error() {
                    None => {
                        self.error = None;
                        self.git = false;
                        self.git_import_config = false;
                        self.git_config_prompt = false;
                        self.git_ssh = false;
                        self.git_ssh_prompt = false;
                        self.git_config = None;
                        self.git_config_warning = None;
                        self.step = Step::GitAsk;
                    }
                    Some((field, message)) => {
                        self.account_field = field;
                        self.error = Some(message);
                    }
                },
                KeyCode::Esc | KeyCode::Char('h') => {
                    self.step = if self.want_usb {
                        Step::UsbSelect
                    } else {
                        Step::UsbAsk
                    };
                }
                _ => {}
            }
            return;
        }

        // vim navigation between fields while in normal mode
        if vim
            && self
                .account_input()
                .map(|input| input.mode == Mode::Normal)
                .unwrap_or(false)
        {
            match code {
                KeyCode::Char('j') => {
                    self.focus_field((self.account_field + 1) % 4);
                    return;
                }
                KeyCode::Char('k') => {
                    self.focus_field((self.account_field + 3) % 4);
                    return;
                }
                _ => {}
            }
        }

        let outcome = self
            .account_input_mut()
            .map(|input| input.handle(key, vim))
            .unwrap_or(Outcome::Handled);

        match outcome {
            Outcome::Submit => {
                if self.account_field < 2 {
                    self.focus_field(self.account_field + 1);
                } else {
                    self.focus_field(3);
                }
            }
            Outcome::Cancel => {
                self.step = if self.want_usb {
                    Step::UsbSelect
                } else {
                    Step::UsbAsk
                };
            }
            Outcome::Handled => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn credentials_are_validated() {
        let mut temp = bare_app("account-creds");
        let app = &mut temp.app;
        app.username = TextInput::new("");
        assert_eq!(app.credentials_error().unwrap().0, 0);
        app.username = TextInput::new("root");
        assert_eq!(app.credentials_error().unwrap().0, 0);
        app.username = TextInput::new("-bad");
        assert_eq!(app.credentials_error().unwrap().0, 0);
        app.username = TextInput::new("bad name");
        assert_eq!(app.credentials_error().unwrap().0, 0);
        app.username = TextInput::new("sibox");
        app.password = TextInput::new("");
        assert_eq!(app.credentials_error().unwrap().0, 1);
        app.password = TextInput::new("secret");
        app.root_password = TextInput::new("");
        assert_eq!(app.credentials_error().unwrap().0, 2);
        app.root_password = TextInput::new("secret");
        assert!(app.credentials_error().is_none());
    }

    #[test]
    fn inputs_follow_the_focused_field() {
        let mut temp = bare_app("account-fields");
        let app = &mut temp.app;
        for field in 0..3 {
            app.account_field = field;
            assert!(app.account_input().is_some());
            assert!(app.account_input_mut().is_some());
        }
        app.account_field = 3;
        assert!(app.account_input().is_none());
        assert!(app.account_input_mut().is_none());
    }

    #[test]
    fn current_mode_depends_on_the_screen() {
        let mut temp = bare_app("account-mode");
        let app = &mut temp.app;
        app.step = Step::Account;
        app.account_field = 0;
        app.username.mode = Mode::Insert;
        assert_eq!(app.current_mode(), Mode::Insert);
        app.account_field = 3; // autologin: not a text input
        assert_eq!(app.current_mode(), Mode::Normal);
        for step in [
            Step::DiskSize,
            Step::RamSize,
            Step::ExpandSize,
            Step::Packages,
            Step::FileName,
            Step::ProfileName,
            Step::ImportPath,
            Step::ExtractPath,
            Step::ExtractDest,
            Step::UsbSudo,
        ] {
            app.step = step;
            assert_eq!(app.current_mode(), Mode::Insert, "{step:?}");
        }
        app.step = Step::Start;
        assert_eq!(app.current_mode(), Mode::Normal);
    }

    #[test]
    fn tab_and_arrows_move_focus() {
        let mut temp = bare_app("account-focus");
        let app = &mut temp.app;
        app.step = Step::Account;
        press(app, KeyCode::Tab);
        assert_eq!(app.account_field, 1);
        press(app, KeyCode::BackTab);
        assert_eq!(app.account_field, 0);
        press(app, KeyCode::Up);
        assert_eq!(app.account_field, 3);
        press(app, KeyCode::Down);
        assert_eq!(app.account_field, 0);
        // vim mode puts the focused input in normal mode
        app.vim_mode = true;
        press(app, KeyCode::Tab);
        assert_eq!(app.account_field, 1);
        assert_eq!(app.password.mode, Mode::Normal);
    }

    #[test]
    fn autologin_field_toggles_and_submits() {
        let mut temp = bare_app("account-autologin");
        let app = &mut temp.app;
        app.step = Step::Account;
        app.account_field = 3;
        app.autologin = true;
        press(app, KeyCode::Char(' '));
        assert!(!app.autologin);
        press(app, KeyCode::Char('y'));
        assert!(app.autologin);
        press(app, KeyCode::Char('N'));
        assert!(!app.autologin);

        // invalid credentials send the focus back to the offending field
        app.username = TextInput::new("root");
        press(app, KeyCode::Enter);
        assert_eq!(app.account_field, 0);
        assert!(app.error.is_some());

        // valid ones move on to the git question
        app.username = TextInput::new("sibox");
        app.password = TextInput::new("pw");
        app.root_password = TextInput::new("pw");
        app.git = true;
        app.git_config_prompt = true;
        app.git_ssh = true;
        app.git_ssh_prompt = true;
        app.account_field = 3;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::GitAsk);
        assert!(!app.git);
        assert!(!app.git_config_prompt);
        assert!(!app.git_ssh);
        assert!(!app.git_ssh_prompt);
        assert!(app.error.is_none());

        // Esc goes back to the USB question
        app.step = Step::Account;
        app.account_field = 3;
        app.want_usb = false;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::UsbAsk);
        app.step = Step::Account;
        app.want_usb = true;
        press(app, KeyCode::Char('h'));
        assert_eq!(app.step, Step::UsbSelect);
    }

    #[test]
    fn vim_normal_keys_jump_between_fields() {
        let mut temp = bare_app("account-vim");
        let app = &mut temp.app;
        app.step = Step::Account;
        app.vim_mode = true;
        app.username.mode = Mode::Normal;
        press(app, KeyCode::Char('j'));
        assert_eq!(app.account_field, 1);
        press(app, KeyCode::Char('k'));
        assert_eq!(app.account_field, 0);
    }

    #[test]
    fn enter_walks_the_fields_then_esc_cancels() {
        let mut temp = bare_app("account-walk");
        let app = &mut temp.app;
        app.step = Step::Account;
        app.account_field = 0;
        press(app, KeyCode::Enter);
        assert_eq!(app.account_field, 1);
        press(app, KeyCode::Enter);
        assert_eq!(app.account_field, 2);
        press(app, KeyCode::Enter);
        assert_eq!(app.account_field, 3);
        // Esc from a text field cancels the screen
        app.account_field = 0;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::UsbAsk);
    }
}
