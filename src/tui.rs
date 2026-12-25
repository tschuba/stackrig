//! Read-only dashboard: the `strig ls` table and the `strig drift` view (Tab cycles), `/` filter, `r` refreshes from the hosts in the background.
use crate::ops::{self, Live, Stack};
use ratatui::{crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind}, layout::Constraint, widgets::{Block, BorderType, Borders, Clear}, style::{Modifier, Style}, style::Color, text::{Line, Span}, widgets::{TableState, Paragraph}, layout::Layout, DefaultTerminal, Frame};
use std::{collections::BTreeMap, sync::mpsc, time::Duration};

mod widgets;
mod wizard;
use widgets::{accent, severity, table, toggle_light};
const COLS: [&str; 8] = ["stack", "host", "state", "service", "image", "tag", "domains", "auth"];
const DCOLS: [&str; 3] = ["host", "stack", "drift"];
const CCOLS: [&str; 2] = ["level", "check"];
const OCOLS: [&str; 4] = ["stack", "service", "image", "update"];
type Cont = Vec<(String, String, String)>;
enum Msg { Live(String, Result<Cont, String>), Drift(Result<(Vec<ops::Finding>, Vec<(String, String)>), String>), Doctor(Result<Vec<crate::doctor::Line>, String>), OutdatedPart(u64, Vec<Vec<String>>), OutdatedDone(u64), Preview(Vec<String>, Result<String, String>), Wizard(Result<String, String>) }
const HCOLS: [&str; 6] = ["host", "state", "containers", "running", "stacks", "note"];
const TABS: [(Tab, &str); 5] = [(Tab::Stacks, "Stacks"), (Tab::Drift, "Drift"), (Tab::Doctor, "Doctor"), (Tab::Outdated, "Outdated"), (Tab::Hosts, "Hosts")];
const GCOLS: [&str; 5] = ["stack", "host", "state", "services", "domains"];
const DETAIL: [&str; 6] = ["service", "state", "image", "tag", "domains", "auth"];
#[derive(PartialEq, Clone, Copy)]
enum Tab { Stacks, Drift, Doctor, Outdated, Hosts }

