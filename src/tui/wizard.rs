//! Update wizard (Outdated tab, key `u`): pick services, pick the git mode, confirm, run `strig update` as a subprocess.
use super::widgets::accent;
use ratatui::{layout::{Constraint, Layout, Rect}, style::{Color, Modifier, Style}, text::{Line, Span}, widgets::{Block, BorderType, Borders, Cell, Clear, Padding, Paragraph, Row, Table, TableState, Wrap}, Frame};

pub(super) struct Item { pub image: String, pub stack: String, pub service: String, pub from: String, pub to: String, pub on: bool }
#[derive(PartialEq)]
pub(super) enum Step { Select, Git, Confirm, Running, Done(Result<String, String>) }
pub(super) const GIT: [(&str, &str); 3] = [("files only", "write the compose/.env files, nothing else"), ("commit", "write files and commit them (one commit per stack)"), ("branch", "new branch, commit there")];

pub(super) struct Wizard { pub preview: Option<(Vec<String>, Result<String, String>)>, pub scroll: u16, pub raw: bool, pub major: bool, pub items: Vec<Item>, pub step: Step, pub git: usize, pub cur: usize }

impl Wizard {
    /// From the Outdated tab rows `[stack, service, image, note]`; only rows of the form `a -> b` can be updated. Everything starts selected.
    pub(super) fn new(rows: &[Vec<String>]) -> Option<Wizard> {
        let items: Vec<Item> = rows.iter().filter_map(|r| {
            let (from, to) = r.get(3)?.split(" (").next()?.split_once(" -> ")?;
            Some(Item { image: r[2].clone(), stack: r[0].clone(), service: r[1].clone(), from: from.trim().to_string(), to: to.trim().to_string(), on: true })
        }).collect();
        (!items.is_empty()).then_some(Wizard { preview: None, scroll: 0, raw: false, major: false, items, step: Step::Select, git: 0, cur: 0 })
    }
    /// True if `new` would open: at least one row is updatable.
    pub(super) fn possible(rows: &[Vec<String>]) -> bool { Wizard::new(rows).is_some() }
    pub(super) fn selected(&self) -> usize { self.items.iter().filter(|i| i.on).count() }
    /// Arguments for `strig`: exactly the selected services of any stack.
    pub(super) fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = vec!["update".into(), "--all".into()];
        for i in self.items.iter().filter(|i| i.on) { a.push("--include".into()); a.push(format!("{}/{}", i.stack, i.service)); }
        if self.major { a.push("--major".into()); }
        match self.git { 1 => a.push("--commit".into()), 2 => a.push("--branch".into()), _ => {} }
        a
    }
    /// Branch `strig update --all --branch` creates.
    pub(super) fn branch(&self) -> String {
        // the wizard always passes `--all` (selection by --include), so the all-stacks name applies
        format!("strig/update-{}", crate::update::today())
    }
    /// The arguments of the exact preview: the real run plus `--dry-run`, without git options.
    pub(super) fn dry_args(&self) -> Vec<String> {
        let mut a = self.args();
        a.retain(|x| x != "--commit" && x != "--branch");
        a.push("--dry-run".into());
        a
    }
    /// Handles a key; returns true when the wizard should start the subprocess.
    pub(super) fn key(&mut self, c: ratatui::crossterm::event::KeyCode) -> Action {
        use ratatui::crossterm::event::KeyCode::*;
        let n = if self.step == Step::Select { self.items.len() } else { GIT.len() };
        match (&self.step, c) {
            (Step::Running, _) => {}
            (Step::Done(_), Char('d')) => self.raw = !self.raw,
            (Step::Done(_), _) => return Action::Close,
            (_, Esc | Char('q')) => return Action::Close,
            (Step::Select | Step::Git, Down | Char('j')) => { let v = if self.step == Step::Select { &mut self.cur } else { &mut self.git }; *v = (*v + 1).min(n - 1); }
            (Step::Select | Step::Git, Up | Char('k')) => { let v = if self.step == Step::Select { &mut self.cur } else { &mut self.git }; *v = v.saturating_sub(1); }
            (Step::Select, Char(' ')) => self.items[self.cur].on = !self.items[self.cur].on,
            (Step::Select, Char('s')) => { let st = self.items[self.cur].stack.clone(); let on = !self.items.iter().filter(|i| i.stack == st).all(|i| i.on); self.items.iter_mut().filter(|i| i.stack == st).for_each(|i| i.on = on); }
            (Step::Select, Char('a')) => self.items.iter_mut().for_each(|i| i.on = true),
            (Step::Select, Char('n')) => self.items.iter_mut().for_each(|i| i.on = false),
            (Step::Select, Enter | Right) if self.selected() > 0 => self.step = Step::Git,
            (Step::Git, Char(d @ '1'..='3')) => self.git = d as usize - '1' as usize,
            (Step::Git, Enter | Right) => { self.step = Step::Confirm; self.scroll = 0; self.preview = None; return Action::Preview; }
            (Step::Git, Left | Backspace) => self.step = Step::Select,
            (Step::Confirm, Down | Char('j')) => self.scroll += 1,
            (Step::Confirm, Up | Char('k')) => self.scroll = self.scroll.saturating_sub(1),
            (Step::Confirm, Left | Backspace) => self.step = Step::Git,
            (Step::Confirm, Enter | Char('y')) if matches!(&self.preview, Some((a, Ok(_))) if *a == self.dry_args()) => { self.step = Step::Running; return Action::Run; }
            _ => {}
        }
        Action::None
    }
    /// Window size for the current step: fits the content, centred, at most the whole area.
    pub(super) fn area(&self, a: Rect) -> Rect {
        let rows = match self.step { Step::Select => self.items.len() as u16 + 4, Step::Git => 3 * GIT.len() as u16 + 3, Step::Confirm => self.selected() as u16 * 3 + self.items.iter().filter(|i| i.on).map(|i| &i.stack).collect::<std::collections::BTreeSet<_>>().len() as u16 + 8, _ => 12 };
        let w = (a.width.saturating_sub(4)).min(100).max(60.min(a.width));
        let h = (rows + 4).min(a.height.saturating_sub(2)).max(8.min(a.height));
        Rect::new(a.x + (a.width - w) / 2, a.y + (a.height - h) / 2, w, h)
    }
    /// Bar for the title: `● Select ─ ○ Git ─ ○ Confirm ─ ○ Done`, the current step in the accent colour.
    fn bar(&self) -> Line<'static> {
        let cur = match self.step { Step::Select => 0, Step::Git => 1, Step::Confirm => 2, _ => 3 };
        let mut v = vec![Span::raw(" ")];
        for (i, n) in ["Select", "Git", "Confirm", "Done"].iter().enumerate() {
            if i > 0 { v.push(Span::styled(" ─ ", Style::new().add_modifier(Modifier::DIM))); }
            let st = if i == cur { Style::new().fg(accent()).add_modifier(Modifier::BOLD) } else if i < cur { Style::new().fg(Color::Green) } else { Style::new().add_modifier(Modifier::DIM) };
            v.push(Span::styled(format!("{} {n}", if i < cur { "✔" } else if i == cur { "●" } else { "○" }), st));
        }
        v.push(Span::raw(" "));
        Line::from(v)
    }
    pub(super) fn draw(&self, f: &mut Frame, area: Rect, spin: &str) {
        let blk = Block::new().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::new().fg(accent())).title(self.bar()).padding(Padding::horizontal(1));
        let inner = blk.inner(area);
        f.render_widget(Clear, area);
        f.render_widget(blk, area);
        let dim = Style::new().add_modifier(Modifier::DIM);
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let [body, foot] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
        let key = |k: &'static str, d: &'static str| [Span::styled(k, Style::new().fg(accent()).add_modifier(Modifier::BOLD)), Span::styled(format!(" {d}   "), dim)];
        let hint: Vec<Span> = match &self.step {
            Step::Select => [key("↑↓", "move"), key("Space", "toggle"), key("s", "stack"), key("a", "all"), key("n", "none"), key("Enter", "next"), key("Esc", "cancel")].concat(),
            Step::Git => [key("↑↓ 1-3", "choose"), key("Enter", "next"), key("←", "back"), key("Esc", "cancel")].concat(),
            Step::Confirm => [key("↑↓", "scroll"), key("Enter", if matches!(&self.preview, Some((a, Ok(_))) if *a == self.dry_args()) { "run" } else { "(wait)" }), key("←", "back"), key("Esc", "cancel")].concat(),
            Step::Running => vec![Span::styled("running…", dim)],
            Step::Done(_) => [key("d", "raw output"), key("any key", "close")].concat(),
        };
        f.render_widget(Paragraph::new(Line::from(hint)), foot);
        match &self.step {
            Step::Select => {
                let [h, t] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(body);
                let sel = self.selected();
                f.render_widget(Paragraph::new(vec![Line::from(vec![Span::styled(format!("{sel} of {} selected", self.items.len()), bold), Span::styled(if self.major { "  ·  major updates included" } else { "  ·  major updates off (m in the tab)" }, dim)])]), h);
                let rows = self.items.iter().enumerate().map(|(n, i)| {
                    let first = n == 0 || self.items[n - 1].stack != i.stack;
                    let (k, kc) = kind(&i.from, &i.to);
                    let base = if i.on { Style::new() } else { dim };
                    Row::new(vec![
                        Cell::from(if i.on { "✔" } else { "○" }).style(if i.on { Style::new().fg(Color::Green).add_modifier(Modifier::BOLD) } else { dim }),
                        Cell::from(if first { i.stack.clone() } else { String::new() }).style(Style::new().add_modifier(Modifier::BOLD)), Cell::from(i.service.clone()), Cell::from(i.from.clone()),
                        Cell::from(Line::from(vec![Span::styled("→ ", dim), Span::styled(i.to.clone(), Style::new().fg(kc))])), Cell::from(k).style(Style::new().fg(kc)),
                    ]).style(base)
                });
                let w = [Constraint::Length(2), Constraint::Length(self.items.iter().map(|i| i.stack.len()).max().unwrap_or(5).max(5) as u16), Constraint::Min(8), Constraint::Length(14), Constraint::Length(16), Constraint::Length(6)];
                let tbl = Table::new(rows, w).column_spacing(2).highlight_symbol("▌").row_highlight_style(Style::new().bg(super::widgets::selected()).add_modifier(Modifier::BOLD))
                    .header(Row::new(["", "STACK", "SERVICE", "CURRENT", "NEW", "KIND"]).style(Style::new().fg(accent()).add_modifier(Modifier::BOLD)));
                f.render_stateful_widget(tbl, t, &mut TableState::default().with_selected(Some(self.cur)).with_offset(self.cur.saturating_sub((t.height as usize).saturating_sub(3))));
            }
            Step::Git => {
                let [h, cards] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(body);
                f.render_widget(Paragraph::new(Line::styled("What should happen with the changes?", bold)), h);
                let areas = Layout::vertical(vec![Constraint::Length(3); GIT.len()]).split(cards);
                for (i, (n, d)) in GIT.iter().enumerate() {
                    let on = i == self.git;
                    let col = if on { accent() } else { Color::DarkGray };
                    let extra = if i == 2 { format!(" → {}", self.branch()) } else { String::new() };
                    let blk = Block::new().borders(Borders::ALL).border_type(if on { BorderType::Thick } else { BorderType::Rounded }).border_style(Style::new().fg(col))
                        .title(Span::styled(format!(" {} {}  {n} ", if on { "◉" } else { "○" }, i + 1), if on { Style::new().fg(accent()).add_modifier(Modifier::BOLD) } else { dim }));
                    f.render_widget(Paragraph::new(Line::from(vec![Span::styled(*d, if on { Style::new() } else { dim }), Span::styled(extra, Style::new().fg(Color::Yellow))])).block(blk), areas[i]);
                }
            }
            Step::Confirm => {
                let mut v = vec![Line::styled(format!("{} images will be changed", self.selected()), bold)];
                match &self.preview {
                    Some((a, Ok(text))) if *a == self.dry_args() => {
                        v.push(Line::styled("exact preview (strig update --dry-run)", Style::new().fg(Color::Green)));
                        for l in text.lines() {
                            v.push(match (l.strip_prefix("- "), l.strip_prefix("+ ")) {
                                (Some(_), _) => Line::styled(format!("  {l}"), Style::new().fg(Color::Red)),
                                (_, Some(_)) => Line::styled(format!("  {l}"), Style::new().fg(Color::Green)),
                                _ => Line::styled(l.to_string(), bold),
                            });
                        }
                    }
                    other => {
                        match other { Some((a, Err(e))) if *a == self.dry_args() => v.push(Line::styled(format!("✖ preview failed, Enter is disabled: {}", e.lines().last().unwrap_or("")), Style::new().fg(Color::Red))), _ => v.push(Line::styled(format!("{spin} computing the exact changes… (approximation below)"), dim)) }
                        let mut last = String::new();
                        for i in self.items.iter().filter(|i| i.on) {
                            let (file, old, new) = diff(i);
                            if i.stack != last { v.push(Line::raw("")); v.push(Line::styled(format!("stacks/{}/", i.stack), bold)); last = i.stack.clone(); }
                            v.push(Line::styled(format!("  {file} · {}", i.service), dim));
                            v.push(Line::styled(format!("  - {old}"), Style::new().fg(Color::Red).add_modifier(Modifier::DIM)));
                            v.push(Line::styled(format!("  + {new}"), Style::new().fg(Color::Green).add_modifier(Modifier::DIM)));
                        }
                    }
                }
                v.push(Line::raw(""));
                v.push(Line::from(vec![Span::styled("git   ", dim), Span::raw(GIT[self.git].0)]));
                v.push(Line::from(vec![Span::styled("runs  ", dim), Span::styled(format!("strig {}", self.args().join(" ")), Style::new().fg(accent()))]));
                v.push(Line::styled("Nothing is deployed; run `strig deploy <stack>` afterwards.", dim));
                let skip = (v.len() as u16).saturating_sub(body.height);
                f.render_widget(Paragraph::new(v).wrap(Wrap { trim: false }).scroll((if self.scroll > skip { skip } else { self.scroll }, 0)), body);
            }
            Step::Running => f.render_widget(Paragraph::new(Line::styled(format!("{spin} updating {} images…", self.selected()), Style::new().fg(accent()))), body),
            Step::Done(r) => {
                let (ok, text) = match r { Ok(t) => (true, t), Err(e) => (false, e) };
                let mut stacks: Vec<String> = vec![];
                for i in self.items.iter().filter(|i| i.on) { if !stacks.contains(&i.stack) { stacks.push(i.stack.clone()); } }
                let mut v = vec![Line::styled(if ok { "Update finished" } else { "Update finished with problems" }, Style::new().fg(if ok { Color::Green } else { Color::Red }).add_modifier(Modifier::BOLD)), Line::raw("")];
                if self.raw { v.extend(text.lines().map(|l| Line::raw(l.to_string()))); }
                else {
                    let (per, rest) = summarize(text, &stacks);
                    for (st, good, d) in per { v.push(Line::from(vec![Span::styled(if good { "✔ " } else { "✖ " }, Style::new().fg(if good { Color::Green } else { Color::Red }).add_modifier(Modifier::BOLD)), Span::styled(format!("{st:<14}"), bold), Span::raw(d)])); }
                    v.extend(rest.into_iter().map(|l| Line::styled(l, dim)));
                    if ok { v.push(Line::raw("")); v.push(Line::styled("Not deployed yet: strig deploy <stack> --wait", dim)); }
                }
                f.render_widget(Paragraph::new(v).wrap(Wrap { trim: false }), body);
            }
        }
    }
}

