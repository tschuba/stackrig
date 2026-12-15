mod cli;
mod coolify;
mod doctor;
mod domain;
mod gitops;
mod help;
mod mv;
mod mvstack;
mod newstack;
mod ops;
mod proxy;
mod render;
mod route;
mod secrets;
mod update;
#[cfg(feature = "tui")]
mod tui;

use crate::{cli::{Cmd::*, Coolify as Co, Proxy as Px}, coolify::*, doctor::*, help::*, mv::*, proxy::*, render::*, route::*};

/// A stack dir with this file is refused by render/up; the file's text is the reason. Also usable by hand.
const LOCK: &str = ".lock";

fn die(e: impl std::fmt::Display, code: i32) -> ! { eprintln!("error: {e}"); std::process::exit(code) }

/// Renders the stack in `dir` (refused while locked). `proxied` = emit the plain-http labels used behind Coolify's Traefik.
fn render_dir(dir: &str, proxied: bool) -> (String, Vec<String>, std::path::PathBuf) {
    let dir = std::path::Path::new(dir).canonicalize().unwrap_or_else(|e| { eprintln!("{dir}: {e}"); std::process::exit(1) });
    if let Ok(reason) = std::fs::read_to_string(dir.join(LOCK)) { die(format!("{} is locked ({LOCK}): {}", dir.display(), reason.trim()), 1) }
    let stack = dir.file_name().unwrap().to_string_lossy().to_lowercase();
    let src = ["docker-compose.yml", "docker-compose.yaml", "compose.yml", "compose.yaml"].iter().map(|f| dir.join(f)).find(|p| p.exists())
        .unwrap_or_else(|| { eprintln!("no compose file in {}", dir.display()); std::process::exit(1) });
    let (out, domains) = render(src.to_str().unwrap(), &stack, proxied);
    (out, domains, dir)
}