struct App { stacks: Vec<Stack>, ssh: BTreeMap<String, String>, live: Live, conts: BTreeMap<String, Cont>, grouped: bool, detail: bool, errs: BTreeMap<String, String>, querying: std::collections::BTreeSet<String>, tab: Tab, drift: Option<Vec<Vec<String>>>, drift_pending: bool, doctor: Option<Vec<Vec<String>>>, doctor_pending: bool, outdated: Option<Vec<Vec<String>>>, outdated_pending: bool, filter: String, typing: bool, help: bool, sort: u8, auto: bool, updated: Option<std::time::Instant>, outdated_at: Option<std::time::Instant>, force: bool, major: bool, run_id: u64, cancel: std::sync::Arc<std::sync::atomic::AtomicBool>, wiz: Option<wizard::Wizard>, note: Option<&'static str>, tab_x: Vec<(u16, u16)>, list: ratatui::layout::Rect, table: TableState, tx: mpsc::Sender<Msg>, rx: mpsc::Receiver<Msg> }

impl App {
    fn cols(&self) -> &'static [&'static str] { match self.tab { Tab::Stacks if self.grouped => &GCOLS, Tab::Stacks => &COLS, Tab::Drift => &DCOLS, Tab::Doctor => &CCOLS, Tab::Outdated => &OCOLS, Tab::Hosts => &HCOLS } }
    fn rows(&self) -> Vec<Vec<String>> {
        let f = self.filter.to_lowercase();
        let all = match self.tab { Tab::Stacks if self.grouped => self.stack_rows(), Tab::Stacks => self.svc_rows(None, &COLS), Tab::Drift => self.drift.clone().unwrap_or_default(), Tab::Doctor => self.doctor.clone().unwrap_or_default(), Tab::Outdated => self.outdated.clone().unwrap_or_default(), Tab::Hosts => self.host_rows() };
        let mut v: Vec<Vec<String>> = all.into_iter().filter(|r| f.is_empty() || r.iter().any(|c| c.to_lowercase().contains(&f))).collect();
        match self.sort { 1 => v.sort_by_key(|r| r.iter().map(|c| severity(c)).min()), 2 => v.sort_by(|a, b| a[0].to_lowercase().cmp(&b[0].to_lowercase())), _ => {} }
        v
    }
    /// State of one service from the container list: its container state, `missing` (stack up, service not), `not deployed`, or `?` (host not queried).
    fn svc_state(&self, host: &str, stack: &str, svc: &str) -> String {
        let Some(c) = self.conts.get(host) else { return if self.querying.contains(host) { "…" } else { "?" }.into() };
        let mine: Vec<&str> = c.iter().filter(|(p, s, _)| p == stack && s == svc).map(|(_, _, st)| st.as_str()).collect();
        if mine.is_empty() { return if c.iter().any(|(p, _, _)| p == stack) { "missing" } else { "not deployed" }.into(); }
        if mine.iter().all(|s| *s == "running") { "running".into() } else { mine.iter().find(|s| **s != "running").unwrap().to_string() }
    }
    /// Service rows (`only` = one stack) with the state of that service instead of the stack's.
    fn svc_rows(&self, only: Option<&str>, cols: &[&str]) -> Vec<Vec<String>> {
        let stacks: Vec<Stack> = self.stacks.iter().filter(|s| only.is_none_or(|o| o == s.name)).map(|s| Stack { name: s.name.clone(), host: s.host.clone(), domains: s.domains.clone(), auth: s.auth.clone(), services: s.services.clone() }).collect();
        let mut all: Vec<&str> = vec!["stack", "host", "service"];
        for c in cols { if !all.contains(c) { all.push(c); } }
        let ix = |n: &str| all.iter().position(|c| *c == n).unwrap();
        ops::ls_rows(&stacks, &self.live, &all, false).into_iter().map(|r| {
            let st = if r[ix("service")].is_empty() { String::new() } else { self.svc_state(&r[ix("host")], &r[ix("stack")], &r[ix("service")]) };
            cols.iter().map(|c| if *c == "state" { st.clone() } else { r[ix(c)].clone() }).collect()
        }).collect()
    }
    /// One row per SSH host: reachability, container counts, number of stacks assigned to it.
    fn host_rows(&self) -> Vec<Vec<String>> {
        self.ssh.keys().map(|h| {
            let c = self.conts.get(h);
            let (state, note) = match self.errs.get(h) { Some(e) => ("unreachable".to_string(), e.clone()), None if c.is_some() => ("OK".into(), String::new()), None if self.querying.contains(h) => ("…".into(), String::new()), None => ("?".into(), String::new()) };
            vec![h.clone(), state, c.map_or("-".into(), |c| c.len().to_string()), c.map_or("-".into(), |c| c.iter().filter(|x| x.2 == "running").count().to_string()), self.stacks.iter().filter(|s| &s.host == h).count().to_string(), note]
        }).collect()
    }
    fn stack_rows(&self) -> Vec<Vec<String>> {
        self.stacks.iter().map(|s| vec![s.name.clone(), s.host.clone(),
            match self.live.get(&s.host) { None => if self.querying.contains(&s.host) { "…" } else { "?" }.into(), Some(m) => m.get(&s.name).map_or("not deployed".into(), |(r, a)| format!("{r}/{a} up")) },
            s.services.len().to_string(), s.domains.join(", ")]).collect()
    }
    fn refresh(&mut self) {
        if self.tab == Tab::Outdated {
            if self.outdated_pending { return; }
            self.outdated_pending = true;
            self.outdated = Some(vec![]); // filled stack by stack
            self.run_id += 1;
            self.cancel = Default::default();
            let (tx, major, force, names, run_id, cancel) = (self.tx.clone(), self.major, std::mem::take(&mut self.force), self.stacks.iter().map(|s| s.name.clone()).collect(), self.run_id, self.cancel.clone());
            std::thread::spawn(move || { outdated(names, major, force, run_id, &cancel, &tx); let _ = tx.send(Msg::OutdatedDone(run_id)); });
            return;
        }
        if self.tab == Tab::Doctor {
            if self.doctor_pending { return; }
            self.doctor_pending = true;
            let tx = self.tx.clone();
            let dir = ops::root().join("stacks").to_string_lossy().into_owned();
            std::thread::spawn(move || { let _ = tx.send(Msg::Doctor(crate::doctor::check_all(false, Some(&dir), None))); });
            return;
        }
        if self.tab == Tab::Drift {
            if self.drift_pending { return; }
            self.drift_pending = true;
            let tx = self.tx.clone();
            std::thread::spawn(move || { let _ = tx.send(Msg::Drift(ops::find_drift())); });
            return;
        }
        if !self.querying.is_empty() { return; }
        self.errs.clear();
        for (h, t) in self.ssh.clone() { let tx = self.tx.clone(); self.querying.insert(h.clone()); std::thread::spawn(move || { let _ = tx.send(Msg::Live(h, ops::containers(&t))); }); }
    }
    fn refresh_if_empty(&mut self) {
        if (self.tab == Tab::Drift && self.drift.is_none()) || (self.tab == Tab::Doctor && self.doctor.is_none()) || (self.tab == Tab::Outdated && self.outdated.is_none()) { self.refresh(); }
    }
    fn busy(&self, t: Tab) -> bool { match t { Tab::Stacks => !self.querying.is_empty(), Tab::Drift => self.drift_pending, Tab::Doctor => self.doctor_pending, Tab::Outdated => self.outdated_pending, Tab::Hosts => !self.querying.is_empty() } }
    fn draw(&mut self, f: &mut Frame) {
        // frame from the clock: the loop redraws every 100 ms
        let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() / 100) % 10) as usize];
        let (rows, cols) = (self.rows(), self.cols());
        let [bar, main, foot] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)]).areas(f.area());
        let (mut spans, mut x) = (vec![], 0u16);
        self.tab_x.clear();
        for (t, n) in TABS.iter() {
            let (bad, col) = self.badge(*t);
            let label = format!(" {n}{} ", if self.busy(*t) { format!(" {spin}") } else { String::new() });
            let st = if *t == self.tab { Style::new().fg(Color::Black).bg(accent()).add_modifier(Modifier::BOLD) } else { Style::new().add_modifier(Modifier::DIM) };
            let start = x;
            x += label.chars().count() as u16;
            spans.push(Span::styled(label, st));
            if bad > 0 { let b = format!(" {bad} "); x += b.chars().count() as u16; spans.push(Span::styled(b, Style::new().fg(Color::Black).bg(col).add_modifier(Modifier::BOLD))); }
            self.tab_x.push((start, x));
            spans.push(Span::raw("  "));
            x += 2;
        }
        f.render_widget(Line::from(spans), bar);
        let count = rows.len();
        let title = format!(" {} ({count}) ", TABS.iter().find(|(t, _)| *t == self.tab).unwrap().1);
        let mut blk = Block::new().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::new().fg(accent())).title(Span::styled(title, Style::new().add_modifier(Modifier::BOLD)));
        if self.tab == Tab::Stacks { blk = blk.title(self.summary().right_aligned()); }
        let outer = main;
        let main = blk.inner(outer);
        f.render_widget(blk, outer);
        let mut rows = rows;
        rows.iter_mut().for_each(|r| if self.tab == Tab::Stacks && r.len() > 2 && self.errs.contains_key(&r[1]) { r[2] = "unreachable".into(); });
        if rows.is_empty() {
            let never = match self.tab { Tab::Drift => self.drift.is_none(), Tab::Doctor => self.doctor.is_none(), Tab::Outdated => self.outdated.is_none(), Tab::Stacks | Tab::Hosts => false };
            let msg = if self.busy(self.tab) { format!("{spin} running…") } else if !self.filter.is_empty() { "no matches – Esc clears the filter".into() } else if never { "press r to run".into() } else { match self.tab { Tab::Drift => "✔ no drift – everything is in sync", Tab::Outdated => "✔ all images are up to date", Tab::Stacks => "no stacks found", Tab::Hosts => "no hosts configured", _ => "nothing to show" }.into() };
            self.list = Default::default();
            f.render_widget(Paragraph::new(msg).style(Style::new().add_modifier(Modifier::DIM)), main);
        } else if self.tab == Tab::Stacks && self.grouped && (!self.detail || self.table.selected().is_none()) {
            self.list = main;
            f.render_stateful_widget(table(rows, cols, main.width, &[4]), main, &mut self.table);
        } else if self.tab == Tab::Stacks && self.grouped {
            let err = self.table.selected().and_then(|i| rows.get(i)).and_then(|r| self.errs.get(&r[1]).map(|e| (r[1].clone(), e.clone())));
            let sel = self.table.selected().and_then(|i| rows.get(i)).map(|r| r[0].clone());
            let wide = main.width >= 140; // wide terminal: details beside the table, else below
            let [top, bot] = if wide { Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(main) } else { Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(main) };
            self.list = top;
            f.render_stateful_widget(table(rows, cols, top.width, &[4]), top, &mut self.table);
            let blk = Block::new().borders(if wide { Borders::LEFT } else { Borders::TOP }).title(sel.as_ref().map_or("services".to_string(), |s| format!("services of {s}")));
            let inner = blk.inner(bot);
            f.render_widget(blk, bot);
            if let Some((h, e)) = err { f.render_widget(Paragraph::new(format!("✖ {h} unreachable: {e}")).style(Style::new().fg(Color::Red)).wrap(ratatui::widgets::Wrap { trim: true }), inner); }
            else { let drows = sel.map(|s| self.svc_rows(Some(&s), &DETAIL)).unwrap_or_default(); f.render_widget(table(drows, &DETAIL, inner.width, &[2, 3, 4]), inner); }
        } else {
            let shave: &[usize] = if self.tab == Tab::Stacks { &[3, 4, 5, 6] } else { &[] };
            // narrow terminal: drop the least important columns of the flat service view
            let keep: Vec<usize> = (0..cols.len()).filter(|&i| !(self.tab == Tab::Stacks && main.width < 110 && matches!(cols[i], "auth" | "tag"))).collect();
            if keep.len() < cols.len() {
                let c: Vec<&str> = keep.iter().map(|&i| cols[i]).collect();
                let r = rows.into_iter().map(|r| keep.iter().map(|&i| r[i].clone()).collect()).collect();
                self.list = main;
                f.render_stateful_widget(table(r, &c, main.width, &[3, 4]), main, &mut self.table);
            } else { self.list = main; f.render_stateful_widget(table(rows, cols, main.width, shave), main, &mut self.table); }
        }
        let busy = TABS.iter().any(|(t, _)| self.busy(*t));
        let dim = Style::new().add_modifier(Modifier::DIM);
        let status = if self.typing { Line::from(vec![Span::styled(" / ", Style::new().fg(Color::Black).bg(accent())), Span::raw(format!(" {}▏ ", self.filter)), Span::styled(format!("{count} matches  Enter apply · Esc clear"), dim)]) }
            else {
                let mut v = vec![Span::styled(" ? help · / filter · s sort · r refresh · q quit ", dim)];
                if self.tab == Tab::Outdated {
                    let can = wizard::Wizard::possible(self.outdated.as_deref().unwrap_or_default());
                    v.insert(0, Span::styled(if can { " u update row · U all · m major " } else { " m major " }, Style::new().fg(Color::Black).bg(accent())));
                }
                if let Some(n) = self.note { v.push(Span::styled(format!(" {n} "), Style::new().fg(Color::Black).bg(Color::Yellow))); }
                if !self.filter.is_empty() { v.push(Span::styled(format!(" filter: {} ", self.filter), Style::new().fg(Color::Black).bg(Color::Yellow))); }
                if let Some(t) = self.updated { v.push(Span::styled(format!(" updated {}s ago{} ", t.elapsed().as_secs(), if self.auto { " · auto 30s" } else { "" }), dim)); }
                if let (Tab::Outdated, Some(t), false) = (self.tab, self.outdated_at, self.outdated_pending) { v.push(Span::styled(format!(" registry data {} · R reload without cache ", age(t.elapsed().as_secs())), dim)); }
                if self.major && self.tab == Tab::Outdated { v.push(Span::styled(" major ", Style::new().fg(Color::Black).bg(Color::Yellow))); }
                if self.sort > 0 { v.push(Span::styled(format!(" sort: {} ", ["", "problems first", "name"][self.sort as usize]), Style::new().fg(Color::Black).bg(accent()))); }
                if busy { v.push(Span::styled(format!("  {spin} refreshing{}", if self.querying.is_empty() { String::new() } else { format!(" {}/{} hosts", self.ssh.len() - self.querying.len(), self.ssh.len()) }), Style::new().fg(accent()))); }
                if !self.errs.is_empty() { v.push(Span::styled(format!("  ✖ unreachable: {}", self.errs.keys().cloned().collect::<Vec<_>>().join(", ")), Style::new().fg(Color::Red))); }
                Line::from(v)
            };
        f.render_widget(Paragraph::new(status), foot);
        if let Some(w) = &self.wiz { // dim everything behind the window, then draw it sized to its content
            let a = f.area();
            for c in f.buffer_mut().content.iter_mut() { c.modifier |= Modifier::DIM; }
            w.draw(f, w.area(a), spin);
        }
        if self.help { self.draw_help(f); }
        if std::env::var_os("NO_COLOR").is_some() { // drop colours, keep symbols; a background (selection, badges) becomes reverse video
            for c in f.buffer_mut().content.iter_mut() { let rev = c.bg != Color::Reset; c.fg = Color::Reset; c.bg = Color::Reset; if rev { c.modifier |= Modifier::REVERSED; } }
        }
    }
    /// Problem count + badge colour for a tab (red = errors, yellow = drift/warnings/updates).
    fn badge(&self, t: Tab) -> (usize, Color) {
        match t {
            Tab::Stacks => (self.errs.len(), Color::Red),
            Tab::Drift => (self.drift.as_ref().map_or(0, |d| d.len()), Color::Yellow),
            Tab::Doctor => { let d = self.doctor.as_deref().unwrap_or_default(); (d.iter().filter(|r| !matches!(r[0].as_str(), "OK" | "FIXED")).count(), if d.iter().any(|r| r[0] == "ERROR") { Color::Red } else { Color::Yellow }) }
            Tab::Outdated => (self.outdated.as_ref().map_or(0, |d| d.len()), Color::Yellow),
            Tab::Hosts => (self.errs.len(), Color::Red),
        }
    }
    /// `12 stacks · 31 services · ● 29 up · ✖ 2 down` from the data loaded so far.
    fn summary(&self) -> Line<'static> {
        let st = self.svc_rows(None, &["state"]);
        let all: Vec<&str> = st.iter().map(|r| r[0].as_str()).filter(|s| !s.is_empty()).collect();
        let up = all.iter().filter(|s| **s == "running").count();
        let down = all.iter().filter(|s| matches!(**s, "exited" | "dead" | "missing" | "restarting" | "paused" | "created")).count();
        let mut v = vec![Span::raw(format!(" {} stacks · {} services · ", self.stacks.len(), all.len())), Span::styled(format!("● {up} up"), Style::new().fg(Color::Green))];
        if down > 0 { v.push(Span::styled(format!(" · ✖ {down} down"), Style::new().fg(Color::Red))); }
        v.push(Span::raw(" "));
        Line::from(v)
    }
    fn draw_help(&self, f: &mut Frame) {
        let keys = [("Tab / Shift+Tab, 1-5", "switch tab (or click)"), ("j/k, ↑/↓, wheel", "move"), ("g / G, PgUp / PgDn", "top / bottom / page"), ("/", "filter (Esc clears)"), ("t", "dark / light theme"), ("a", "auto-refresh Stacks every 30s"), ("s", "sort: file / problems first / name"), ("r", "refresh current tab"), ("v", "stacks ⇄ services (Stacks)"), ("d", "toggle details (Stacks)"), ("u / U", "update wizard: this row / all rows (Outdated)"), ("m", "include major updates (Outdated)"), ("R", "reload without registry cache (Outdated)"), ("?", "this help"), ("q / Esc", "quit")];
        let lines: Vec<Line> = keys.iter().map(|(k, d)| Line::from(vec![Span::styled(format!(" {k:<22}"), Style::new().fg(accent()).add_modifier(Modifier::BOLD)), Span::raw(*d)])).collect();
        let a = f.area();
        let (w, h) = (52.min(a.width), (lines.len() as u16 + 2).min(a.height));
        let r = ratatui::layout::Rect::new(a.x + (a.width - w) / 2, a.y + (a.height - h) / 2, w, h);
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(lines).block(Block::new().borders(Borders::ALL).border_type(BorderType::Rounded).border_style(Style::new().fg(accent())).title(" Keys ")), r);
    }
}

