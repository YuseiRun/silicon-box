use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Visual,
    VisualLine,
    VisualBlock,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Visual => "VISUAL",
            Mode::VisualLine => "VISUAL LINE",
            Mode::VisualBlock => "VISUAL BLOCK",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Handled,
    Submit,
    Cancel,
}

/// Single-line text input with optional vim-style modal editing.
#[derive(Clone, Debug)]
pub struct TextInput {
    pub value: String,
    /// char index
    pub cursor: usize,
    pub mode: Mode,
    pub anchor: Option<usize>,
}

impl TextInput {
    pub fn new(value: &str) -> Self {
        let cursor = value.chars().count();
        Self {
            value: value.to_string(),
            cursor,
            mode: Mode::Insert,
            anchor: None,
        }
    }

    pub fn len(&self) -> usize {
        self.value.chars().count()
    }

    /// Selected char range [start, end), if a visual mode is active.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        let len = self.len();
        if len == 0 {
            return None;
        }
        let (lo, hi) = if anchor <= self.cursor {
            (anchor, self.cursor)
        } else {
            (self.cursor, anchor)
        };
        Some((lo, (hi + 1).min(len)))
    }

    fn chars(&self) -> Vec<char> {
        self.value.chars().collect()
    }

    fn set_chars(&mut self, chars: &[char]) {
        self.value = chars.iter().collect();
    }

    fn insert_char(&mut self, c: char) {
        let mut chars = self.chars();
        let at = self.cursor.min(chars.len());
        chars.insert(at, c);
        self.cursor = at + 1;
        self.set_chars(&chars);
    }

    fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut chars = self.chars();
        let at = (self.cursor - 1).min(chars.len().saturating_sub(1));
        if at < chars.len() {
            chars.remove(at);
        }
        self.cursor = at;
        self.set_chars(&chars);
    }

    fn delete_at_cursor(&mut self) {
        let mut chars = self.chars();
        if self.cursor < chars.len() {
            chars.remove(self.cursor);
            self.set_chars(&chars);
        }
        self.clamp_cursor();
    }

    fn clamp_cursor(&mut self) {
        let len = self.len();
        self.cursor = if len == 0 {
            0
        } else {
            self.cursor.min(len - 1)
        };
    }

    fn word_forward(&self) -> usize {
        let chars = self.chars();
        let mut i = self.cursor;
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        i.min(chars.len().saturating_sub(1))
    }

    fn word_back(&self) -> usize {
        let chars = self.chars();
        let mut i = self.cursor;
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }

    fn delete_selection(&mut self) {
        if let Some((lo, hi)) = self.selection() {
            let mut chars = self.chars();
            chars.drain(lo..hi);
            self.set_chars(&chars);
            self.cursor = lo;
        }
        self.anchor = None;
        self.mode = Mode::Normal;
        self.clamp_cursor();
    }

    pub fn handle(&mut self, key: KeyEvent, vim: bool) -> Outcome {
        if !vim {
            return self.handle_plain(key);
        }
        match self.mode {
            Mode::Insert => self.handle_insert(key),
            Mode::Normal => self.handle_normal(key),
            _ => self.handle_visual(key),
        }
    }

    fn handle_plain(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Enter => Outcome::Submit,
            KeyCode::Esc => Outcome::Cancel,
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.value.clear();
                self.cursor = 0;
                Outcome::Handled
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.insert_char(c);
                Outcome::Handled
            }
            KeyCode::Backspace => {
                self.backspace();
                Outcome::Handled
            }
            KeyCode::Left => {
                self.cursor = self.cursor.saturating_sub(1);
                Outcome::Handled
            }
            KeyCode::Right => {
                self.cursor = (self.cursor + 1).min(self.len());
                Outcome::Handled
            }
            KeyCode::Home => {
                self.cursor = 0;
                Outcome::Handled
            }
            KeyCode::End => {
                self.cursor = self.len();
                Outcome::Handled
            }
            _ => Outcome::Handled,
        }
    }

    fn handle_insert(&mut self, key: KeyEvent) -> Outcome {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.clamp_cursor();
                Outcome::Handled
            }
            KeyCode::Enter => Outcome::Submit,
            _ => self.handle_plain(key),
        }
    }

    fn handle_normal(&mut self, key: KeyEvent) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => Outcome::Cancel,
            KeyCode::Enter => Outcome::Submit,
            KeyCode::Char('h') | KeyCode::Left => {
                self.cursor = self.cursor.saturating_sub(1);
                Outcome::Handled
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if self.cursor + 1 < self.len() {
                    self.cursor += 1;
                }
                Outcome::Handled
            }
            KeyCode::Char('0') | KeyCode::Home => {
                self.cursor = 0;
                Outcome::Handled
            }
            KeyCode::Char('$') | KeyCode::End => {
                self.cursor = self.len().saturating_sub(1);
                Outcome::Handled
            }
            KeyCode::Char('w') => {
                self.cursor = self.word_forward();
                Outcome::Handled
            }
            KeyCode::Char('b') => {
                self.cursor = self.word_back();
                Outcome::Handled
            }
            KeyCode::Char('x') => {
                self.delete_at_cursor();
                Outcome::Handled
            }
            KeyCode::Char('i') => {
                self.mode = Mode::Insert;
                Outcome::Handled
            }
            KeyCode::Char('a') => {
                if self.cursor < self.len() {
                    self.cursor += 1;
                }
                self.mode = Mode::Insert;
                Outcome::Handled
            }
            KeyCode::Char('A') => {
                self.cursor = self.len();
                self.mode = Mode::Insert;
                Outcome::Handled
            }
            KeyCode::Char('I') => {
                self.cursor = 0;
                self.mode = Mode::Insert;
                Outcome::Handled
            }
            KeyCode::Char('v') if ctrl => {
                self.start_visual(Mode::VisualBlock);
                Outcome::Handled
            }
            KeyCode::Char('v') => {
                self.start_visual(Mode::Visual);
                Outcome::Handled
            }
            KeyCode::Char('V') => {
                self.start_visual(Mode::VisualLine);
                Outcome::Handled
            }
            _ => Outcome::Handled,
        }
    }

    fn start_visual(&mut self, mode: Mode) {
        self.mode = mode;
        if mode == Mode::VisualLine {
            self.anchor = Some(0);
            self.cursor = self.len().saturating_sub(1);
        } else {
            self.anchor = Some(self.cursor);
        }
    }

    fn handle_visual(&mut self, key: KeyEvent) -> Outcome {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.anchor = None;
                Outcome::Handled
            }
            KeyCode::Char('v') if ctrl => {
                self.mode = Mode::VisualBlock;
                Outcome::Handled
            }
            KeyCode::Char('v') => {
                self.mode = Mode::Visual;
                Outcome::Handled
            }
            KeyCode::Char('V') => {
                self.anchor = Some(0);
                self.cursor = self.len().saturating_sub(1);
                self.mode = Mode::VisualLine;
                Outcome::Handled
            }
            KeyCode::Char('d') | KeyCode::Char('x') => {
                self.delete_selection();
                Outcome::Handled
            }
            KeyCode::Char('y') => {
                self.mode = Mode::Normal;
                self.anchor = None;
                Outcome::Handled
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.cursor = self.cursor.saturating_sub(1);
                Outcome::Handled
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if self.cursor + 1 < self.len() {
                    self.cursor += 1;
                }
                Outcome::Handled
            }
            KeyCode::Char('0') | KeyCode::Home => {
                self.cursor = 0;
                Outcome::Handled
            }
            KeyCode::Char('$') | KeyCode::End => {
                self.cursor = self.len().saturating_sub(1);
                Outcome::Handled
            }
            KeyCode::Char('w') => {
                self.cursor = self.word_forward();
                Outcome::Handled
            }
            KeyCode::Char('b') => {
                self.cursor = self.word_back();
                Outcome::Handled
            }
            _ => Outcome::Handled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn vim_modes_edit_text() {
        let mut input = TextInput::new("hello world");
        assert_eq!(input.mode, Mode::Insert);

        input.handle(key(KeyCode::Esc), true);
        assert_eq!(input.mode, Mode::Normal);

        input.handle(key(KeyCode::Char('b')), true);
        input.handle(key(KeyCode::Char('b')), true);
        assert_eq!(input.cursor, 0);

        input.handle(key(KeyCode::Char('v')), true);
        assert_eq!(input.mode, Mode::Visual);
        input.handle(key(KeyCode::Char('l')), true);
        assert_eq!(input.selection(), Some((0, 2)));

        input.handle(key(KeyCode::Char('d')), true);
        assert_eq!(input.value, "llo world");
        assert_eq!(input.mode, Mode::Normal);

        input.handle(key(KeyCode::Char('V')), true);
        assert_eq!(input.mode, Mode::VisualLine);
        input.handle(key(KeyCode::Char('x')), true);
        assert_eq!(input.value, "");
    }

    #[test]
    fn visual_block_is_reachable() {
        let mut input = TextInput::new("abcdef");
        input.handle(key(KeyCode::Esc), true);
        input.handle(
            KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL),
            true,
        );
        assert_eq!(input.mode, Mode::VisualBlock);
    }

    #[test]
    fn enter_and_esc_outcomes() {
        let mut input = TextInput::new("");
        assert_eq!(input.handle(key(KeyCode::Enter), false), Outcome::Submit);
        assert_eq!(input.handle(key(KeyCode::Esc), false), Outcome::Cancel);
    }

    #[test]
    fn plain_mode_appends_text() {
        let mut input = TextInput::new("ab");
        input.handle(key(KeyCode::Char('c')), false);
        assert_eq!(input.value, "abc");
        input.handle(key(KeyCode::Backspace), false);
        assert_eq!(input.value, "ab");
    }
}