fn main() {
    use std::process::{exit, Command};
    let mut a: Vec<String> = std::env::args().collect();
    #[cfg(feature = "tui")]
    {
        use std::io::IsTerminal;
        if a.len() == 1 && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() { match tui::run() { Ok(()) => exit(0), Err(e) => die(e, 1) } }
    }
    // help is hand-written: map `coolify <sub> --help` and `help coolify <sub>` to the per-command topics
    let key = |c: &[String]| match c { [m, ..] if m == "move" => "coolify-move", [p, r, ..] if p == "proxy" && r == "route" => "route", [c, ..] => c, [] => "" }.to_string();
    if a.get(1).map(String::as_str) == Some("help") && a.get(2).map(String::as_str) == Some("coolify") && a.len() > 3 { a.remove(2); let k = key(&a[2..]); a.truncate(2); a.push(k); }
    let mut h = a.clone();
    if h.get(1).map(String::as_str) == Some("coolify") && h.len() > 3 && h[3..].iter().any(|x| x == "-h" || x == "--help") && h[2] != "-h" {
        let c = key(&h[2..]);
        h = vec![h[0].clone(), c, "--help".into()];
    }
    if let Some(c) = help_main(&h) { exit(c); }
    if matches!(a.get(1).map(String::as_str), Some("import" | "proxy")) { die(format!("`strig {0}` moved to `strig coolify {0}`", a[1]), 2) }
    if matches!(a.get(1).map(String::as_str), Some("migrate" | "route")) { die(format!("`strig {}` is now `strig coolify {}`", a[1], if a[1] == "migrate" { "import --secrets" } else { "proxy route" }), 2) }
    if a.get(1).map(String::as_str) == Some("coolify") && a.len() == 2 { eprintln!("{}", help_for("coolify").unwrap()); exit(2) }
    // `doctor fix` is the old spelling of `doctor --fix`
    if a.get(1).map(String::as_str) == Some("doctor") && a.get(2).map(String::as_str) == Some("fix") { a[2] = "--fix".into(); }
    let known = a.get(1).is_some_and(|c| cli::CMDS.contains(&c.as_str()));
    if !known { eprintln!("{HELP}"); exit(2) }
    let r: Result<i32, String> = match <cli::Cli as clap::Parser>::try_parse_from(&a).unwrap_or_else(|e| e.exit()).cmd {
        Ls { stacks, hosts, show, json } => ops::ls(&stacks, &hosts, show, json).map(|_| 0),
        Drift { json } => ops::drift(json).map(|n| (n > 0) as i32),
        Env { action, stack } => newstack::env(if matches!(action, cli::EnvAction::View) { "view" } else { "edit" }, &stack).map(|_| 0),
        Completions { shell } => {
            use clap::CommandFactory;
            let mut c = cli::Cli::command();
            clap_complete::generate(shell, &mut c, "strig", &mut std::io::stdout());
            Ok(0)
        }
        Update(a) => update::update(a),
        Outdated(a) => update::outdated(a),
        Pin(a) => update::pin(a),
        Deploy { host, stack, pull, remove_orphans, wait, ansible } => ops::deploy(stack.as_deref(), host.as_deref(), pull, remove_orphans, wait, &ansible),
        New { name, host, auth, c } => newstack::new(&name, &host, auth, &c).map(|_| 0),
        Add { stack, service, c } => newstack::add(&stack, &service, &c).map(|_| 0),
        Domain { op, stack, domain, dry_run } => domain::domain(matches!(op, cli::DomainOp::Add), &stack, &domain, dry_run).map(|_| 0),
        Mv { stack, to, dry_run } => mvstack::mv(&stack, &to, dry_run).map(|_| 0),
        Render { all: Some(root), .. } => Ok(render_all(&root)),
        Render { dir, .. } => { print!("{}", render_dir(&dir.unwrap(), behind_proxy()).0); Ok(0) }
        Up { dir, compose_args } => {
            let (out, _, dir) = render_dir(&dir, behind_proxy());
            // hand the rendered file and both env files to compose (forgetting an --env-file would start with empty secrets)
            let genf = dir.join("docker-compose.generated.yml");
            std::fs::write(&genf, out).unwrap();
            let mut c = Command::new("docker");
            c.args(["compose", "--project-directory"]).arg(&dir).arg("-f").arg(&genf);
            if dir.join(".env").exists() { c.arg("--env-file").arg(dir.join(".env")); }
            c.arg("--env-file").arg(dir.join(".env.generated")).arg("up");
            if compose_args.is_empty() { c.arg("-d"); } else { c.args(compose_args); }
            Ok(c.status().ok().and_then(|s| s.code()).unwrap_or(1))
        }
        Doctor { fix, all, rest } => match (all.as_deref(), rest.as_slice()) {
            (_, [_, _, ..]) => Err("usage: strig doctor [--fix] [<dir> | --all [<root>]]".into()),
            (all, rest) => Ok(doctor(fix, all, rest.first().map(String::as_str))),
        },
        Coolify(c) => match c {
            Co::Import(i) => {
                let migrate = i.secrets;
                // dry run = the real code on a throw-away copy of the target (import: empty, migrate: copy of the existing one), so nothing below `d` changes
                let tmp = if i.dry_run { Some(run_on("local", "mktemp -d").map(|t| t.trim().to_string()).unwrap_or_else(|e| die(e, 1))) } else { None };
                let d = match &tmp {
                    Some(t) => { if migrate { if let Err(e) = run_on("local", &format!("cp -a '{}/.' '{t}/'", i.target_dir)) { die(e, 1) } } t.as_str() }
                    None => &i.target_dir,
                };
                let r = if migrate { migrate_coolify(&i.host, d, &i.only).map(|n| (n > 0) as i32) } else { import_coolify(&i.host, d, &i.only).map(|m| { println!("{m}"); 0 }) };
                if let Some(t) = &tmp { let _ = std::fs::remove_dir_all(t); eprintln!("dry run: nothing was written to the target"); }
                r
            }
            Co::Move { name, target_dir, from, stop, trust, dry_run } => move_coolify(&name, &target_dir, &from, stop, trust.as_deref(), dry_run).map(|_| 0),
            Co::Proxy(Px::Up { trust, port, to, dry_run }) => proxy(Some((&trust, port)), &to, dry_run).map(|_| 0),
            Co::Proxy(Px::Down { to }) => proxy(None, &to, false).map(|_| 0),
            Co::Proxy(Px::Route { dir, from, to, upstream, dest, resolver, dry_run }) => {
                let (_, domains, d) = render_dir(&dir, false);
                let stack = d.file_name().unwrap().to_string_lossy().to_lowercase();
                route(&stack, &domains, &RouteOpts { from, to, upstream, dest, resolver, dry: dry_run }).map(|_| 0)
            }
        },
    };
    // usage errors exit in clap (2); runtime errors are 1
    match r { Ok(c) => exit(c), Err(e) => die(e, 1) }
}
