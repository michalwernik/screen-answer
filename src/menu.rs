//! Small terminal prompts. `input` is for non-secret fields only.
use std::{
    io::{self, IsTerminal, Write},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    style::Print,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};

/// Pick a row with Up/Down (wrapping), Home/End, Enter, or immediate 1..9 shortcuts.
/// Esc and Ctrl-C cancel. Empty menus cancel without touching the terminal.
/// Titles may contain multiple lines; all displayed text is control-sanitized.
pub fn choose(title: &str, rows: &[String], selected: usize) -> Result<Option<usize>> {
    choose_grouped(title, rows, selected, &[])
}

/// Leave a blank line before each listed zero-based row when space permits.
pub fn choose_grouped(
    title: &str,
    rows: &[String],
    selected: usize,
    gaps: &[usize],
) -> Result<Option<usize>> {
    Ok(run_menu(title, rows, selected, false, gaps)?.map(|(index, _)| index))
}

/// Like `choose`, but Left/Right return the row and -1/+1 for live adjustments.
/// Enter and numeric shortcuts return a delta of zero; Esc/Ctrl-C cancel.
pub fn adjust(title: &str, rows: &[String], selected: usize) -> Result<Option<(usize, i8)>> {
    run_menu(title, rows, selected, true, &[])
}

fn run_menu(
    title: &str,
    rows: &[String],
    selected: usize,
    adjusting: bool,
    gaps: &[usize],
) -> Result<Option<(usize, i8)>> {
    if rows.is_empty() {
        return Ok(None);
    }
    let mut selected = selected.min(rows.len() - 1);
    let mut screen = Screen::open()?;
    loop {
        draw_menu(&mut screen.out, title, rows, selected, adjusting, gaps)?;
        loop {
            match event::read().context("read menu key")? {
                Event::Key(key) => match menu_key(key, &mut selected, rows.len(), adjusting) {
                    MenuAction::Ignore => {}
                    MenuAction::Redraw => break,
                    MenuAction::Finish(result) => return Ok(result),
                },
                Event::Resize(_, _) => break,
                _ => {}
            }
        }
    }
}

/// Edit a non-secret field. Enter accepts (including empty text); Esc/Ctrl-C cancel.
/// Supports Unicode characters, Left/Right, Home/End, Backspace/Delete, and Ctrl-U.
/// This deliberately has no history, persistence, or logging. Never use for secrets.
pub fn input(label: &str) -> Result<Option<String>> {
    let mut screen = Screen::open()?;
    let mut field = Field::default();
    loop {
        draw_input(&mut screen.out, label, &field)?;
        loop {
            match event::read().context("read input key")? {
                Event::Key(key) => match field.key(key) {
                    InputAction::Ignore => {}
                    InputAction::Redraw => break,
                    InputAction::Accept => return Ok(Some(field.text.into_iter().collect())),
                    InputAction::Cancel => return Ok(None),
                },
                Event::Resize(_, _) => break,
                _ => {}
            }
        }
    }
}

// Own the cleanup before any fallible terminal change. Drop also runs on errors
// and unwinding; independent cleanup attempts avoid one failure skipping another.
struct Screen {
    out: io::Stdout,
    restore_raw: bool,
    restore_screen: bool,
}