pub(crate) fn run() -> Result<(), String> {
    let (stacks, ssh) = ops::load(&ops::root())?;
    let (tx, rx) = mpsc::channel();
    let mut app = App { stacks, ssh, live: Live::new(), conts: BTreeMap::new(), grouped: true, detail: true, errs: BTreeMap::new(), querying: Default::default(), tab: Tab::Stacks, drift: None, drift_pending: false, doctor: None, doctor_pending: false, outdated: None, outdated_pending: false, filter: String::new(), typing: false, help: false, sort: 0, auto: false, updated: None, outdated_at: None, force: false, major: false, run_id: 0, cancel: Default::default(), wiz: None, note: None, tab_x: vec![], list: Default::default(), table: TableState::default(), tx, rx };
    let mut term = ratatui::init();
    let _ = ratatui::crossterm::execute!(std::io::stdout(), EnableMouseCapture);
    let r = looped(&mut term, &mut app);
    let _ = ratatui::crossterm::execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    r.map_err(|e| e.to_string())
}

fn looped(term: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    loop {
        while let Ok(m) = app.rx.try_recv() { match m {
            Msg::Live(h, r) => { app.querying.remove(&h); if app.querying.is_empty() { app.updated = Some(std::time::Instant::now()); } match r { Ok(c) => { app.live.insert(h.clone(), ops::counts(&c)); app.conts.insert(h, c); } Err(e) => { app.errs.insert(h, e); } } }
            Msg::OutdatedPart(g, _) | Msg::OutdatedDone(g) if g != app.run_id => {} // stale run
            Msg::OutdatedPart(_, rows) => {
                let o = app.outdated.get_or_insert_with(Vec::new);
                o.extend(rows);
                let pos = |n: &str| app.stacks.iter().position(|s| s.name == n).unwrap_or(usize::MAX);
                o.sort_by_key(|r| pos(&r[0])); // stable: stack order, then service order
            }
            Msg::OutdatedDone(_) => { app.outdated_pending = false; app.outdated_at = Some(std::time::Instant::now()); }
            Msg::Preview(a, r) => { if let Some(w) = &mut app.wiz { if w.step == wizard::Step::Confirm && w.dry_args() == a { w.preview = Some((a, r)); } } }
            Msg::Wizard(r) => { if let Some(w) = &mut app.wiz { w.step = wizard::Step::Done(r); } app.outdated = None; app.refresh_if_empty(); }
            Msg::Doctor(r) => {
                app.doctor_pending = false;
                app.doctor = Some(match r {
                    Ok(l) => l.into_iter().map(|(l, m)| vec![l.to_string(), m]).collect(),
                    Err(e) => vec![vec!["ERROR".into(), e]],
                });
            }
            Msg::Drift(r) => {
                app.drift_pending = false;
                app.drift = Some(match r {
                    Ok((f, sk)) => sk.into_iter().map(|(h, e)| vec![h, String::new(), format!("unreachable: {e}")]).chain(f.into_iter().map(|(h, s, _, m)| vec![h, s, m.to_string()])).collect(),
                    Err(e) => vec![vec![String::new(), String::new(), e]],
                });
            }
        } }
        if app.auto && app.tab == Tab::Stacks && app.updated.is_some_and(|t| t.elapsed() >= Duration::from_secs(30)) { app.refresh(); }
        term.draw(|f| app.draw(f))?;
        if !event::poll(Duration::from_millis(100))? { continue; }
        let k = match event::read()? {
            Event::Key(k) => k,
            Event::Mouse(m) if !app.help && !app.typing && app.wiz.is_none() => {
                let n = app.rows().len();
                match m.kind {
                    MouseEventKind::ScrollDown => app.table.select(Some(app.table.selected().map_or(0, |i| (i + 1).min(n.saturating_sub(1))))),
                    MouseEventKind::ScrollUp => app.table.select(Some(app.table.selected().map_or(0, |i| i.saturating_sub(1)))),
                    MouseEventKind::Down(MouseButton::Left) if m.row == 0 => if let Some(i) = app.tab_x.iter().position(|&(a, b)| (a..b).contains(&m.column)) { app.tab = TABS[i].0; app.table.select(None); app.refresh_if_empty(); },
                    // list: one header line, then rows from the scroll offset
                    MouseEventKind::Down(MouseButton::Left) if (app.list.y + 1..app.list.y + app.list.height).contains(&m.row) && (app.list.x..app.list.x + app.list.width).contains(&m.column) => {
                        let i = app.table.offset() + (m.row - app.list.y - 1) as usize;
                        if i < n { app.table.select(Some(i)); }
                    }
                    _ => {}
                }
                continue;
            }
            _ => continue,
        };
        if k.kind != KeyEventKind::Press { continue; }
        app.note = None;
        let n = app.rows().len();
        if let Some(w) = &mut app.wiz {
            match w.key(k.code) {
                wizard::Action::Close => app.wiz = None,
                wizard::Action::Run => { let (tx, a) = (app.tx.clone(), w.args()); std::thread::spawn(move || { let _ = tx.send(Msg::Wizard(run_update(&a, false))); }); }
                wizard::Action::Preview => { let (tx, a) = (app.tx.clone(), w.dry_args()); std::thread::spawn(move || { let r = run_update(&a, true); let _ = tx.send(Msg::Preview(a, r)); }); }
                wizard::Action::None => {}
            }
            continue;
        }
        if app.help { app.help = false; continue; }
        if app.typing {
            match k.code { KeyCode::Enter => app.typing = false, KeyCode::Esc => { app.typing = false; app.filter.clear() } KeyCode::Backspace => { app.filter.pop(); } KeyCode::Char(c) => app.filter.push(c), _ => {} }
            app.table.select(None);
            continue;
        }
        let sel = app.table.selected().unwrap_or(0);
        match k.code {
            KeyCode::Esc if !app.filter.is_empty() => { app.filter.clear(); app.table.select(None); }
            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
            KeyCode::Char('?') => app.help = true,
            KeyCode::Char('t') => toggle_light(),
            KeyCode::Char('a') => app.auto = !app.auto,
            KeyCode::Char('s') => { app.sort = (app.sort + 1) % 3; app.table.select(None); }
            KeyCode::Char(c @ '1'..='5') => { app.tab = TABS[c as usize - '1' as usize].0; app.table.select(None); app.refresh_if_empty(); }
            KeyCode::Char('g') | KeyCode::Home => app.table.select(Some(0)),
            KeyCode::Char('G') | KeyCode::End => app.table.select(Some(n.saturating_sub(1))),
            KeyCode::PageDown => app.table.select(Some((sel + 10).min(n.saturating_sub(1)))),
            KeyCode::PageUp => app.table.select(Some(sel.saturating_sub(10))),
            KeyCode::Char('d') if app.tab == Tab::Stacks && app.grouped => app.detail = !app.detail,
            KeyCode::Char('v') if app.tab == Tab::Stacks => { app.grouped = !app.grouped; app.table.select(None); }
            KeyCode::Tab | KeyCode::BackTab => {
                let i = TABS.iter().position(|(t, _)| *t == app.tab).unwrap();
                app.tab = TABS[if k.code == KeyCode::Tab { (i + 1) % TABS.len() } else { (i + TABS.len() - 1) % TABS.len() }].0;
                app.table.select(None);
                app.refresh_if_empty();
            }
            // `R`: reload ignoring the registry cache
            KeyCode::Char('R') if app.tab == Tab::Outdated => { app.cancel.store(true, std::sync::atomic::Ordering::Relaxed); app.outdated_pending = false; app.force = true; app.outdated = None; app.table.select(None); app.refresh(); }
            // `m`: include major jumps (also in the wizard); reloads the tab
            KeyCode::Char('m') if app.tab == Tab::Outdated => { app.cancel.store(true, std::sync::atomic::Ordering::Relaxed); app.outdated_pending = false; app.major = !app.major; app.outdated = None; app.table.select(None); app.refresh(); }
            // `u`: the selected row, `U`: all rows shown (filter applies)
            KeyCode::Char(c @ ('u' | 'U')) if app.tab == Tab::Outdated => {
                let all = app.rows();
                let rows = if c == 'U' { all } else { app.table.selected().and_then(|i| all.get(i).cloned()).into_iter().collect() };
                app.wiz = wizard::Wizard::new(&rows).map(|w| wizard::Wizard { major: app.major, ..w });
                if app.wiz.is_none() { app.note = Some(if app.outdated_pending && rows.is_empty() { "still loading" } else if c == 'u' && rows.is_empty() { "select a row first (u = this row, U = all)" } else if app.outdated.is_none() { "nothing loaded yet – press r" } else { "nothing to update (latest/major are not offered)" }); }
            }
            KeyCode::Char('/') => app.typing = true,
            KeyCode::Char('r') => app.refresh(),
            KeyCode::Down | KeyCode::Char('j') => app.table.select(Some(if app.table.selected().is_none() { 0 } else { (sel + 1).min(n.saturating_sub(1)) })),
            KeyCode::Up | KeyCode::Char('k') => app.table.select(Some(sel.saturating_sub(1))),
            _ => {}
        }
    }
}