/// What changes for one item: (file, old line, new line). A tag taken from a variable (`repo:${VAR:-latest}`) changes `VAR` in `.env`, otherwise the `image:` line in `compose.yml`.
/// A digest pin (`@sha256:...`) is renewed by `strig update`, so the new line only shows the tag.
fn diff(i: &Item) -> (&'static str, String, String) {
    if let Some(s) = i.image.find("${") {
        let name: String = i.image[s + 2..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        return (".env", format!("{name}={}", i.from), format!("{name}={}", i.to));
    }
    let (head, dig) = match i.image.split_once('@') { Some((h, d)) => (h, Some(d)), None => (i.image.as_str(), None) };
    let repo = head.rsplit_once(':').filter(|(r, _)| !r.is_empty() && !head[r.len()..].contains('/')).map_or(head, |(r, _)| r);
    ("compose.yml", format!("image: {}", i.image), format!("image: {repo}:{}{}", i.to, if dig.is_some() { "@<new digest>" } else { "" }))
}

/// Per stack (ok, one-line summary) from the output of `strig update`, plus the lines that belong to no stack.
/// A stack's lines start with its name; any `skipped`/`error`/`aborted` makes it a failure.
fn summarize(text: &str, stacks: &[String]) -> (Vec<(String, bool, String)>, Vec<String>) {
    let mut rest = vec![];
    let mut per: Vec<(String, bool, Vec<String>)> = stacks.iter().map(|s| (s.clone(), true, vec![])).collect();
    for l in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("summary:")) {
        let (head, tail) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        let head = head.trim_end_matches(':');
        let Some(e) = per.iter_mut().find(|e| e.0 == head) else { rest.push(l.trim().to_string()); continue };
        let t = tail.trim();
        if ["skipped", "error", "aborted", "failed"].iter().any(|w| t.contains(w)) { e.1 = false; }
        if t.starts_with("files") && t.contains("written") { e.2.push(format!("{} written", t.split_whitespace().nth(1).and_then(|p| p.rsplit('/').next()).unwrap_or("files"))); }
        else if t.starts_with("files") { continue; } // "files changed, NOT deployed; run ..." is said once below
        else { e.2.push(t.to_string()); }
    }
    (per.into_iter().map(|(s, ok, d)| { let d = if d.is_empty() { "no changes".to_string() } else { d.join(" · ") }; (s, ok, d) }).collect(), rest)
}