impl Screen {
    fn open() -> Result<Self> {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "interactive prompt requires a terminal on stdin and stdout"
        );
        let mut screen = Self {
            out: io::stdout(),
            restore_raw: false,
            restore_screen: false,
        };
        if !terminal::is_raw_mode_enabled()? {
            terminal::enable_raw_mode().context("enable terminal raw mode")?;
            screen.restore_raw = true;
        }
        screen.restore_screen = true;
        execute!(screen.out, EnterAlternateScreen, Hide).context("open prompt screen")?;
        // Install resize handling before exposing the first prompt to its caller.
        event::poll(Duration::ZERO).context("initialize terminal events")?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.restore_screen {
            let _ = execute!(self.out, LeaveAlternateScreen);
            let _ = execute!(self.out, Show);
        }
        if self.restore_raw {
            let _ = terminal::disable_raw_mode();
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum MenuAction {
    Ignore,
    Redraw,
    Finish(Option<(usize, i8)>),
}

fn cancelled(key: KeyEvent) -> bool {
    key.code == KeyCode::Esc
        || (key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c' | 'C')))
}

fn plain(key: KeyEvent) -> bool {
    (key.modifiers - KeyModifiers::SHIFT).is_empty()
}

fn menu_key(key: KeyEvent, selected: &mut usize, len: usize, adjusting: bool) -> MenuAction {
    if key.kind == KeyEventKind::Release {
        return MenuAction::Ignore;
    }
    if cancelled(key) || len == 0 {
        return MenuAction::Finish(None);
    }
    if !plain(key) {
        return MenuAction::Ignore;
    }
    match key.code {
        KeyCode::Up => {
            *selected = if *selected == 0 {
                len - 1
            } else {
                *selected - 1
            }
        }
        KeyCode::Down => {
            *selected = if *selected == len - 1 {
                0
            } else {
                *selected + 1
            }
        }
        KeyCode::Home => *selected = 0,
        KeyCode::End => *selected = len - 1,
        KeyCode::Enter => return MenuAction::Finish(Some((*selected, 0))),
        KeyCode::Left if adjusting => return MenuAction::Finish(Some((*selected, -1))),
        KeyCode::Right if adjusting => return MenuAction::Finish(Some((*selected, 1))),
        KeyCode::Char(c @ '1'..='9') => {
            let index = (c as u8 - b'1') as usize;
            return if index < len {
                MenuAction::Finish(Some((index, 0)))
            } else {
                MenuAction::Ignore
            };
        }
        _ => return MenuAction::Ignore,
    }
    MenuAction::Redraw
}

#[derive(Default)]
struct Field {
    text: Vec<char>,
    cursor: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum InputAction {
    Ignore,
    Redraw,
    Accept,
    Cancel,
}

impl Field {
    fn key(&mut self, key: KeyEvent) -> InputAction {
        if key.kind == KeyEventKind::Release {
            return InputAction::Ignore;
        }
        if cancelled(key) {
            return InputAction::Cancel;
        }
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('u') {
            self.text.clear();
            self.cursor = 0;
            return InputAction::Redraw;
        }
        // AltGr can arrive as Ctrl+Alt on Windows; permit printable characters,
        // but never other control/alt shortcuts.
        let altgr = key
            .modifiers
            .contains(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if !(plain(key) || altgr && matches!(key.code, KeyCode::Char(_))) {
            return InputAction::Ignore;
        }
        match key.code {
            KeyCode::Enter => return InputAction::Accept,
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.text.len() => {
                self.text.remove(self.cursor);
            }
            KeyCode::Char(c) if safe_char(c) => {
                self.text.insert(self.cursor, c);
                self.cursor += 1;
            }
            _ => return InputAction::Ignore,
        }
        InputAction::Redraw
    }
}

fn dimensions() -> (usize, usize) {
    let (width, height) = terminal::size().unwrap_or((80, 24));
    (
        if width == 0 { 80 } else { width as usize },
        if height == 0 { 24 } else { height as usize },
    )
}

fn safe_char(c: char) -> bool {
    !c.is_control()
        && !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

// Braille previews occupy one cell. Budget other non-ASCII characters at two
// cells without an extra dependency. Leave the final column unused to avoid wrap.
fn cell_budget(c: char) -> usize {
    if c.is_ascii() || matches!(c, '\u{2800}'..='\u{28ff}') {
        1
    } else {
        2
    }
}

fn clipped(text: &str, width: usize) -> String {
    let mut left = width;
    text.chars()
        .map(|c| if safe_char(c) { c } else { ' ' })
        .take_while(|&c| {
            let cells = cell_budget(c);
            if cells > left {
                false
            } else {
                left -= cells;
                true
            }
        })
        .collect()
}

fn line(out: &mut impl Write, y: usize, text: &str, width: usize) -> io::Result<()> {
    queue!(out, MoveTo(0, y as u16), Print(clipped(text, width)))
}

// Keep the current row on-screen when the menu is taller than the viewport.
fn visible_start(selected: usize, len: usize, capacity: usize) -> usize {
    selected
        .saturating_sub(capacity / 2)
        .min(len.saturating_sub(capacity))
}

fn draw_menu(
    out: &mut impl Write,
    title: &str,
    rows: &[String],
    selected: usize,
    adjusting: bool,
    gaps: &[usize],
) -> io::Result<()> {
    let (width, height) = dimensions();
    let width = width.saturating_sub(1);
    let header = title.lines().count().min(height.saturating_sub(2));
    let footer = usize::from(height > 1);
    let capacity = height - header - footer;
    queue!(out, Hide, Clear(ClearType::All))?;
    for (y, text) in title.lines().take(header).enumerate() {
        line(out, y, text, width)?;
    }
    let start = visible_start(selected, rows.len(), capacity);
    let show_gaps = rows.len() + gaps.len() <= capacity;
    let mut y = header;
    for (offset, row) in rows.iter().enumerate().skip(start).take(capacity) {
        if show_gaps && gaps.contains(&offset) {
            y += 1;
        }
        let marker = if offset == selected { '>' } else { ' ' };
        line(out, y, &format!("{marker} {}. {row}", offset + 1), width)?;
        y += 1;
    }
    if footer > 0 {
        let hint = if adjusting {
            "Left/Right: adjust | Up/Down: move | Enter/1-9: select | Esc: cancel"
        } else {
            "Up/Down: move | Enter: select | 1-9: select | Esc: cancel"
        };
        line(out, height - 1, hint, width)?;
    }
    out.flush()
}

fn draw_input(out: &mut impl Write, label: &str, field: &Field) -> io::Result<()> {
    let (width, height) = dimensions();
    let width = width.saturating_sub(1);
    let header = label.lines().count().min(height.saturating_sub(2));
    queue!(out, Hide, Clear(ClearType::All))?;
    for (y, text) in label.lines().take(header).enumerate() {
        line(out, y, text, width)?;
    }
    let prefix = width.min(2);
    let room = width.saturating_sub(prefix);
    // Reserve a cell at the caret, and scroll horizontally by whole characters.
    let mut start = field.cursor;
    let mut used = 0;
    while start > 0 {
        let cells = cell_budget(field.text[start - 1]);
        if used + cells >= room {
            break;
        }
        start -= 1;
        used += cells;
    }
    let before: String = field.text[start..field.cursor].iter().collect();
    let after: String = field.text[field.cursor..].iter().collect();
    let text = format!(
        "{}{}",
        clipped(&before, room),
        clipped(&after, room.saturating_sub(used))
    );
    line(out, header, &format!("{}{}", &"> "[..prefix], text), width)?;
    if height > header + 1 {
        line(
            out,
            height - 1,
            "Enter: accept | Esc: cancel | Ctrl-U: clear",
            width,
        )?;
    }
    // Use the terminal's own glyph positioning instead of guessed Unicode widths
    // for the caret: print the visible prefix again, then expose the cursor.
    queue!(
        out,
        MoveTo(0, header as u16),
        Print(&"> "[..prefix]),
        Print(before),
        Show
    )?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn navigate(code: KeyCode, selected: &mut usize, len: usize) -> MenuAction {
        menu_key(key(code), selected, len, false)
    }

    #[test]
    fn navigation_wraps_and_accepts() {
        let mut selected = 0;
        assert_eq!(navigate(KeyCode::Up, &mut selected, 3), MenuAction::Redraw);
        assert_eq!(selected, 2);
        navigate(KeyCode::Down, &mut selected, 3);
        assert_eq!(selected, 0);
        navigate(KeyCode::Down, &mut selected, 3);
        assert_eq!(
            navigate(KeyCode::Enter, &mut selected, 3),
            MenuAction::Finish(Some((1, 0)))
        );
        navigate(KeyCode::End, &mut selected, 3);
        assert_eq!(selected, 2);
        navigate(KeyCode::Home, &mut selected, 3);
        assert_eq!(selected, 0);
    }

    #[test]
    fn single_empty_and_invalid_menus() {
        assert_eq!(choose("unused", &[], usize::MAX).unwrap(), None);
        assert_eq!(adjust("unused", &[], usize::MAX).unwrap(), None);
        let mut selected = 0;
        navigate(KeyCode::Up, &mut selected, 1);
        navigate(KeyCode::Down, &mut selected, 1);
        assert_eq!(selected, 0);
        assert_eq!(
            navigate(KeyCode::Enter, &mut selected, 0),
            MenuAction::Finish(None)
        );
        assert_eq!(
            navigate(KeyCode::Char('9'), &mut selected, 3),
            MenuAction::Ignore
        );
    }

    #[test]
    fn shortcuts_cancel_modifiers_and_release() {
        let mut selected = 0;
        for n in 1..=9 {
            let code = KeyCode::Char(char::from(b'0' + n));
            assert_eq!(
                navigate(code, &mut selected, 9),
                MenuAction::Finish(Some((n as usize - 1, 0)))
            );
        }
        assert_eq!(
            navigate(KeyCode::Esc, &mut selected, 3),
            MenuAction::Finish(None)
        );
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(
            menu_key(ctrl_c, &mut selected, 3, false),
            MenuAction::Finish(None)
        );
        let release =
            KeyEvent::new_with_kind(KeyCode::Down, KeyModifiers::NONE, KeyEventKind::Release);
        assert_eq!(
            menu_key(release, &mut selected, 3, false),
            MenuAction::Ignore
        );
        let alt = KeyEvent::new(KeyCode::Char('1'), KeyModifiers::ALT);
        assert_eq!(menu_key(alt, &mut selected, 3, false), MenuAction::Ignore);
    }

    #[test]
    fn adjustments_are_opt_in() {
        let mut selected = 1;
        for (code, delta) in [
            (KeyCode::Left, -1),
            (KeyCode::Right, 1),
            (KeyCode::Enter, 0),
        ] {
            assert_eq!(
                menu_key(key(code), &mut selected, 3, true),
                MenuAction::Finish(Some((1, delta)))
            );
        }
        assert_eq!(
            navigate(KeyCode::Left, &mut selected, 3),
            MenuAction::Ignore
        );
        assert_eq!(
            navigate(KeyCode::Right, &mut selected, 3),
            MenuAction::Ignore
        );
    }

    #[test]
    fn viewport_keeps_selection_visible() {
        for len in 1..30 {
            for capacity in 1..10 {
                for selected in 0..len {
                    let start = visible_start(selected, len, capacity);
                    assert!(start <= selected && selected < start + capacity);
                    assert!(start + capacity.min(len) <= len);
                }
            }
        }
    }

    #[test]
    fn sanitization_and_width_budget() {
        assert_eq!(
            clipped("a\x1b[2J\r\n\x07\u{009b}\u{202e}z", 80),
            "a [2J     z"
        );
        assert_eq!(clipped("abc", 0), "");
        assert_eq!(clipped("a界b", 3), "a界");
        assert_eq!(clipped("a界b", 2), "a");
        let preview = "⣿".repeat(52);
        assert_eq!(clipped(&preview, 52), preview);
    }

    #[test]
    fn unicode_input_editing() {
        let mut field = Field::default();
        for c in "a界é".chars() {
            field.key(key(KeyCode::Char(c)));
        }
        field.key(key(KeyCode::Left));
        field.key(key(KeyCode::Backspace));
        assert_eq!(field.text.iter().collect::<String>(), "aé");
        field.key(key(KeyCode::Char('x')));
        field.key(key(KeyCode::Delete));
        assert_eq!(field.text.iter().collect::<String>(), "ax");
        field.key(key(KeyCode::Home));
        assert_eq!(field.cursor, 0);
        field.key(key(KeyCode::End));
        assert_eq!(field.cursor, 2);
        assert_eq!(field.key(key(KeyCode::Enter)), InputAction::Accept);
        assert_eq!(field.key(key(KeyCode::Esc)), InputAction::Cancel);
        assert_eq!(
            field.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            InputAction::Cancel
        );
        field.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(field.text.is_empty());
        assert_eq!(field.cursor, 0);
    }

    #[test]
    fn input_ignores_controls_releases_and_shortcuts() {
        let mut field = Field::default();
        for c in ['\x1b', '\n', '\x07', '\u{202e}'] {
            assert_eq!(field.key(key(KeyCode::Char(c))), InputAction::Ignore);
        }
        assert_eq!(
            field.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL)),
            InputAction::Ignore
        );
        assert_eq!(
            field.key(KeyEvent::new_with_kind(
                KeyCode::Char('x'),
                KeyModifiers::NONE,
                KeyEventKind::Release
            )),
            InputAction::Ignore
        );
        assert!(field.text.is_empty());
        assert_eq!(field.key(key(KeyCode::Enter)), InputAction::Accept);
    }
}
