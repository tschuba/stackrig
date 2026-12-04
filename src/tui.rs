//! Read-only dashboard: the `strig ls` table and the `strig drift` view (Tab cycles), `/` filter, `r` refreshes from the hosts in the background.
use crate::ops::{self, Live, Stack};
use ratatui::{crossterm::event::{self, Event, KeyCode, KeyEventKind}, layout::Constraint, widgets::Block, style::{Modifier, Style}, style::Color, text::{Line, Span}, widgets::{Cell, Row, Table, TableState, Paragraph}, layout::Layout, DefaultTerminal, Frame};
use std::{collections::BTreeMap, sync::mpsc, time::Duration};

const COLS: [&str; 8] = ["stack", "host", "state", "service", "image", "tag", "domains", "auth"];
const DCOLS: [&str; 3] = ["host", "stack", "drift"];
const CCOLS: [&str; 2] = ["level", "check"];
const OCOLS: [&str; 4] = ["stack", "service", "image", "update"];
type Cont = Vec<(String, String, String)>;
enum Msg { Live(String, Result<Cont, String>), Drift(Result<(Vec<ops::Finding>, Vec<(String, String)>), String>), Doctor(Result<Vec<crate::doctor::Line>, String>), Outdated(Result<Vec<Vec<String>>, String>) }
const TABS: [(Tab, &str); 4] = [(Tab::Stacks, "Stacks"), (Tab::Drift, "Drift"), (Tab::Doctor, "Doctor"), (Tab::Outdated, "Outdated")];
const GCOLS: [&str; 5] = ["stack", "host", "state", "services", "domains"];
const DETAIL: [&str; 6] = ["service", "state", "image", "tag", "domains", "auth"];
#[derive(PartialEq, Clone, Copy)]
enum Tab { Stacks, Drift, Doctor, Outdated }

struct App { stacks: Vec<Stack>, ssh: BTreeMap<String, String>, live: Live, conts: BTreeMap<String, Cont>, grouped: bool, detail: bool, errs: BTreeMap<String, String>, querying: std::collections::BTreeSet<String>, tab: Tab, drift: Option<Vec<Vec<String>>>, drift_pending: bool, doctor: Option<Vec<Vec<String>>>, doctor_pending: bool, outdated: Option<Vec<Vec<String>>>, outdated_pending: bool, filter: String, typing: bool, table: TableState, tx: mpsc::Sender<Msg>, rx: mpsc::Receiver<Msg> }