/// `42s`, `3 min`, `2 h`
fn age(s: u64) -> String { if s < 90 { format!("{s}s old") } else if s < 5400 { format!("{} min old", s / 60) } else { format!("{} h old", s / 3600) } }

/// `strig update ...` as a subprocess (no stdin, so it never prompts); Ok = its output.
fn run_update(args: &[String], fresh: bool) -> Result<String, String> {
    let o = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?).args(args).stdin(std::process::Stdio::null()).envs(fresh.then_some(("STRIG_CACHE_REFRESH", "1"))).output().map_err(|e| e.to_string())?;
    let t = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() { Ok(t.trim().to_string()) } else { Err(t.trim().to_string()) }
}

/// `strig outdated <stack> --json` as one subprocess per stack, 2 at a time; every finished stack is sent right away as `OutdatedPart`
/// (the update logic prints as it goes; exit 3 = updates found). Queries registries, so it can take a while.
fn outdated(names: Vec<String>, major: bool, force: bool, run_id: u64, cancel: &std::sync::atomic::AtomicBool, tx: &mpsc::Sender<Msg>) {
    let Ok(exe) = std::env::current_exe() else { return };
    let q = std::sync::Mutex::new(names.into_iter().rev().collect::<Vec<_>>());
    std::thread::scope(|sc| for _ in 0..2 { sc.spawn(|| while !cancel.load(std::sync::atomic::Ordering::Relaxed) { let Some(n) = q.lock().unwrap().pop() else { break };
        let Some(res) = outdated_one(&exe, &n, major, force, cancel) else { break };
        let _ = tx.send(Msg::OutdatedPart(run_id, res.unwrap_or_else(|e| vec![vec![n, String::new(), String::new(), e]])));
    }); });
}

