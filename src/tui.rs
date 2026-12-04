//! Read-only dashboard: the `strig ls` table and the `strig drift` view (Tab cycles), `/` filter, `r` refreshes from the hosts in the background.
use crate::ops::{self, Live, Stack};
use ratatui::{crossterm::event::{self, Event, KeyCode, KeyEventKind}, layout::Constraint, style::{Modifier, Style}, style::Color, text::{Line, Span}, widgets::{Cell, Row, Table, TableState, Paragraph}, layout::Layout, DefaultTerminal, Frame};
use std::{collections::BTreeMap, sync::mpsc, time::Duration};

const COLS: [&str; 8] = ["stack", "host", "state", "service", "image", "tag", "domains", "auth"];
const DCOLS: [&str; 3] = ["host", "stack", "drift"];
const CCOLS: [&str; 2] = ["level", "check"];
const OCOLS: [&str; 4] = ["stack", "service", "image", "update"];
enum Msg { Live(String, Result<BTreeMap<String, (usize, usize)>, String>), Drift(Result<(Vec<ops::Finding>, Vec<(String, String)>), String>), Doctor(Result<Vec<crate::doctor::Line>, String>), Outdated(Result<Vec<Vec<String>>, String>) }
#[derive(PartialEq)]
enum Tab { Stacks, Drift, Doctor, Outdated }

struct App { stacks: Vec<Stack>, ssh: BTreeMap<String, String>, live: Live, errs: BTreeMap<String, String>, pending: usize, tab: Tab, drift: Option<Vec<Vec<String>>>, drift_pending: bool, doctor: Option<Vec<Vec<String>>>, doctor_pending: bool, outdated: Option<Vec<Vec<String>>>, outdated_pending: bool, filter: String, typing: bool, table: TableState, tx: mpsc::Sender<Msg>, rx: mpsc::Receiver<Msg> }

impl App {
    fn cols(&self) -> &'static [&'static str] { match self.tab { Tab::Stacks => &COLS, Tab::Drift => &DCOLS, Tab::Doctor => &CCOLS, Tab::Outdated => &OCOLS } }
    fn rows(&self) -> Vec<Vec<String>> {
        let f = self.filter.to_lowercase();
        let all = match self.tab { Tab::Stacks => ops::ls_rows(&self.stacks, &self.live, &COLS, false), Tab::Drift => self.drift.clone().unwrap_or_default(), Tab::Doctor => self.doctor.clone().unwrap_or_default(), Tab::Outdated => self.outdated.clone().unwrap_or_default() };
        all.into_iter().filter(|r| f.is_empty() || r.iter().any(|c| c.to_lowercase().contains(&f))).collect()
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
        if self.pending > 0 { return; }
        self.errs.clear();
        for (h, t) in self.ssh.clone() { let tx = self.tx.clone(); self.pending += 1; std::thread::spawn(move || { let _ = tx.send(Msg::Live(h, ops::running(&t))); }); }
    }
    fn draw(&mut self, f: &mut Frame) {
        let (rows, cols) = (self.rows(), self.cols());
        let [bar, main, foot] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)]).areas(f.area());
        let tabs = [(Tab::Stacks, "Stacks"), (Tab::Drift, "Drift"), (Tab::Doctor, "Doctor"), (Tab::Outdated, "Outdated")];
        f.render_widget(Line::from(tabs.iter().flat_map(|(t, n)| [Span::styled(format!(" {n} "), if *t == self.tab { Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD) } else { Style::new() }), Span::raw(" ")]).collect::<Vec<_>>()), bar);
        let mut w: Vec<usize> = (0..cols.len()).map(|i| rows.iter().map(|r| r[i].chars().count()).chain([cols[i].len()]).max().unwrap()).collect();
        // too wide: shave the widest of the long columns (service, image, tag, domains) first; stack/host/state/auth stay whole
        let avail = (main.width as usize).saturating_sub(2 * (cols.len() - 1));
        while w.iter().sum::<usize>() > avail {
            let Some(i) = (3..7.min(cols.len())).filter(|&i| w[i] > 8).max_by_key(|&i| w[i]) else { break };
            w[i] -= 1;
        }
        let widths: Vec<_> = w.iter().map(|&x| Constraint::Length(x as u16)).collect();
        let t = Table::new(rows.into_iter().map(|r| {
            // hosts that failed show as unreachable instead of `?`
            let mut r = r;
            if self.tab == Tab::Stacks && self.errs.contains_key(&r[1]) { r[2] = "unreachable".into(); }
            Row::new(r.into_iter().map(|c| { let st = color(&c); Cell::from(c).style(st) }))
        }), widths).header(Row::new(cols.iter().map(|c| c.to_uppercase())).style(Style::new().add_modifier(Modifier::BOLD))).row_highlight_style(Style::new().add_modifier(Modifier::REVERSED)).column_spacing(2);
        f.render_stateful_widget(t, main, &mut self.table);
        let busy = self.pending > 0 || self.drift_pending || self.doctor_pending || self.outdated_pending;
        let status = if self.typing { format!("/{}_  (Enter: apply, Esc: clear)", self.filter) }
            else { format!("q quit  Tab next  / filter{}  r refresh{}{}", if self.filter.is_empty() { String::new() } else { format!(" [{}]", self.filter) }, if busy { "  refreshing…".to_string() } else { String::new() }, if self.errs.is_empty() { String::new() } else { format!("  unreachable: {}", self.errs.keys().cloned().collect::<Vec<_>>().join(", ")) }) };
        f.render_widget(Paragraph::new(status), foot);
    }
}

pub(crate) fn run() -> Result<(), String> {
    let (stacks, ssh) = ops::load(&ops::root())?;
    let (tx, rx) = mpsc::channel();
    let mut app = App { stacks, ssh, live: Live::new(), errs: BTreeMap::new(), pending: 0, tab: Tab::Stacks, drift: None, drift_pending: false, doctor: None, doctor_pending: false, outdated: None, outdated_pending: false, filter: String::new(), typing: false, table: TableState::default(), tx, rx };
    let mut term = ratatui::init();
    let r = looped(&mut term, &mut app);
    ratatui::restore();
    r.map_err(|e| e.to_string())
}

fn looped(term: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    loop {
        while let Ok(m) = app.rx.try_recv() { match m {
            Msg::Live(h, r) => { app.pending -= 1; match r { Ok(m) => { app.live.insert(h, m); } Err(e) => { app.errs.insert(h, e); } } }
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
            KeyCode::Tab => {
                app.tab = match app.tab { Tab::Stacks => Tab::Drift, Tab::Drift => Tab::Doctor, Tab::Doctor => Tab::Outdated, Tab::Outdated => Tab::Stacks };
                app.table.select(None);
                if (app.tab == Tab::Drift && app.drift.is_none()) || (app.tab == Tab::Doctor && app.doctor.is_none()) || (app.tab == Tab::Outdated && app.outdated.is_none()) { app.refresh(); }
            }
            KeyCode::Char('/') => app.typing = true,
            KeyCode::Char('r') => app.refresh(),
            KeyCode::Down | KeyCode::Char('j') => app.table.select(Some((sel + 1).min(n.saturating_sub(1)))),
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
        else if c == "OK" || c == "FIXED" { Color::Green }
        else if let Some((r, rest)) = c.strip_suffix(" up").and_then(|x| x.split_once('/')) { if r == rest { Color::Green } else { Color::Yellow } }
        else { return Style::new() };
    Style::new().fg(fg)
}
