//! Read-only inventory (`ls`, `drift`) and the `deploy` wrapper for the homelab repo (Git = target state, hosts = actual state).
use crate::coolify::run_on;
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) struct Stack { pub name: String, pub host: String, pub domains: Vec<String>, pub auth: Vec<String>, pub services: Vec<(String, String, Vec<String>)> }

fn yaml(p: &std::path::Path) -> Value { std::fs::read_to_string(p).ok().and_then(|t| serde_saphyr::from_str(&t).ok()).unwrap_or(Value::Null) }
fn strs(v: &Value) -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() }

/// Per service in compose order: (service name, `name:tag` with digest dropped and `latest` if no tag, hostnames from its Traefik `Host(...)` labels).
pub(crate) fn services(compose: &Value) -> Vec<(String, String, Vec<String>)> {
    compose["services"].as_object().into_iter().flatten().filter_map(|(n, s)| {
        let i = s["image"].as_str()?;
        let r = i.split('@').next().unwrap();
        let img = if r.rsplit('/').next().unwrap().contains(':') { r.to_string() } else { format!("{r}:latest") };
        let labels: Vec<&str> = match &s["labels"] { Value::Array(a) => a.iter().filter_map(Value::as_str).collect(), Value::Object(o) => o.values().filter_map(Value::as_str).collect(), _ => vec![] };
        // shortcut: only `Host(`a`, `b`)`, not HostRegexp; upgrade if such a rule shows up
        let hosts = labels.iter().flat_map(|l| l.split("Host(").skip(1).flat_map(|p| p.split(')').next().unwrap_or("").split('`').skip(1).step_by(2).map(String::from).collect::<Vec<_>>()).collect::<Vec<_>>()).collect();
        Some((n.clone(), img, hosts))
    }).collect()
}

/// Domains behind forward-auth: all if `auth`, else `auth_domains`.
pub(crate) fn auth_domains(meta: &Value) -> Vec<String> {
    if meta["auth"].as_bool() == Some(true) { strs(&meta["domains"]) } else { strs(&meta["auth_domains"]) }
}

pub(crate) fn root() -> std::path::PathBuf { std::env::var_os("STRIG_HOME").map(Into::into).unwrap_or_else(|| ".".into()) }