/// `patch` / `minor` / `major` from the first differing numeric part, with its colour (0.x: the minor part counts as major, as in `strig`).
fn kind(from: &str, to: &str) -> (&'static str, Color) {
    let n = |t: &str| t.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse::<u64>().ok()).collect::<Vec<_>>();
    let (a, b) = (n(from), n(to));
    match a.iter().zip(&b).position(|(x, y)| x != y) {
        Some(0) => ("major", Color::Red),
        Some(1) if a.first() == Some(&0) => ("major", Color::Red),
        Some(1) => ("minor", Color::Yellow),
        _ => ("patch", Color::Green),
    }
}

#[derive(PartialEq, Debug)]
pub(super) enum Action { None, Close, Run, Preview }

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyCode::*;
    fn rows() -> Vec<Vec<String>> {
        let r = |s: &str, v: &str, n: &str| vec![s.to_string(), v.into(), format!("o/{v}:1"), n.into()];
        vec![r("a", "x", "1 -> 1.1 (major available: 2, use --major)"), r("a", "y", "1 -> 1.2"), r("b", "z", "latest, registry digest sha256:x"), r("b", "w", "1 -> 1.3")]
    }
    #[test]
    fn builds_args_from_selection() {
        let mut w = Wizard::new(&rows()).unwrap();
        assert_eq!(w.items.len(), 3); // the `latest` row cannot be updated
        assert_eq!(w.items[0].to, "1.1");
        assert_eq!(w.key(Char(' ')), Action::None); // deselect a/x
        assert_eq!(w.args(), ["update", "--all", "--include", "a/y", "--include", "b/w"]);
        w.key(Enter); w.key(Char('3'));
        assert_eq!(w.key(Enter), Action::Preview);
        assert!(w.step == Step::Confirm && w.args().last().unwrap() == "--branch");
        assert_eq!(w.dry_args(), ["update", "--all", "--include", "a/y", "--include", "b/w", "--dry-run"]);
        assert_eq!(w.key(Char('y')), Action::None); // no preview yet: not allowed to run
        w.preview = Some((w.dry_args(), Ok(String::new())));
        assert_eq!(w.key(Char('y')), Action::Run);
        assert_eq!(w.key(Esc), Action::None); // running: ignored
    }
    #[test]
    fn summary_per_stack() {
        let t = "a              files   /h/stacks/a/compose.yml written\na              files changed, NOT deployed; run: strig deploy a --wait\nb              committed: chore(b): update images\nb: skipped\nsummary: x\npushed main";
        let (per, rest) = summarize(t, &["a".into(), "b".into(), "c".into()]);
        assert_eq!(per[0], ("a".to_string(), true, "compose.yml written".to_string()));
        assert_eq!(per[1], ("b".to_string(), false, "committed: chore(b): update images · skipped".to_string()));
        assert_eq!(per[2], ("c".to_string(), true, "no changes".to_string()));
        assert_eq!(rest, ["pushed main"]);
    }
    #[test]
    fn diffs() {
        let it = |image: &str, from: &str| Item { image: image.into(), stack: "a".into(), service: "x".into(), from: from.into(), to: "2".into(), on: true };
        assert_eq!(diff(&it("o/x:1", "1")), ("compose.yml", "image: o/x:1".into(), "image: o/x:2".into()));
        assert_eq!(diff(&it("localhost:5000/x:1@sha256:z", "1")).2, "image: localhost:5000/x:2@<new digest>");
        assert_eq!(diff(&it("ghcr.io/o/x:${APP_VERSION:-latest}", "1")), (".env", "APP_VERSION=1".into(), "APP_VERSION=2".into()));
    }
    #[test]
    fn kinds() {
        assert_eq!(kind("3.0.4", "3.1.17").0, "minor");
        assert_eq!(kind("3.0.4", "3.0.5").0, "patch");
        assert_eq!(kind("1.9", "2.0").0, "major");
        assert_eq!(kind("0.217.0", "0.219.0").0, "major");
    }
    #[test]
    fn needs_a_selection() {
        let mut w = Wizard::new(&rows()).unwrap();
        w.key(Char('n')); w.key(Enter);
        assert!(w.step == Step::Select);
        assert!(Wizard::new(&[]).is_none());
    }
}
