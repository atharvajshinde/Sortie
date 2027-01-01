//! A one-line text field: caret, selection and the usual editing keys.
//!
//! Positions are counted in characters, not bytes.

/// Text being edited, with the caret at `caret` and the other end of the
/// selection at `anchor`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextField {
    text: String,
    caret: usize,
    anchor: usize,
}

impl TextField {
    pub fn new(text: &str) -> Self {
        let mut field = Self::default();
        field.set(text);
        field
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// Replaces everything and puts the caret at the end.
    pub fn set(&mut self, text: &str) {
        self.text = text.chars().filter(|c| !c.is_control()).collect();
        self.caret = self.len();
        self.anchor = self.caret;
    }

    /// Selected characters, first and one past the last.
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.caret != self.anchor)
            .then(|| (self.caret.min(self.anchor), self.caret.max(self.anchor)))
    }

    pub fn selected(&self) -> Option<&str> {
        let (from, to) = self.selection()?;
        self.text.get(self.byte(from)..self.byte(to))
    }

    /// Moves the caret to `at`; `extend` keeps the other end of the selection.
    pub fn move_to(&mut self, at: usize, extend: bool) {
        self.caret = at.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
    }

    pub fn left(&mut self, extend: bool) {
        match self.selection() {
            Some((from, _)) if !extend => self.move_to(from, false),
            _ => self.move_to(self.caret.saturating_sub(1), extend),
        }
    }

    pub fn right(&mut self, extend: bool) {
        match self.selection() {
            Some((_, to)) if !extend => self.move_to(to, false),
            _ => self.move_to(self.caret + 1, extend),
        }
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.len();
    }

    /// Types or pastes over the selection. Line breaks are left out.
    pub fn insert(&mut self, text: &str) {
        self.remove_selection();
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(self.byte(self.caret), &clean);
        self.move_to(self.caret + clean.chars().count(), false);
    }

    pub fn backspace(&mut self) {
        if !self.remove_selection() && self.caret > 0 {
            self.caret -= 1;
            self.text.remove(self.byte(self.caret));
            self.anchor = self.caret;
        }
    }

    pub fn delete(&mut self) {
        if !self.remove_selection() && self.caret < self.len() {
            self.text.remove(self.byte(self.caret));
        }
    }

    /// Takes the selection out. Returns whether there was one.
    pub fn remove_selection(&mut self) -> bool {
        let Some((from, to)) = self.selection() else {
            return false;
        };
        self.text.replace_range(self.byte(from)..self.byte(to), "");
        self.move_to(from, false);
        true
    }

    fn byte(&self, at: usize) -> usize {
        self.text
            .char_indices()
            .nth(at)
            .map_or(self.text.len(), |(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_goes_where_the_caret_is() {
        let mut f = TextField::new("D:\\Sortie");
        f.move_to(3, false);
        f.insert("Games\\");
        assert_eq!(f.text(), "D:\\Games\\Sortie");
        assert_eq!(f.caret(), 9);
    }

    #[test]
    fn pasting_replaces_the_selection_and_drops_line_breaks() {
        let mut f = TextField::new("C:\\old");
        f.select_all();
        assert_eq!(f.selected(), Some("C:\\old"));
        f.insert("E:\\Spiele\r\n");
        assert_eq!(f.text(), "E:\\Spiele");
        assert_eq!(f.selection(), None);
    }

    #[test]
    fn letters_longer_than_a_byte_count_as_one() {
        let mut f = TextField::new("D:\\खेल é");
        f.backspace();
        f.backspace();
        assert_eq!(f.text(), "D:\\खेल");
        f.move_to(3, false);
        f.delete();
        assert_eq!(f.text(), "D:\\ेल");
    }

    #[test]
    fn arrows_leave_a_selection_at_its_ends() {
        let mut f = TextField::new("abcd");
        f.move_to(1, false);
        f.right(true);
        f.right(true);
        assert_eq!(f.selected(), Some("bc"));
        let mut g = f.clone();
        f.left(false);
        g.right(false);
        assert_eq!((f.caret(), g.caret()), (1, 3));
        f.move_to(0, false);
        f.left(false);
        f.backspace();
        assert_eq!((f.caret(), f.text()), (0, "abcd"));
    }
}