/// `None` = cancelled (child killed).
fn outdated_one(exe: &std::path::Path, stack: &str, major: bool, force: bool, cancel: &std::sync::atomic::AtomicBool) -> Option<Result<Vec<Vec<String>>, String>> {
    use std::io::Read;
    let mut ch = match std::process::Command::new(exe).args(["outdated", "--json", "--deployed"]).args(major.then_some("--major")).arg(stack).envs(force.then_some(("STRIG_CACHE_REFRESH", "1"))).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn() { Ok(c) => c, Err(e) => return Some(Err(e.to_string())) };
    let rd = |mut p: Box<dyn Read + Send>| std::thread::spawn(move || { let mut b = vec![]; let _ = p.read_to_end(&mut b); b });
    let (ho, he) = (rd(Box::new(ch.stdout.take()?)), rd(Box::new(ch.stderr.take()?)));
    let status = loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { let _ = ch.kill(); let _ = ch.wait(); return None; }
        match ch.try_wait() { Ok(Some(s)) => break s, Ok(None) => std::thread::sleep(std::time::Duration::from_millis(40)), Err(e) => return Some(Err(e.to_string())) }
    };
    let o = std::process::Output { status, stdout: ho.join().unwrap_or_default(), stderr: he.join().unwrap_or_default() };
    Some(outdated_parse(&o))
}