impl App {
    fn cols(&self) -> &'static [&'static str] { match self.tab { Tab::Stacks if self.grouped => &GCOLS, Tab::Stacks => &COLS, Tab::Drift => &DCOLS, Tab::Doctor => &CCOLS, Tab::Outdated => &OCOLS } }
    fn rows(&self) -> Vec<Vec<String>> {
        let f = self.filter.to_lowercase();
        let all = match self.tab { Tab::Stacks if self.grouped => self.stack_rows(), Tab::Stacks => self.svc_rows(None, &COLS), Tab::Drift => self.drift.clone().unwrap_or_default(), Tab::Doctor => self.doctor.clone().unwrap_or_default(), Tab::Outdated => self.outdated.clone().unwrap_or_default() };
        all.into_iter().filter(|r| f.is_empty() || r.iter().any(|c| c.to_lowercase().contains(&f))).collect()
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
    fn stack_rows(&self) -> Vec<Vec<String>> {
        self.stacks.iter().map(|s| vec![s.name.clone(), s.host.clone(),
            match self.live.get(&s.host) { None => if self.querying.contains(&s.host) { "…" } else { "?" }.into(), Some(m) => m.get(&s.name).map_or("not deployed".into(), |(r, a)| format!("{r}/{a} up")) },
            s.services.len().to_string(), s.domains.join(", ")]).collect()
    }
    fn refresh(&mut self) {
        if self.tab == Tab::Outdated {
            if self.outdated_pending { return; }
            self.outdated_pending = true;
            let tx = self.tx.clone();
            std::thread::spawn(move || { let _ = tx.send(Msg::Outdated(outdated())); });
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
    fn busy(&self, t: Tab) -> bool { match t { Tab::Stacks => !self.querying.is_empty(), Tab::Drift => self.drift_pending, Tab::Doctor => self.doctor_pending, Tab::Outdated => self.outdated_pending } }
    fn draw(&mut self, f: &mut Frame) {
        // frame from the clock: the loop redraws every 100 ms
        let spin = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() / 100) % 10) as usize];
        let (rows, cols) = (self.rows(), self.cols());
        let [bar, main, foot] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)]).areas(f.area());
        f.render_widget(Line::from(TABS.iter().flat_map(|(t, n)| [Span::styled(if self.busy(*t) { format!(" {n} {spin} ") } else { format!(" {n} ") }, if *t == self.tab { Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD) } else { Style::new() }), Span::raw(" ")]).collect::<Vec<_>>()), bar);
        let mut rows = rows;
        rows.iter_mut().for_each(|r| if self.tab == Tab::Stacks && r.len() > 2 && self.errs.contains_key(&r[1]) { r[2] = "unreachable".into(); });
        if rows.is_empty() && self.tab != Tab::Stacks {
            let msg = if self.busy(self.tab) { format!("{spin} running…") } else if !self.filter.is_empty() { "no matches".into() } else { match self.tab { Tab::Drift => "no drift", Tab::Outdated => "all images up to date", _ => "nothing to show" }.into() };
            f.render_widget(Paragraph::new(msg).style(Style::new().add_modifier(Modifier::DIM)), main);
        } else if self.tab == Tab::Stacks && self.grouped && (!self.detail || self.table.selected().is_none()) {
            f.render_stateful_widget(table(rows, cols, main.width, &[4]), main, &mut self.table);
        } else if self.tab == Tab::Stacks && self.grouped {
            let sel = self.table.selected().and_then(|i| rows.get(i)).map(|r| r[0].clone());
            let [top, bot] = Layout::vertical([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(main);
            f.render_stateful_widget(table(rows, cols, top.width, &[4]), top, &mut self.table);
            let blk = Block::new().borders(ratatui::widgets::Borders::TOP).title(sel.as_ref().map_or("services".to_string(), |s| format!("services of {s}")));
            let inner = blk.inner(bot);
            f.render_widget(blk, bot);
            let drows = sel.map(|s| self.svc_rows(Some(&s), &DETAIL)).unwrap_or_default();
            f.render_widget(table(drows, &DETAIL, inner.width, &[2, 3, 4]), inner);
        } else {
            let shave: &[usize] = if self.tab == Tab::Stacks { &[3, 4, 5, 6] } else { &[] };
            f.render_stateful_widget(table(rows, cols, main.width, shave), main, &mut self.table);
        }
        let busy = TABS.iter().any(|(t, _)| self.busy(*t));
        let status = if self.typing { format!("/{}_  (Enter: apply, Esc: clear)", self.filter) }
            else { format!("q quit  Tab/Shift+Tab switch  v stacks/services  d details  / filter{}  r refresh{}{}", if self.filter.is_empty() { String::new() } else { format!(" [{}]", self.filter) }, if busy { format!("  {spin} refreshing{}", if self.querying.is_empty() { String::new() } else { format!(" {}/{} hosts", self.ssh.len() - self.querying.len(), self.ssh.len()) }) } else { String::new() }, if self.errs.is_empty() { String::new() } else { format!("  unreachable: {}", self.errs.keys().cloned().collect::<Vec<_>>().join(", ")) }) };
        f.render_widget(Paragraph::new(status), foot);
    }
}

pub(crate) fn run() -> Result<(), String> {
    let (stacks, ssh) = ops::load(&ops::root())?;
    let (tx, rx) = mpsc::channel();
    let mut app = App { stacks, ssh, live: Live::new(), conts: BTreeMap::new(), grouped: true, detail: true, errs: BTreeMap::new(), querying: Default::default(), tab: Tab::Stacks, drift: None, drift_pending: false, doctor: None, doctor_pending: false, outdated: None, outdated_pending: false, filter: String::new(), typing: false, table: TableState::default(), tx, rx };
    let mut term = ratatui::init();
    let r = looped(&mut term, &mut app);
    ratatui::restore();
    r.map_err(|e| e.to_string())
}

