//! Docker ▸ Daemon… : a modal list of discovered Docker contexts/endpoints.
//!
//! Nothing global changes until OK — the picker only reports the chosen
//! selection key. The desktop applies the switch.

use std::cell::Cell;
use std::rc::Rc;

use tv::dialog::{ButtonRowAlign, Dialog};
use tv::event::{Event, Key, MouseWheel};
use tv::widgets::ButtonFlags;
use tv::{Command, Context, DrawCtx, FieldValue, Rect, Role, View, ViewId, ViewState};

use crate::domain::docker::daemon::DaemonEntry;

/// Fixed dialog geometry (frame included).
const DIALOG_W: i32 = 72;
const DIALOG_H: i32 = 18;
/// Visible list rows (longer lists scroll).
const LIST_ROWS: usize = 12;

/// Centered picker rect for a desktop of `desktop`.
pub fn picker_rect(desktop: Rect) -> Rect {
    let size = desktop.b - desktop.a;
    let w = DIALOG_W.min(size.x.max(6));
    let h = DIALOG_H.min(size.y.max(6));
    let x = desktop.a.x + (size.x - w) / 2;
    let y = desktop.a.y + (size.y - h) / 2;
    Rect::new(x, y, x + w, y + h)
}

pub struct DaemonPickerDialog {
    dialog: Dialog,
    entries: Rc<Vec<DaemonEntry>>,
    cursor: Rc<Cell<usize>>,
}

impl DaemonPickerDialog {
    /// `current` is the active selection key; the cursor starts on it.
    pub fn new(bounds: Rect, entries: Vec<DaemonEntry>, current: &str) -> Self {
        let mut dialog = Dialog::new(bounds, Some("Docker daemon".to_string()));
        let w = bounds.b.x - bounds.a.x;
        let h = bounds.b.y - bounds.a.y;
        dialog.button_row(
            &[
                (
                    "~O~K",
                    Command::OK,
                    ButtonFlags {
                        default: true,
                        ..Default::default()
                    },
                ),
                ("~C~ancel", Command::CANCEL, ButtonFlags::default()),
            ],
            ButtonRowAlign::Right,
        );
        let start = entries.iter().position(|e| e.name == current).unwrap_or(0);
        let entries = Rc::new(entries);
        let cursor = Rc::new(Cell::new(start));
        // LAST: the list takes the keys. Its rect stops at the button row so a
        // click on OK/Cancel never hits this view first.
        let rows = DaemonRowsView {
            st: ViewState::new(Rect::new(1, 1, w - 1, h - 3)),
            entries: Rc::clone(&entries),
            cursor: Rc::clone(&cursor),
            current: current.to_string(),
        };
        dialog.insert_child(Box::new(rows));
        Self {
            dialog,
            entries,
            cursor,
        }
    }

    /// The highlighted entry's selection key — what OK commits.
    pub fn selected(&self) -> Option<&str> {
        self.entries.get(self.cursor.get()).map(|e| e.name.as_str())
    }

    /// Index the cursor rests on (tests).
    pub fn cursor(&self) -> usize {
        self.cursor.get()
    }
}

struct DaemonRowsView {
    st: ViewState,
    entries: Rc<Vec<DaemonEntry>>,
    cursor: Rc<Cell<usize>>,
    current: String,
}

impl View for DaemonRowsView {
    fn state(&self) -> &ViewState {
        &self.st
    }
    fn state_mut(&mut self) -> &mut ViewState {
        &mut self.st
    }

    fn handle_event(&mut self, ev: &mut Event, _ctx: &mut Context) {
        match ev {
            Event::MouseDown(m) if m.buttons.left => {
                let (x, y) = (m.position.x, m.position.y);
                if (1..(self.st.size.x - 1)).contains(&x) && (0..LIST_ROWS as i32).contains(&y) {
                    let first = self.cursor.get().saturating_sub(LIST_ROWS - 1);
                    let idx = first + y as usize;
                    if idx < self.entries.len() {
                        self.cursor.set(idx);
                        ev.clear();
                    }
                }
            }
            Event::MouseWheel(m) => {
                let delta = match m.wheel {
                    MouseWheel::Up => -3,
                    MouseWheel::Down => 3,
                    _ => 0,
                };
                if delta != 0 && !self.entries.is_empty() {
                    let last = self.entries.len().saturating_sub(1) as i32;
                    let next = (self.cursor.get() as i32 + delta).clamp(0, last);
                    self.cursor.set(next as usize);
                    ev.clear();
                }
            }
            _ => {}
        }
    }