fn outdated_parse(o: &std::process::Output) -> Result<Vec<Vec<String>>, String> {
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    // exit 1 = some images failed, but the JSON still has all the others: keep both
    if !matches!(o.status.code(), Some(0 | 1 | 3)) || (o.status.code() == Some(1) && o.stdout.is_empty()) { return Err(err.lines().last().unwrap_or("outdated failed").to_string()); }
    let v: Vec<serde_json::Value> = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    let g = |r: &serde_json::Value, k: &str| r[k].as_str().unwrap_or("").to_string();
    let mut rows: Vec<Vec<String>> = v.iter().map(|r| vec![g(r, "stack"), g(r, "service"), g(r, "image"), g(r, "note")]).collect();
    rows.extend(err.lines().filter_map(error_row));
    Ok(rows)
}

/// `<stack> <service> <image>  error: <msg>` (stderr of `strig outdated`) -> table row; a 429 gets a short text.
fn error_row(l: &str) -> Option<Vec<String>> {
    let (head, msg) = l.split_once("  error: ")?;
    let mut t = head.split_whitespace();
    let (st, sv, img) = (t.next()?, t.next()?, t.next()?);
    let msg = if msg.contains("HTTP 429") { "error: rate limited by the registry (HTTP 429) – retry later".to_string() } else { format!("error: {}", msg.rsplit(": ").next().unwrap_or(msg)) };
    Some(vec![st.into(), sv.into(), img.into(), msg])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app() -> App {
        let st = |n: &str| Stack { name: n.into(), host: "h".into(), domains: vec![], auth: vec![], services: vec![] };
        let (tx, rx) = mpsc::channel();
        let mut live = Live::new();
        live.insert("h".into(), BTreeMap::from([("zeta".into(), (1, 1)), ("alpha".into(), (1, 2))]));
        App { stacks: vec![st("zeta"), st("alpha"), st("mid")], ssh: BTreeMap::new(), live, conts: BTreeMap::new(), grouped: true, detail: true, errs: BTreeMap::new(), querying: Default::default(), tab: Tab::Stacks, drift: None, drift_pending: false, doctor: None, doctor_pending: false, outdated: None, outdated_pending: false, filter: String::new(), typing: false, help: false, sort: 0, auto: false, updated: None, outdated_at: None, force: false, major: false, run_id: 0, cancel: Default::default(), wiz: None, note: None, tab_x: vec![], list: Default::default(), table: TableState::default(), tx, rx }
    }
    fn names(a: &App) -> Vec<String> { a.rows().into_iter().map(|r| r[0].clone()).collect() }
    #[test]
    fn ages() { assert_eq!((age(5), age(180), age(7300)), ("5s old".to_string(), "3 min old".into(), "2 h old".into())); }
    #[test]
    fn error_rows() {
        let r = error_row("heyform        keydb  eqalpha/keydb:latest  error: https://r/v2/x/manifests/latest: rate limited (HTTP 429), try again later").unwrap();
        assert_eq!(r, ["heyform", "keydb", "eqalpha/keydb:latest", "error: rate limited by the registry (HTTP 429) – retry later"]);
        assert!(error_row("a: skipped").is_none());
    }
    #[test]
    fn filter_and_sort() {
        let mut a = app();
        assert_eq!(names(&a), ["zeta", "alpha", "mid"]);
        a.sort = 2;
        assert_eq!(names(&a), ["alpha", "mid", "zeta"]);
        a.sort = 1; // problems first: "not deployed" (red) < "1/2 up" (yellow) < "1/1 up"
        assert_eq!(names(&a), ["mid", "alpha", "zeta"]);
        a.filter = "AL".into();
        assert_eq!(names(&a), ["alpha"]);
    }
}