fn looped(term: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    loop {
        while let Ok(m) = app.rx.try_recv() { match m {
            Msg::Live(h, r) => { app.querying.remove(&h); match r { Ok(c) => { app.live.insert(h.clone(), ops::counts(&c)); app.conts.insert(h, c); } Err(e) => { app.errs.insert(h, e); } } }
            Msg::Outdated(r) => {
                app.outdated_pending = false;
                app.outdated = Some(r.unwrap_or_else(|e| vec![vec![String::new(), String::new(), String::new(), e]]));
            }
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
        term.draw(|f| app.draw(f))?;
        if !event::poll(Duration::from_millis(100))? { continue; }
        let Event::Key(k) = event::read()? else { continue };
        if k.kind != KeyEventKind::Press { continue; }
        let n = app.rows().len();
        if app.typing {
            match k.code { KeyCode::Enter => app.typing = false, KeyCode::Esc => { app.typing = false; app.filter.clear() } KeyCode::Backspace => { app.filter.pop(); } KeyCode::Char(c) => app.filter.push(c), _ => {} }
            app.table.select(None);
            continue;
        }
        let sel = app.table.selected().unwrap_or(0);
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
            KeyCode::Char('d') if app.tab == Tab::Stacks && app.grouped => app.detail = !app.detail,
            KeyCode::Char('v') if app.tab == Tab::Stacks => { app.grouped = !app.grouped; app.table.select(None); }
            KeyCode::Tab | KeyCode::BackTab => {
                let i = TABS.iter().position(|(t, _)| *t == app.tab).unwrap();
                app.tab = TABS[if k.code == KeyCode::Tab { (i + 1) % TABS.len() } else { (i + TABS.len() - 1) % TABS.len() }].0;
                app.table.select(None);
                if (app.tab == Tab::Drift && app.drift.is_none()) || (app.tab == Tab::Doctor && app.doctor.is_none()) || (app.tab == Tab::Outdated && app.outdated.is_none()) { app.refresh(); }
            }
            KeyCode::Char('/') => app.typing = true,
            KeyCode::Char('r') => app.refresh(),
            KeyCode::Down | KeyCode::Char('j') => app.table.select(Some(if app.table.selected().is_none() { 0 } else { (sel + 1).min(n.saturating_sub(1)) })),
            KeyCode::Up | KeyCode::Char('k') => app.table.select(Some(sel.saturating_sub(1))),
            _ => {}
        }
    }
}

/// `strig outdated --json` as a subprocess (the update logic prints as it goes; exit 3 = updates found). Queries registries, so it can take a while.
fn outdated() -> Result<Vec<Vec<String>>, String> {
    let o = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?).args(["outdated", "--json"]).output().map_err(|e| e.to_string())?;
    if !matches!(o.status.code(), Some(0 | 3)) { return Err(String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("outdated failed").to_string()); }
    let v: Vec<serde_json::Value> = serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?;
    let g = |r: &serde_json::Value, k: &str| r[k].as_str().unwrap_or("").to_string();
    Ok(v.iter().map(|r| vec![g(r, "stack"), g(r, "service"), g(r, "image"), g(r, "note")]).collect())
}

/// Status cells: red = broken, yellow = partly down or needs attention, green = fine.
fn color(c: &str) -> Style {
    let fg = if matches!(c, "ERROR" | "unreachable") || c.starts_with("ERROR") || c.starts_with("unreachable") || c == "not deployed" || c.starts_with("missing") || c.starts_with("extra") { Color::Red }
        else if c == "WARNING" || c.starts_with("differs") { Color::Yellow }
        else if c == "restarting" || c == "paused" || c == "created" { Color::Yellow }
        else if c == "exited" || c == "dead" { Color::Red }
        else if c == "OK" || c == "FIXED" || c == "running" { Color::Green }
        else if let Some((r, rest)) = c.strip_suffix(" up").and_then(|x| x.split_once('/')) { if r == rest { Color::Green } else { Color::Yellow } }
        else { return Style::new() };
    Style::new().fg(fg)
}

/// Table sized to `width`: when too wide, the widest of the `shave` columns shrink first (down to 8).
fn table<'a>(rows: Vec<Vec<String>>, cols: &[&str], width: u16, shave: &[usize]) -> Table<'a> {
    let mut w: Vec<usize> = (0..cols.len()).map(|i| rows.iter().map(|r| r[i].chars().count()).chain([cols[i].len()]).max().unwrap()).collect();
    let avail = (width as usize).saturating_sub(2 * (cols.len() - 1));
    while w.iter().sum::<usize>() > avail {
        let Some(i) = shave.iter().copied().filter(|&i| w[i] > 8).max_by_key(|&i| w[i]) else { break };
        w[i] -= 1;
    }
    Table::new(rows.into_iter().map(|r| Row::new(r.into_iter().map(|c| { let st = color(&c); Cell::from(c).style(st) }))), w.iter().map(|&x| Constraint::Length(x as u16)).collect::<Vec<_>>())
        .header(Row::new(cols.iter().map(|c| c.to_uppercase())).style(Style::new().add_modifier(Modifier::BOLD))).row_highlight_style(Style::new().add_modifier(Modifier::REVERSED)).column_spacing(2)
}