/// Stacks per host from `host_vars/<host>/stacks.yml`, plus the ssh target per host from `inventory.yml`.
pub(crate) fn load(root: &std::path::Path) -> Result<(Vec<Stack>, BTreeMap<String, String>), String> {
    let inv = yaml(&root.join("inventory.yml"));
    let hv = root.join("host_vars");
    let rd = std::fs::read_dir(&hv).map_err(|e| format!("{}: {e} (run in the homelab repo or set STRIG_HOME)", hv.display()))?;
    let (mut out, mut ssh) = (vec![], BTreeMap::new());
    let mut hosts: Vec<_> = rd.flatten().filter(|d| d.path().is_dir()).map(|d| d.file_name().to_string_lossy().into_owned()).collect();
    hosts.sort();
    for h in hosts {
        let i = &inv["all"]["children"]["homelab"]["hosts"][&h];
        if let Some(addr) = i["ansible_host"].as_str() {
            ssh.insert(h.clone(), i["ansible_user"].as_str().map_or(addr.to_string(), |u| format!("{u}@{addr}")));
        }
        for n in strs(&yaml(&hv.join(&h).join("stacks.yml"))["stacks"]) {
            let d = root.join("stacks").join(&n);
            let meta = yaml(&d.join("meta.yml"));
            let compose = ["compose.yml", "compose.yaml", "docker-compose.yml"].iter().map(|f| yaml(&d.join(f))).find(|v| !v.is_null()).unwrap_or(Value::Null);
            out.push(Stack { name: n, host: h.clone(), domains: strs(&meta["domains"]), auth: auth_domains(&meta), services: services(&compose) });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((out, ssh))
}

/// (project, service, state) per compose container on a host.
pub(crate) fn containers(ssh: &str) -> Result<Vec<(String, String, String)>, String> {
    let o = run_on(ssh, r#"docker ps -a --format '{{.Label "com.docker.compose.project"}}|{{.Label "com.docker.compose.service"}}|{{.State}}'"#)?;
    Ok(o.lines().filter_map(|l| { let mut p = l.splitn(3, '|'); Some((p.next()?.into(), p.next()?.into(), p.next()?.into())) }).filter(|(p, _, _): &(String, String, String)| !p.is_empty()).collect())
}

/// (project -> running containers, all containers).
pub(crate) fn counts(c: &[(String, String, String)]) -> BTreeMap<String, (usize, usize)> {
    let mut m: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (p, _, s) in c { let e = m.entry(p.clone()).or_default(); e.1 += 1; if s == "running" { e.0 += 1; } }
    m
}

pub(crate) fn running(ssh: &str) -> Result<BTreeMap<String, (usize, usize)>, String> { containers(ssh).map(|c| counts(&c)) }

fn table(rows: Vec<Vec<String>>) {
    let w: Vec<usize> = (0..rows[0].len()).map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap()).collect();
    for r in rows { println!("{}", r.iter().zip(&w).map(|(c, w)| format!("{c:w$}")).collect::<Vec<_>>().join("  ").trim_end()); }
}

/// `[<stack>...] [--host <host>...]` filter of ls: stacks OR-ed, hosts OR-ed, both AND-ed.
/// Every unknown stack/host, or a stack not on the given hosts, is an error (nothing is printed).
fn filtered(names: &[String], hosts: &[String]) -> Result<(Vec<Stack>, BTreeMap<String, String>), String> {
    let (stacks, ssh) = load(&root())?;
    let mut bad: Vec<String> = names.iter().filter(|n| !stacks.iter().any(|s| s.name == **n)).map(|n| format!("unknown stack `{n}`")).collect();
    bad.extend(hosts.iter().filter(|h| !stacks.iter().any(|s| &s.host == *h)).map(|h| format!("unknown host `{h}`")));
    let keep = |s: &Stack| (names.is_empty() || names.contains(&s.name)) && (hosts.is_empty() || hosts.contains(&s.host));
    if bad.is_empty() { bad.extend(names.iter().filter(|n| !stacks.iter().any(|s| s.name == **n && keep(s))).map(|n| format!("stack `{n}` is not on the given host"))); }
    if !bad.is_empty() { return Err(bad.join("\n")); }
    let stacks: Vec<_> = stacks.into_iter().filter(keep).collect();
    let ssh = ssh.into_iter().filter(|(h, _)| stacks.iter().any(|s| &s.host == h)).collect();
    Ok((stacks, ssh))
}

/// Live state per host: (project -> running, all). Errors per host are returned, not printed.
pub(crate) type Live = BTreeMap<String, BTreeMap<String, (usize, usize)>>;

/// Rows of `ls` for `cols` (every cell filled; sorted by columns only when `shown`). Without `live` host entry the state is `?`.
pub(crate) fn ls_rows(stacks: &[Stack], live: &Live, cols: &[&str], shown: bool) -> Vec<Vec<String>> {
    // `name:tag` -> (name, tag); the first `:` after the last `/` splits (an earlier one is a registry port, a later one is inside `${VAR:-x}`)
    let split = |i: &str| { let base = i.rfind('/').map_or(0, |c| c + 1); i[base..].find(':').map_or((i.to_string(), String::new()), |c| (i[..base + c].to_string(), i[base + c + 1..].to_string())) };
    // full rows first (every cell filled), then sort by the shown columns in order, then blank repeated leading cells
    let mut data: Vec<Vec<String>> = vec![];
    for s in stacks {
        // lines of (service, image, domain): each service with its own domains (from its labels), then leftover meta domains
        let mut lines: Vec<(String, String, String)> = vec![];
        for (svc, img, hosts) in &s.services {
            let mine: Vec<&String> = s.domains.iter().filter(|d| hosts.contains(d)).collect();
            for i in 0..mine.len().max(1) { lines.push((svc.clone(), img.clone(), mine.get(i).map_or(String::new(), |d| d.to_string()))); }
        }
        let used: Vec<&String> = s.services.iter().flat_map(|(_, _, h)| h).collect();
        lines.extend(s.domains.iter().filter(|d| !used.contains(d)).map(|d| (String::new(), String::new(), d.clone())));
        if lines.is_empty() { lines.push(Default::default()); }
        for (svc, img, dom) in &lines {
            data.push(cols.iter().map(|c| match *c {
                "domains" => dom.clone(),
                "auth" => if dom.is_empty() { String::new() } else if s.auth.contains(dom) { "yes".into() } else { "no".into() },
                "service" => svc.clone(),
                "image" => split(img).0,
                "tag" => split(img).1,
                "stack" => s.name.clone(),
                "host" => s.host.clone(),
                _ => match live.get(&s.host) { None => "?".into(), Some(m) => m.get(&s.name).map_or("not deployed".into(), |(r, a)| format!("{r}/{a} up")) },
            }).collect());
        }
    }
    // rows without any visible value (e.g. a domain-only line when no domain column is shown) carry no information
    data.retain(|r| r.iter().any(|c| !c.is_empty()));
    // only with --show: by the shown columns (stable, empty last); the default view keeps stacks by name and services in compose order
    if shown { data.sort_by(|a, b| a.iter().zip(b).map(|(x, y)| (x.is_empty(), x).cmp(&(y.is_empty(), y))).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)); }
    data
}

pub(crate) fn ls(names: &[String], hosts: &[String], show: Option<Vec<String>>, json: bool) -> Result<(), String> {
    const COLS: [&str; 8] = ["stack", "host", "state", "service", "image", "tag", "domains", "auth"];
    let shown = show.is_some();
    let cols: Vec<&str> = show.as_ref().map_or(COLS.to_vec(), |c| c.iter().map(String::as_str).collect());
    if let Some(c) = cols.iter().find(|c| !COLS.contains(c)) { return Err(format!("unknown column `{c}` (one of: {})", COLS.join(", "))); }
    let (stacks, ssh) = filtered(names, hosts)?;
    let mut live = Live::new();
    // only `state` needs ssh
    if cols.contains(&"state") { for (h, t) in &ssh { match running(t) { Ok(m) => { live.insert(h.clone(), m); } Err(e) => eprintln!("warning: {h}: {e}") } } }
    let data = ls_rows(&stacks, &live, &cols, shown);
    if json {
        let objs: Vec<_> = data.iter().map(|r| serde_json::Value::Object(cols.iter().zip(r).map(|(c, v)| (c.to_string(), v.clone().into())).collect())).collect();
        println!("{}", serde_json::to_string_pretty(&objs).map_err(|e| e.to_string())?);
        return Ok(());
    }
    let mut rows = vec![cols.iter().map(|c| c.to_uppercase()).collect::<Vec<_>>()];
    let mut prev: Option<Vec<String>> = None;
    for mut r in data {
        let orig = r.clone();
        let mut same = prev.is_some();
        for i in 0..r.len() { if same && prev.as_ref().unwrap()[i] == orig[i] { r[i].clear(); } else { same = false; } }
        let dup = prev.as_ref() == Some(&orig);
        prev = Some(orig);
        if !dup { rows.push(r); }
    }
    table(rows);
    Ok(())
}

/// One drift finding: host, stack, kind (missing|extra|differs), text.
pub(crate) type Finding = (String, String, &'static str, &'static str);

/// Git vs hosts: missing (in Git, no containers), extra (containers, not in Git), differs (deployed compose.yml != Git).
/// Returns the findings and the hosts that were skipped (host, last error line).
pub(crate) fn find_drift() -> Result<(Vec<Finding>, Vec<(String, String)>), String> {
    let r = root();
    let (stacks, ssh) = load(&r)?;
    let (mut found, mut skipped) = (vec![], vec![]);
    for (h, t) in &ssh {
        let live = match running(t) { Ok(l) => l, Err(e) => { skipped.push((h.clone(), e.lines().last().unwrap_or("").to_string())); continue } };
        let want: Vec<&Stack> = stacks.iter().filter(|s| &s.host == h).collect();
        // compose.yml hashes on the host (stacks_dir = ~/homelab/stacks, see group_vars)
        let rem = run_on(t, "cd homelab/stacks 2>/dev/null && sha256sum */compose.yml || true")?;
        let rem: BTreeMap<&str, &str> = rem.lines().filter_map(|l| l.split_once("  ")).map(|(h, f)| (f.split('/').next().unwrap(), h)).collect();
        for s in &want {
            let local = run_on("local", &format!("shasum -a 256 '{}'", r.join("stacks").join(&s.name).join("compose.yml").display()))
                .ok().and_then(|o| o.split_whitespace().next().map(String::from));
            let msg = if !live.contains_key(&s.name) { Some(("missing", "missing (in Git, no containers)")) }
                else if local.is_some() && rem.get(s.name.as_str()).map(|x| Some(*x) != local.as_deref()) != Some(false) { Some(("differs", "differs (deployed compose.yml != Git)")) }
                else { None };
            if let Some((k, m)) = msg { found.push((h.clone(), s.name.clone(), k, m)); }
        }
        for p in live.keys().filter(|p| !want.iter().any(|s| &s.name == *p)) { found.push((h.clone(), p.clone(), "extra", "extra (running, not in Git)")); }
    }
    Ok((found, skipped))
}

/// Prints `find_drift`. Returns the number of findings.
pub(crate) fn drift(json: bool) -> Result<usize, String> {
    let (found, skipped) = find_drift()?;
    for (h, e) in &skipped { eprintln!("warning: {h}: skipped: {e}"); }
    if json {
        let v: Vec<_> = found.iter().map(|(h, s, k, _)| serde_json::json!({"host": h, "stack": s, "kind": k})).collect();
        println!("{}", serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?);
    } else {
        for (h, s, _, m) in &found { println!("{h}: {s}: {m}"); }
        if found.is_empty() { println!("no drift"); }
    }
    Ok(found.len())
}

/// `strig deploy <stack>|--host <host> [ansible-playbook flags]`: the only deploy path stays Ansible.
pub(crate) fn deploy(stack: Option<&str>, host: Option<&str>, pull: bool, orphans: bool, wait: bool, extra: &[String]) -> Result<i32, String> {
    if wait && stack.is_none() { return Err("--wait needs a stack (not --host)".into()); }
    let host = match (host, stack) {
        (Some(h), _) => h.to_string(),
        (None, Some(n)) => load(&root())?.0.iter().find(|s| s.name == n).ok_or(format!("unknown stack `{n}` (not in any host_vars)"))?.host.clone(),
        _ => return Err("usage: strig deploy <stack> | --host <host>".into()),
    };
    let mut c = std::process::Command::new("ansible-playbook");
    c.current_dir(root()).args(["site.yml", "--limit", &host]);
    if let Some(n) = stack { c.arg("-e").arg(format!("only={n}")); }
    if pull { c.args(["-e", "pull_always=true"]); }
    if orphans { c.args(["-e", "remove_orphans=true"]); }
    let rc = c.args(extra).status().map_err(|e| format!("ansible-playbook: {e}"))?.code().unwrap_or(1);
    if rc != 0 || !wait { return Ok(rc); }
    let n = stack.unwrap();
    let (st, ssh) = load(&root())?;
    let h = &st.iter().find(|s| s.name == n).ok_or(format!("unknown stack `{n}`"))?.host;
    let t = ssh.get(h).ok_or(format!("no ssh target for host {h}"))?;
    println!("{n:14} health  waiting (max 120 s)");
    let t0 = std::time::Instant::now();
    // STRIG_WAIT_SECS="<min>,<max>,<poll>" overrides the 10/120/5 s defaults (used by the tests)
    let (mn, mx, po) = std::env::var("STRIG_WAIT_SECS").ok().and_then(|v| { let p: Vec<u64> = v.split(',').filter_map(|x| x.parse().ok()).collect(); (p.len() == 3).then(|| (p[0], p[1], p[2])) }).unwrap_or((10, 120, 5));
    match health(t, n, mn, mx, po) {
        Ok(()) => { println!("{n:14} healthy ({} s)", t0.elapsed().as_secs()); Ok(0) }
        Err(e) => { eprintln!("{e}"); Ok(1) }
    }
}

/// Healthy = every container healthy (or running without restarts / exited 0 if it has no healthcheck) for `min` seconds; error after `max`.
pub(crate) fn health(t: &str, n: &str, min: u64, max: u64, poll: u64) -> Result<(), String> {
    let cmd = r#"for c in $(docker ps -aq --filter label=com.docker.compose.project=__N__); do docker inspect --format '{{.Name}} {{.State.Status}} {{.State.ExitCode}} {{.RestartCount}} {{if .State.Health}}{{.State.Health.Status}}{{else}}-{{end}}' $c; done"#.replace("__N__", n);
    let start = std::time::Instant::now();
    let mut shown = 0;
    let mut first: BTreeMap<String, String> = Default::default();
    loop {
        let o = run_on(t, &cmd)?;
        let mut bad = vec![];
        for l in o.lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            let [name, st, code, rc, h] = f[..] else { continue };
            let rc0 = first.entry(name.into()).or_insert(rc.into()).clone();
            // a one-shot container that exited 0 is fine; its (inherited image) healthcheck status is stale after exit
            let ok = match (h, st) { (_, "exited") => code == "0", ("healthy", _) => true, ("-", "running") => rc == rc0, _ => false };
            if !ok { bad.push(format!("{name} ({st}, health {h}, restarts {rc})")); }
        }
        if o.trim().is_empty() { bad.push("no containers".into()); }
        let el = start.elapsed().as_secs();
        if bad.is_empty() && el >= min { return Ok(()); }
        if el >= max { return Err(format!("{n}: not healthy after {max} s: {}", bad.join(", "))); }
        if !bad.is_empty() && el / 15 > shown { shown = el / 15; println!("{n:14} health  waiting ({el} s): {}", bad.join(", ")); }
        std::thread::sleep(std::time::Duration::from_secs(poll));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn y(s: &str) -> Value { serde_saphyr::from_str(s).unwrap() }
    #[test]
    fn health_with_fake_docker() {
        let d = std::env::temp_dir().join(format!("strig-health-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let dk = d.join("docker");
        std::fs::write(&dk, format!("#!/bin/sh\ncase \"$1\" in ps) echo c;; inspect) cat '{}'/state;; esac\n", d.display())).unwrap();
        std::fs::set_permissions(&dk, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        // shortcut: PATH is process-wide; this is the only test touching it
        unsafe { std::env::set_var("PATH", format!("{}:{}", d.display(), std::env::var("PATH").unwrap())); }
        let st = |l: &str| std::fs::write(d.join("state"), format!("{l}\n")).unwrap();
        st("/a running 0 0 healthy");
        assert!(health("local", "a", 0, 3, 1).is_ok());
        st("/a running 0 0 -");
        assert!(health("local", "a", 0, 3, 1).is_ok());
        st("/a running 0 0 starting");
        assert!(health("local", "a", 0, 2, 1).unwrap_err().contains("starting"));
        st("/a exited 0 0 unhealthy");
        assert!(health("local", "a", 0, 2, 1).is_ok());
        st("/a exited 1 0 -");
        assert!(health("local", "a", 0, 2, 1).unwrap_err().contains("exited"));
        st("");
        assert!(health("local", "a", 0, 2, 1).unwrap_err().contains("no containers"));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn tag_and_auth() {
        assert_eq!(services(&y("services:\n b: {image: 'localhost:5000/z'}\n a: {image: 'ghcr.io/x/y:1.2@sha256:ab', labels: ['traefik.x.rule=Host(`h.org`) && PathPrefix(`/`)', 'o=Host(`a.org`, `b.org`)']}\n c: {image: nginx}")),
            [("b".to_string(), "localhost:5000/z:latest".to_string(), vec![]), ("a".into(), "ghcr.io/x/y:1.2".into(), vec!["h.org".into(), "a.org".into(), "b.org".into()]), ("c".into(), "nginx:latest".into(), vec![])]);
        assert_eq!(auth_domains(&y("domains: [a]\nauth: true")), ["a"]);
        assert_eq!(auth_domains(&y("domains: [a,b]\nauth_domains: [b]")), ["b"]);
    }
}