    fn draw(&mut self, ctx: &mut DrawCtx) {
        let n = self.entries.len();
        if n == 0 {
            ctx.put_str(1, 1, "No daemons found.", ctx.style(Role::Error));
            return;
        }
        let cur = self.cursor.get().min(n - 1);
        let first = cur.saturating_sub(LIST_ROWS - 1);
        let normal = ctx.style(Role::ListNormal);
        let focused = ctx.style(Role::ListFocused);
        let info = ctx.style(Role::Info);
        let width = (self.st.size.x - 4).max(10) as usize;
        for (row, i) in (first..n.min(first + LIST_ROWS)).enumerate() {
            let entry = &self.entries[i];
            let mark = if i == cur { "»" } else { " " };
            let flag = if entry.name == self.current { "✓" } else { " " };
            let style = if i == cur { focused } else { normal };
            // "» ✓ name  host" - keep host visible, trim to width.
            let mut line = format!("{mark} {flag} {}  {}", entry.name, entry.host);
            if line.chars().count() > width {
                line = line.chars().take(width).collect();
            }
            // pad to width for clean highlight
            let pad = width.saturating_sub(line.chars().count());
            let mut out = line;
            out.extend(std::iter::repeat(' ').take(pad));
            ctx.put_str(1, row as i32, &out, style);
        }
        // Show highlighted endpoint on footer line.
        let footer_y = LIST_ROWS as i32;
        let entry = &self.entries[cur];
        let mut footer = format!("endpoint: {}", entry.host);
        if footer.chars().count() > width {
            footer = footer.chars().take(width).collect();
        }
        let pad = width.saturating_sub(footer.chars().count());
        let mut out = footer;
        out.extend(std::iter::repeat(' ').take(pad));
        ctx.put_str(1, footer_y, &out, info);
        ctx.put_str(
            1,
            footer_y + 1,
            "↑↓ · type to jump · Enter selects",
            info,
        );
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

impl View for DaemonPickerDialog {
    fn state(&self) -> &ViewState {
        self.dialog.state()
    }
    fn state_mut(&mut self) -> &mut ViewState {
        self.dialog.state_mut()
    }

    fn draw(&mut self, ctx: &mut DrawCtx) {
        self.dialog.draw(ctx);
    }

    fn handle_event(&mut self, ev: &mut Event, ctx: &mut Context) {
        if let Event::KeyDown(ke) = ev {
            let last = self.entries.len().saturating_sub(1);
            let cur = self.cursor.get().min(last);
            match ke.key {
                Key::Down => self.cursor.set((cur + 1).min(last)),
                Key::Up => self.cursor.set(cur.saturating_sub(1)),
                Key::PageDown => self.cursor.set((cur + 6).min(last)),
                Key::PageUp => self.cursor.set(cur.saturating_sub(6)),
                Key::Home => self.cursor.set(0),
                Key::End => self.cursor.set(last),
                Key::Enter => {
                    ctx.end_modal(Command::OK);
                    ev.clear();
                    return;
                }
                Key::Esc => {
                    ctx.end_modal(Command::CANCEL);
                    ev.clear();
                    return;
                }
                Key::Char(c) => {
                    let n = self.entries.len();
                    if n == 0 {
                        return;
                    }
                    let start = self.cursor.get().min(n.saturating_sub(1));
                    if let Some(step) = (0..n).find(|&step| {
                        let idx = (start + step) % n;
                        self.entries[idx]
                            .name
                            .to_lowercase()
                            .starts_with(&c.to_lowercase().to_string())
                    }) {
                        self.cursor.set((start + step) % n);
                        ev.clear();
                    }
                    return;
                }
                _ => {
                    self.dialog.handle_event(ev, ctx);
                    return;
                }
            }
            ev.clear();
            return;
        }
        if let Event::Command(cmd) = ev {
            match *cmd {
                Command::OK => {
                    ctx.end_modal(Command::OK);
                    ev.clear();
                    return;
                }
                Command::CANCEL => {
                    ctx.end_modal(Command::CANCEL);
                    ev.clear();
                    return;
                }
                _ => {}
            }
        }
        self.dialog.handle_event(ev, ctx);
    }

    /// The pump reads the modal's record on a non-cancel close.
    fn value(&self) -> Option<FieldValue> {
        self.selected().map(|s| FieldValue::Text(s.to_string()))
    }

    fn find_mut(&mut self, id: ViewId) -> Option<&mut dyn View> {
        self.dialog.find_mut(id)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::docker::daemon::{DaemonEntry, DaemonTarget};
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use tv::{Deferred, KeyEvent, TimerQueue};

    fn entries() -> Vec<DaemonEntry> {
        vec![
            DaemonEntry {
                name: "default".into(),
                host: "unix:///var/run/docker.sock".into(),
                target: DaemonTarget::LocalDefaults,
            },
            DaemonEntry {
                name: "kata".into(),
                host: "unix:///run/docker-kata.sock".into(),
                target: DaemonTarget::Unix(PathBuf::from("/run/docker-kata.sock")),
            },
            DaemonEntry {
                name: "remote".into(),
                host: "http://10.0.0.2:2375".into(),
                target: DaemonTarget::Http("http://10.0.0.2:2375".into()),
            },
        ]
    }

    fn dialog(current: &str) -> DaemonPickerDialog {
        DaemonPickerDialog::new(Rect::new(0, 0, DIALOG_W, DIALOG_H), entries(), current)
    }

    fn drive(dlg: &mut DaemonPickerDialog, ev: Event) -> Vec<Deferred> {
        let mut out: VecDeque<Event> = VecDeque::new();
        let mut timers = TimerQueue::new();
        let mut deferred: Vec<Deferred> = Vec::new();
        {
            let mut ctx = Context::new(&mut out, &mut timers, 0, &mut deferred);
            let mut ev = ev;
            dlg.handle_event(&mut ev, &mut ctx);
        }
        deferred
    }

    fn key(dlg: &mut DaemonPickerDialog, key: Key) -> Vec<Deferred> {
        drive(
            dlg,
            Event::KeyDown(KeyEvent::new(key, Default::default())),
        )
    }

    fn ended_modal(deferred: &[Deferred]) -> bool {
        !deferred.is_empty()
    }

    #[test]
    fn cursor_starts_on_current_and_arrows_page_clamp() {
        let mut dlg = dialog("kata");
        assert_eq!(dlg.selected(), Some("kata"));
        key(&mut dlg, Key::Down);
        assert_eq!(dlg.selected(), Some("remote"));
        key(&mut dlg, Key::Down);
        assert_eq!(dlg.selected(), Some("remote"), "clamps at bottom");
        key(&mut dlg, Key::End);
        assert_eq!(dlg.selected(), Some("remote"));
        key(&mut dlg, Key::Home);
        assert_eq!(dlg.selected(), Some("default"));
        key(&mut dlg, Key::Up);
        assert_eq!(dlg.selected(), Some("default"), "clamps at top");
        key(&mut dlg, Key::PageDown);
        assert_eq!(dlg.selected(), Some("remote"), "page clamps at bottom");
        key(&mut dlg, Key::PageUp);
        assert_eq!(dlg.selected(), Some("default"), "page clamps at top");
    }

    #[test]
    fn enter_returns_selected_name_and_esc_cancels() {
        let mut dlg = dialog("default");
        key(&mut dlg, Key::Down); // kata
        let d = key(&mut dlg, Key::Enter);
        assert!(ended_modal(&d), "Enter should end modal");
        assert_eq!(dlg.selected(), Some("kata"));
        assert_eq!(dlg.value(), Some(FieldValue::Text("kata".to_string())));

        let mut dlg = dialog("kata");
        let d = key(&mut dlg, Key::Esc);
        assert!(ended_modal(&d), "Esc should end modal");
        // Desktop ignores on CANCEL; cursor still points at current.
        assert_eq!(dlg.selected(), Some("kata"));
    }

    #[test]
    fn type_to_select_jumps() {
        let mut dlg = dialog("default");
        key(&mut dlg, Key::Char('r'));
        assert_eq!(dlg.selected(), Some("remote"));
        key(&mut dlg, Key::Char('k'));
        assert_eq!(dlg.selected(), Some("kata"));
    }
}
