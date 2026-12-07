//! Pure rendering helpers: status colours/symbols and the width-fitting table.
use ratatui::{layout::Constraint, style::{Color, Modifier, Style}, widgets::{Cell, Row, Table}};

static LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) fn toggle_light() { LIGHT.fetch_xor(true, std::sync::atomic::Ordering::Relaxed); }
fn light() -> bool { LIGHT.load(std::sync::atomic::Ordering::Relaxed) }
/// Theme colours: cyan/dark greys on dark terminals, blue/light greys on light ones.
pub(super) fn accent() -> Color { if light() { Color::Blue } else { Color::Cyan } }
pub(super) fn stripe() -> Color { Color::Indexed(if light() { 254 } else { 235 }) }
pub(super) fn selected() -> Color { Color::Indexed(if light() { 252 } else { 238 }) }

/// 0 = broken, 1 = needs attention, 2 = fine/neutral (for "problems first" sorting).
pub(super) fn severity(c: &str) -> u8 { match color(c).fg { Some(Color::Red) => 0, Some(Color::Yellow) => 1, _ => 2 } }

/// Status cells: red = broken, yellow = partly down or needs attention, green = fine.
pub(super) fn color(c: &str) -> Style {
    let fg = if matches!(c, "ERROR" | "unreachable") || c.starts_with("ERROR") || c.starts_with("unreachable") || c == "not deployed" || c.starts_with("missing") || c.starts_with("extra") { Color::Red }
        else if c == "WARNING" || c.starts_with("differs") { Color::Yellow }
        else if c == "restarting" || c == "paused" || c == "created" { Color::Yellow }
        else if c == "exited" || c == "dead" { Color::Red }
        else if c == "OK" || c == "FIXED" || c == "running" { Color::Green }
        else if let Some((r, rest)) = c.strip_suffix(" up").and_then(|x| x.split_once('/')) { if r == rest { Color::Green } else { Color::Yellow } }
        else { return Style::new() };
    Style::new().fg(fg)
}

/// Status symbol in front of coloured cells (also readable without colour).
pub(super) fn sym(c: &str) -> String {
    let s = match color(c).fg { Some(Color::Green) => "● ", Some(Color::Yellow) => "◐ ", Some(Color::Red) => "✖ ", _ => return c.to_string() };
    format!("{s}{c}")
}

/// Table sized to `width`: when too wide, the widest of the `shave` columns shrink first (down to 8).
pub(super) fn table<'a>(rows: Vec<Vec<String>>, cols: &[&str], width: u16, shave: &[usize]) -> Table<'a> {
    let mut w: Vec<usize> = (0..cols.len()).map(|i| rows.iter().map(|r| sym(&r[i]).chars().count()).chain([cols[i].len()]).max().unwrap()).collect();
    let avail = (width as usize).saturating_sub(2 * (cols.len() - 1) + 1);
    while w.iter().sum::<usize>() > avail {
        let Some(i) = shave.iter().copied().filter(|&i| w[i] > 8).max_by_key(|&i| w[i]) else { break };
        w[i] -= 1;
    }
    Table::new(rows.into_iter().enumerate().map(|(n, r)| Row::new(r.into_iter().enumerate().map(|(i, c)| {
            let mut st = color(&c);
            if cols[i] == "host" && !c.is_empty() { st = Style::new().fg([Color::Magenta, Color::LightBlue, Color::LightCyan, Color::LightYellow, Color::LightGreen, Color::LightMagenta][c.bytes().map(usize::from).sum::<usize>() % 6]); }
            if cols[i] == "tag" && c == "latest" { st = Style::new().fg(Color::Yellow); }
            Cell::from(sym(&c)).style(st)
        })).style(if n % 2 == 1 { Style::new().bg(stripe()) } else { Style::new() })), w.iter().map(|&x| Constraint::Length(x as u16)).collect::<Vec<_>>())
        .header(Row::new(cols.iter().map(|c| c.to_uppercase())).style(Style::new().fg(accent()).add_modifier(Modifier::BOLD))).highlight_symbol("▌").row_highlight_style(Style::new().bg(selected()).add_modifier(Modifier::BOLD)).column_spacing(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_colours_and_symbols() {
        assert_eq!(color("running").fg, Some(Color::Green));
        assert_eq!(color("2/3 up").fg, Some(Color::Yellow));
        assert_eq!(color("exited").fg, Some(Color::Red));
        assert_eq!(sym("running"), "● running");
        assert_eq!(sym("nginx"), "nginx");
        assert!(severity("exited") < severity("restarting") && severity("restarting") < severity("plain"));
    }
    #[test]
    fn table_shrinks_shave_columns_only() {
        use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
        let rows = vec![vec!["a".into(), "x".repeat(40)]];
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 3));
        table(rows, &["k", "v"], 20, &[1]).render(buf.area, &mut buf);
        let line: String = (0..20).map(|x| buf[(x, 1)].symbol().to_string()).collect();
        assert_eq!(line.matches('x').count(), 16); // 20 - "a" - 2 spacing - 1 highlight column
    }
}
