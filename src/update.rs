//! `strig update`: newer tags / digest pinning / update (files + git only; deploying is `strig deploy`). Git stays the truth: only compose.yml images change.
use crate::{coolify::run_on, ops};
use serde_json::Value;
use std::process::Command;

// ---- image refs and versions ----

/// `repo[:tag][@digest]` -> (repo, tag, digest). A `:` before the last `/` is a registry port, not a tag.
fn split_ref(r: &str) -> (String, Option<String>, Option<String>) {
    let (r, d) = r.split_once('@').map_or((r, None), |(a, b)| (a, Some(b.to_string())));
    match r.rfind(':').filter(|&i| !r[i..].contains('/')) {
        Some(i) => (r[..i].into(), Some(r[i + 1..].into()), d),
        None => (r.into(), None, d),
    }
}

/// (non-digit prefix, numeric parts, suffix): `v1.2.3-alpine` -> ("v", [1,2,3], "-alpine").
fn parse_tag(t: &str) -> Option<(String, Vec<u64>, String)> {
    let i = t.find(|c: char| c.is_ascii_digit())?;
    let rest = &t[i..];
    let j = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
    let v: Result<Vec<u64>, _> = rest[..j].split('.').map(str::parse).collect();
    Some((t[..i].into(), v.ok()?, rest[j..].into()))
}

/// Number of leading parts that must stay equal: up to and including the first non-zero one (`0.21.0` -> 2, `1.2.3` -> 1).
fn major_len(v: &[u64]) -> usize { v.iter().position(|&x| x != 0).map_or(v.len(), |i| i + 1) }

/// Highest tag in the same format (prefix, suffix, number of parts) that is newer than `cur`; without `major` only within the same major (see `major_len`).
fn newest(cur: &str, tags: &[String], major: bool) -> Option<String> {
    let (p, v, s) = parse_tag(cur)?;
    let k = if major { 0 } else { major_len(&v) };
    tags.iter().filter_map(|t| { let (tp, tv, ts) = parse_tag(t)?; (tp == p && ts == s && tv.len() == v.len() && tv > v && tv[..k] == v[..k]).then_some((tv, t)) })
        .max().map(|(_, t)| t.clone())
}

/// Plain version tags (no suffix), newest first, at most `n`.
fn recent(tags: &[String], n: usize) -> Vec<String> {
    let mut v: Vec<_> = tags.iter().filter_map(|t| { let (p, v, s) = parse_tag(t)?; (s.is_empty() && (p.is_empty() || p == "v")).then_some((v, t.clone())) }).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().take(n).map(|x| x.1).collect()
}

// ---- registry access: crane > curl + docker > curl ----

fn have(c: &str) -> bool {
    static C: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());
    if let Some((_, b)) = C.lock().unwrap().iter().find(|(k, _)| k == c) { return *b; }
    let b = Command::new("sh").args(["-c", &format!("command -v {c}")]).output().is_ok_and(|o| o.status.success());
    C.lock().unwrap().push((c.to_string(), b));
    b
}

/// Memoises a registry lookup per key (also errors) for this run, and successful ones on disk for a while (see `disk_*`).
type Cache = std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Result<Vec<String>, String>>>>;
fn cached(c: &'static Cache, key: String, f: impl FnOnce() -> Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    if let Some(r) = c.lock().unwrap().get(&key) { return r.clone(); }
    let fresh = std::env::var_os("STRIG_CACHE_REFRESH").is_some(); // skip reading the disk cache, still write it
    let r = (if fresh { None } else { disk_get(&key) }).map(Ok).unwrap_or_else(|| { let r = f(); if let Ok(v) = &r { disk_put(&key, v); } r });
    c.lock().unwrap().insert(key, r.clone());
    r
}

/// `$XDG_CACHE_HOME/strig/registry.json` or `~/.cache/strig/registry.json`; `STRIG_CACHE_TTL` seconds (default 600, 0 = off); `STRIG_CACHE_REFRESH=1` ignores what is stored but writes the new answers.
fn cache_file() -> Option<(std::path::PathBuf, u64)> {
    let ttl = std::env::var("STRIG_CACHE_TTL").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
    if ttl == 0 { return None; }
    let dir = std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache")))?;
    Some((dir.join("strig").join("registry.json"), ttl))
}

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn disk_load(path: &std::path::Path) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn disk_get(key: &str) -> Option<Vec<String>> {
    let (path, ttl) = cache_file()?;
    let e = disk_load(&path).remove(key)?;
    (now().saturating_sub(e["t"].as_u64()?) < ttl).then_some(())?;
    e["v"].as_array()?.iter().map(|x| x.as_str().map(String::from)).collect()
}

/// Adds one entry (and drops expired ones); the file is replaced atomically, concurrent writers may lose an entry but never corrupt it.
fn disk_put(key: &str, v: &[String]) {
    let Some((path, ttl)) = cache_file() else { return };
    let mut m = disk_load(&path);
    m.retain(|_, e| e["t"].as_u64().is_some_and(|t| now().saturating_sub(t) < ttl));
    m.insert(key.to_string(), serde_json::json!({"t": now(), "v": v}));
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, Value::Object(m).to_string()).is_ok() { let _ = std::fs::rename(&tmp, &path); }
}

fn registry(repo: &str) -> (String, String) {
    match repo.split_once('/') {
        Some((f, rest)) if f.contains('.') || f.contains(':') || f == "localhost" =>
            (if f == "docker.io" || f == "index.docker.io" { "registry-1.docker.io".into() } else { f.into() }, rest.into()),
        Some(_) => ("registry-1.docker.io".into(), repo.into()),
        None => ("registry-1.docker.io".into(), format!("library/{repo}")),
    }
}

fn http(url: &str, accept: &str, head: bool, tok: Option<&str>, basic: Option<&(String, String)>) -> Result<(u16, String, String), String> {
    use std::io::Write;
    let mut c = Command::new("curl");
    c.args(["-s", "-i", "--max-time", "30", "-H", &format!("Accept: {accept}")]);
    if head { c.arg("-I"); }
    if let Some(t) = tok { c.args(["-H", &format!("Authorization: Bearer {t}")]); }
    // credentials go through a curl config on stdin, not the command line
    if basic.is_some() { c.args(["-K", "-"]).stdin(std::process::Stdio::piped()); }
    let mut ch = c.arg(url).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| format!("curl: {e}"))?;
    if let (Some((u, p)), Some(mut i)) = (basic, ch.stdin.take()) { let _ = writeln!(i, "user = \"{}\"", format!("{u}:{p}").replace('\\', "\\\\").replace('"', "\\\"")); }
    let o = ch.wait_with_output().map_err(|e| format!("curl: {e}"))?;
    let s = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    let (h, b) = s.split_once("\n\n").unwrap_or((&s, ""));
    let st = h.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|x| x.parse().ok()).ok_or(format!("{url}: no HTTP response"))?;
    Ok((st, h.to_string(), b.to_string()))
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let (mut out, mut acc, mut n) = (vec![], 0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => return None };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 { n -= 8; out.push((acc >> n) as u8); acc &= (1 << n) - 1; }
    }
    Some(out)
}

/// `user:password` for a registry from `~/.docker/config.json` (or `$DOCKER_CONFIG`): `auths`, then `credHelpers`, then `credsStore` (`docker-credential-<name> get`).
fn creds(host: &str) -> Option<(String, String)> {
    static C: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Option<(String, String)>>>> = std::sync::LazyLock::new(Default::default);
    if let Some(r) = C.lock().unwrap().get(host) { return r.clone(); }
    let dir = std::env::var_os("DOCKER_CONFIG").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".docker")))?;
    let cfg: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).ok()?).ok()?;
    let r = creds_from(&cfg, host, |h, key| {
        use std::io::Write;
        let mut c = Command::new(format!("docker-credential-{h}")).arg("get").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().ok()?;
        writeln!(c.stdin.take()?, "{key}").ok()?;
        let o = c.wait_with_output().ok()?;
        o.status.success().then(|| serde_json::from_slice(&o.stdout).ok()).flatten()
    });
    C.lock().unwrap().insert(host.to_string(), r.clone());
    r
}

/// The lookup of `creds` without file and process access: `helper(name, server)` returns the helper's JSON.
fn creds_from(cfg: &Value, host: &str, helper: impl Fn(&str, &str) -> Option<Value>) -> Option<(String, String)> {
    let keys: Vec<String> = if host == "registry-1.docker.io" { ["https://index.docker.io/v1/", "index.docker.io", "docker.io", "registry-1.docker.io"].map(String::from).to_vec() } else { vec![host.to_string(), format!("https://{host}")] };
    for k in &keys {
        let Some(a) = cfg["auths"].get(k) else { continue };
        if let Some(d) = a["auth"].as_str().and_then(b64).and_then(|d| String::from_utf8(d).ok()) { if let Some((u, p)) = d.split_once(':') { return Some((u.into(), p.into())); } }
        if let (Some(u), Some(p)) = (a["username"].as_str(), a["password"].as_str()) { return Some((u.into(), p.into())); }
    }
    // like the docker CLI: configured helper, else the platform default (an empty `auths` entry means "ask the keychain")
    let configured = keys.iter().find_map(|k| cfg["credHelpers"][k.as_str()].as_str()).or(cfg["credsStore"].as_str());
    let defaults: &[&str] = if cfg!(target_os = "macos") { &["osxkeychain", "desktop"] } else if cfg!(target_os = "windows") { &["wincred"] } else { &["secretservice", "pass"] };
    let r = match configured { Some(h) => helper(h, &keys[0]), None => defaults.iter().find_map(|h| helper(h, &keys[0])) }?;
    // a helper's token entry (`<token>` user) is an identity token, not a password
    let (u, p) = (r["Username"].as_str()?, r["Secret"].as_str()?);
    (!u.is_empty() && u != "<token>").then(|| (u.into(), p.into()))
}

fn token(h: &str, repo: &str, host: &str) -> Result<String, String> {
    let line = h.lines().find(|l| l.to_lowercase().starts_with("www-authenticate:")).ok_or("registry asks for auth without a challenge")?;
    let attr = |k: &str| { let p = format!("{k}=\""); let i = line.find(&p)? + p.len(); Some(line[i..].split('"').next()?.to_string()) };
    let url = format!("{}?service={}&scope={}", attr("realm").ok_or("no realm in auth challenge")?, attr("service").unwrap_or_default(),
        attr("scope").unwrap_or(format!("repository:{repo}:pull")));
    let (_, _, b) = http(&url, "application/json", false, None, creds(host).as_ref())?;
    let j: Value = serde_json::from_str(&b).map_err(|e| format!("token: {e}"))?;
    j["token"].as_str().or(j["access_token"].as_str()).map(String::from).ok_or("no token in response".into())
}

fn reg_get(repo: &str, suffix: &str, accept: &str, head: bool) -> Result<(String, String), String> {
    let (host, path) = registry(repo);
    let url = format!("https://{host}/v2/{path}/{suffix}");
    let (mut st, mut h, mut b) = http(&url, accept, head, None, None)?;
    let mut tok: Option<String> = None;
    // 429 (rate limit): wait (Retry-After, else 2/4/8 s) and ask again
    for wait in [2u64, 4, 8, 0] {
        if st == 401 && tok.is_none() { tok = Some(token(&h, &path, &host)?); (st, h, b) = http(&url, accept, head, tok.as_deref(), None)?; continue; }
        if st != 429 || wait == 0 { break; }
        let ra = h.lines().find_map(|l| l.to_lowercase().strip_prefix("retry-after:").and_then(|v| v.trim().parse::<u64>().ok()));
        std::thread::sleep(std::time::Duration::from_secs(ra.map_or(wait, |r| r.clamp(1, 15))));
        (st, h, b) = http(&url, accept, head, tok.as_deref(), None)?;
    }
    if st == 429 { return Err(format!("{url}: rate limited (HTTP 429), try again later")); }
    if st != 200 { return Err(format!("{url}: HTTP {st}")); }
    Ok((h, b))
}

fn out(c: &mut Command) -> Result<String, String> {
    let o = c.output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(String::from_utf8_lossy(&o.stderr).trim().to_string()); }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn list_tags(repo: &str) -> Result<Vec<String>, String> {
    static C: Cache = std::sync::LazyLock::new(Default::default);
    cached(&C, format!("tags {repo}"), || list_tags_raw(repo))
}

fn list_tags_raw(repo: &str) -> Result<Vec<String>, String> {
    if have("crane") { return Ok(out(Command::new("crane").args(["ls", repo]))?.lines().map(String::from).collect()); }
    // shortcut: first page only (n=1000, no Link following); upgrade if a repo has more tags than that
    let (_, b) = reg_get(repo, "tags/list?n=1000", "application/json", false)?;
    let j: Value = serde_json::from_str(&b).map_err(|e| e.to_string())?;
    Ok(j["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect())
}

/// Digest of the index/manifest behind `repo:tag` (the same on every architecture).
fn digest(repo: &str, tag: &str) -> Result<String, String> {
    static C: Cache = std::sync::LazyLock::new(Default::default);
    cached(&C, format!("digest {repo}:{tag}"), || digest_raw(repo, tag).map(|d| vec![d])).map(|v| v[0].clone())
}

fn digest_raw(repo: &str, tag: &str) -> Result<String, String> {
    let r = format!("{repo}:{tag}");
    if have("crane") { return out(Command::new("crane").args(["digest", &r])); }
    if have("docker") {
        if let Ok(d) = out(Command::new("docker").args(["buildx", "imagetools", "inspect", &r, "--format", "{{.Manifest.Digest}}"])) { return Ok(d); }
    }
    let acc = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";
    let (h, _) = reg_get(repo, &format!("manifests/{tag}"), acc, true)?;
    h.lines().find_map(|l| l.to_lowercase().strip_prefix("docker-content-digest:").map(|d| d.trim().to_string())).ok_or(format!("{r}: no digest header"))
}

/// Warms the caches for all images in parallel (4 threads), so the sequential pass below only reads them.
fn prefetch(imgs: Vec<String>) {
    let mut jobs: Vec<(String, Option<String>)> = vec![]; // (repo, Some(tag) = digest lookup)
    for i in imgs {
        let (repo, tag, dig) = split_ref(&i);
        match tag.as_deref() {
            None | Some("latest") => if dig.is_none() { jobs.push((repo, Some("latest".into()))); },
            Some(_) => jobs.push((repo, None)),
        }
    }
    jobs.sort();
    jobs.dedup();
    let q = std::sync::Mutex::new(jobs);
    std::thread::scope(|sc| for _ in 0..4 { sc.spawn(|| while let Some((r, t)) = q.lock().unwrap().pop() { let _ = match t { Some(t) => digest(&r, &t).map(|_| ()), None => list_tags(&r).map(|_| ()) }; }); });
}

// ---- per-image logic ----

#[derive(Clone, Copy, PartialEq)]
enum Mode { Check, Pin, Update }

/// What `resolve` found, for `--outdated`: only `Upd` counts as an update.
#[derive(Clone, Copy, PartialEq)]
enum Kind { Upd, Latest, Major, Same }

/// (new image ref if the compose file should change, note for the user)
fn resolve(img: &str, mode: Mode, major: bool) -> Result<(Option<String>, String, Kind), String> {
    let (repo, tag, dig) = split_ref(img);
    match tag.as_deref() {
        None | Some("latest") => {
            if dig.is_some() { return Ok((None, "pinned".into(), Kind::Same)); }
            let d = digest(&repo, "latest")?;
            if mode != Mode::Pin { return Ok((None, format!("latest, registry digest {d}"), Kind::Latest)); }
            let fixed = recent(&list_tags(&repo)?, 20).into_iter().find(|t| digest(&repo, t).is_ok_and(|x| x == d));
            Ok(match fixed {
                Some(t) => (Some(format!("{repo}:{t}@{d}")), format!("latest -> {t}@{d}"), Kind::Same),
                None => (Some(format!("{repo}:latest@{d}")), format!("no fixed tag found for latest, pinned digest only ({d})"), Kind::Same),
            })
        }
        Some(t) => {
            if mode == Mode::Pin { return Ok((None, format!("{t} (fixed)"), Kind::Same)); }
            let tags = list_tags(&repo)?;
            let hint = match (major, newest(t, &tags, true)) { (false, Some(m)) if newest(t, &tags, false).as_ref() != Some(&m) => format!(" (major available: {m}, use --major)"), _ => String::new() };
            let Some(n) = newest(t, &tags, major) else { return Ok((None, format!("{t} up to date{hint}"), if hint.is_empty() { Kind::Same } else { Kind::Major })) };
            if mode == Mode::Check { return Ok((None, format!("{t} -> {n}{hint}"), Kind::Upd)); }
            let new = if dig.is_some() { format!("{repo}:{n}@{}", digest(&repo, &n)?) } else { format!("{repo}:{n}") };
            Ok((Some(new), format!("{t} -> {n}{hint}"), Kind::Upd))
        }
    }
}

/// Calls `f(service, image)` for every `image:` value (also ones with `${VAR}`: the caller decides); `Some` replaces it. Everything else stays byte-identical.
/// shortcut: the service is the key one indent level below `services:`, found line by line (no YAML parse, so anchors/merge keys are not followed).
fn map_images(text: &str, mut f: impl FnMut(&str, &str) -> Option<String>) -> String {
    let (mut in_svcs, mut svc_indent, mut svc) = (false, None::<usize>, String::new());
    text.split_inclusive('\n').map(|l| {
        let t = l.trim_start();
        let indent = l.len() - t.len();
        if !t.is_empty() && !t.starts_with('#') {
            if indent == 0 { in_svcs = t.trim_end() == "services:"; svc_indent = None; svc.clear(); }
            else if in_svcs {
                if svc_indent.is_none() { svc_indent = Some(indent); }
                if Some(indent) == svc_indent { if let Some((k, _)) = t.split_once(':') { svc = k.trim_matches(['"', '\'']).to_string(); } }
            }
        }
        let Some(rest) = t.strip_prefix("image:") else { return l.to_string() };
        let Some(v) = rest.split_whitespace().next().map(|v| v.trim_matches(['"', '\''])) else { return l.to_string() };
        if v.is_empty() { return l.to_string(); }
        f(&svc, v).map_or(l.to_string(), |n| l.replacen(v, &n, 1))
    }).collect()
}

/// An image whose tag is a variable: `repo:${VAR}`, `repo:${VAR:-default}` or `repo:${VAR-default}`, optionally followed by a suffix (`-alpine`).
struct Var<'a> { pre: &'a str, name: &'a str, def: Option<&'a str>, post: &'a str }

fn split_var(img: &str) -> Option<Var<'_>> {
    let s = img.find("${")?;
    let e = s + img[s..].find('}')?;
    let inner = &img[s + 2..e];
    let name = &inner[..inner.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(inner.len())];
    let rest = &inner[name.len()..];
    let def = if rest.is_empty() { None } else { Some(rest.strip_prefix(":-").or(rest.strip_prefix('-'))?) };
    let (pre, post) = (&img[..s], &img[e + 1..]);
    // the variable must sit in the tag (after the last `/`), and nothing else may be a variable
    (!name.is_empty() && pre.ends_with(':') && pre.rfind('/') < pre.rfind(':') && ![pre, post, def.unwrap_or("")].iter().any(|x| x.contains('$')))
        .then_some(Var { pre, name, def, post })
}

/// Value of `name` in `.env` text (surrounding quotes removed).
fn env_get(text: &str, name: &str) -> Option<String> {
    crate::secrets::parse_env(text).into_iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.trim_matches(['"', '\'']).to_string())
}

/// Sets `name=value` in `.env` text: replaces the line or appends one.
fn env_set(text: &str, name: &str, value: &str) -> String {
    let line = format!("{name}={value}");
    if text.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| k == name)) {
        return text.lines().map(|l| if l.split_once('=').is_some_and(|(k, _)| k == name) { line.clone() } else { l.to_string() }).collect::<Vec<_>>().join("\n") + "\n";
    }
    format!("{text}{}{line}\n", if text.is_empty() || text.ends_with('\n') { "" } else { "\n" })
}

/// Text of `<stack>/.env` and whether it is vault-encrypted (a missing file counts as empty and plain).
fn env_read(root: &std::path::Path, dir: &std::path::Path) -> Result<(String, bool), String> {
    let p = dir.join(".env");
    if !p.exists() { return Ok((String::new(), false)); }
    let t = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    if !t.starts_with("$ANSIBLE_VAULT") { return Ok((t, false)); }
    crate::newstack::vault(root, &["decrypt", "--output", "-", &p.to_string_lossy()], None).map(|t| (t, true))
}

fn env_write(root: &std::path::Path, dir: &std::path::Path, text: &str, enc: bool) -> Result<(), String> {
    let p = dir.join(".env");
    if enc { crate::newstack::vault(root, &["encrypt", "--output", &p.to_string_lossy(), "-"], Some(text)).map(|_| ()) } else { std::fs::write(p, text).map_err(|e| e.to_string()) }
}

// ---- interactive ----

/// Reads one trimmed line from stdin; EOF counts as `q`.
fn ask(prompt: &str) -> String {
    use std::io::{BufRead, Write};
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut l = String::new();
    if std::io::stdin().lock().read_line(&mut l).unwrap_or(0) == 0 { return "q".into(); }
    l.trim().to_string()
}

/// Asks about one image (`who` = stack and service label). `proposal` is the new ref `resolve` suggests (if any). Returns the new ref, `None` to keep, or Err(()) to quit.
/// Any other input is taken as a tag and checked against the registry.
fn choose(who: &str, img: &str, proposal: Option<&str>, note: &str) -> Result<Option<String>, ()> {
    let (repo, _, dig) = split_ref(img);
    loop {
        eprintln!("{who} {img}  {note}");
        let a = ask(&match proposal { Some(p) => format!("  apply {p}? [Y]es / [n]o / <tag> / [q]uit: "), None => "  [Enter] keep / <tag> / [q]uit: ".to_string() });
        match a.as_str() {
            "q" | "Q" => return Err(()),
            "n" | "N" => return Ok(None),
            "" | "y" | "Y" if proposal.is_some() || a.is_empty() => return Ok(proposal.map(String::from)),
            tag => match digest(&repo, tag) {
                Ok(d) => return Ok(Some(if dig.is_some() { format!("{repo}:{tag}@{d}") } else { format!("{repo}:{tag}") })),
                Err(e) => eprintln!("  tag `{tag}` not found: {}", e.lines().last().unwrap_or("")),
            },
        }
    }
}

// ---- command ----

/// `*` matches any run of characters (also `/`); everything else literally
fn glob(p: &str, t: &str) -> bool {
    match p.split_once('*') {
        None => p == t,
        Some((h, r)) => t.strip_prefix(h).is_some_and(|t| (0..=t.len()).filter(|i| t.is_char_boundary(*i)).any(|i| glob(r, &t[i..]))),
    }
}

#[derive(clap::Args)]
pub(crate) struct Sel {
    /// Exactly one stack, or --all
    #[arg(required_unless_present = "all")] stack: Option<String>,
    #[arg(long, conflicts_with = "stack")] all: bool,
    #[arg(long)] include: Vec<String>,
    #[arg(long)] exclude: Vec<String>,
}

#[derive(clap::Args)]
pub(crate) struct Git {
    #[arg(long)] commit: bool,
    /// `--branch` or `--branch=<name>`
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "")] branch: Option<String>,
    #[arg(long)] push: bool,
    #[arg(long)] pr: bool,
}

/// `strig update`: bump fixed tags (files and git only).
#[derive(clap::Args)]
pub(crate) struct UpdateArgs {
    #[command(flatten)] sel: Sel,
    #[command(flatten)] git: Git,
    #[arg(short, long)] interactive: bool,
    #[arg(long)] major: bool,
    /// Show what would change (`would change <file>`, `- old` / `+ new`), write and commit nothing
    #[arg(long)] dry_run: bool,
}

/// `strig outdated`: read-only listing of newer tags.
#[derive(clap::Args)]
pub(crate) struct OutdatedArgs {
    #[command(flatten)] sel: Sel,
    /// List every service, not only those with an update
    #[arg(long, conflicts_with = "deployed")] full: bool,
    #[arg(long)] deployed: bool,
    #[arg(long)] major: bool,
    /// Print a JSON array ({stack, service, image, kind, note}) instead of the table and summary
    #[arg(long)] json: bool,
}

/// `strig pin`: pin `latest`/untagged images to a digest.
#[derive(clap::Args)]
pub(crate) struct PinArgs {
    #[command(flatten)] sel: Sel,
    #[command(flatten)] git: Git,
}

struct Opts { inc: Vec<String>, exc: Vec<String>, mode: Mode, inter: bool, outdated: bool, deployed: bool, major: bool, dry: bool, name: Option<String>, branch: bool, bname: Option<String>, pr: bool, push: bool, commit: bool, json: bool }

impl Opts {
    fn new(sel: Sel, git: Git, mode: Mode) -> Result<Opts, i32> {
        Opts::check(sel, git, mode).map_err(|e| { eprintln!("error: {e}"); 2 })
    }
    fn check(sel: Sel, git: Git, mode: Mode) -> Result<Opts, String> {
        // `--include db` means `*/db`
        let pat = |v: Vec<String>| v.into_iter().map(|v| if v.contains('/') { v } else { format!("*/{v}") }).collect::<Vec<_>>();
        // --pr => --branch + --push; --push and --branch => --commit
        let (pr, name) = (git.pr, sel.stack);
        let branch = git.branch.is_some() || pr;
        let push = git.push || pr;
        let commit = git.commit || push || branch;
        let bname = git.branch.filter(|n| !n.is_empty());
        Ok(Opts { inc: pat(sel.include), exc: pat(sel.exclude), mode, inter: false, outdated: false, deployed: false, major: false, dry: false, name, branch, bname, pr, push, commit, json: false })
    }
}

/// today as YYYYMMDD (UTC), from the epoch day (civil-from-days)
pub(crate) fn today() -> String {
    let z = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400) as i64 + 719468;
    let (era, doe) = (z.div_euclid(146097), z.rem_euclid(146097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let (doy, y) = (doe - (365 * yoe + yoe / 4 - yoe / 100), yoe + era * 400);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}{m:02}{d:02}", y + (m <= 2) as i64)
}

pub(crate) fn update(a: UpdateArgs) -> Result<i32, String> {
    let UpdateArgs { sel, git, interactive, major, dry_run } = a;
    match Opts::new(sel, git, Mode::Update) { Ok(o) => run(Opts { inter: interactive, major, dry: dry_run, ..o }), Err(c) => Ok(c) }
}

pub(crate) fn outdated(a: OutdatedArgs) -> Result<i32, String> {
    let git = Git { commit: false, branch: None, push: false, pr: false };
    match Opts::new(a.sel, git, Mode::Check) { Ok(o) => run(Opts { outdated: !a.full, deployed: a.deployed, major: a.major, json: a.json, ..o }), Err(c) => Ok(c) }
}

pub(crate) fn pin(a: PinArgs) -> Result<i32, String> { Opts::new(a.sel, a.git, Mode::Pin).map_or_else(Ok, run) }

fn run(o: Opts) -> Result<i32, String> {
    let Opts { inc, exc, mode, inter, outdated, deployed, major, dry, name, branch, bname, pr, push, commit, json } = o;
    let name = name.as_deref();
    let root = ops::root();
    let (stacks, ssh) = ops::load(&root)?;
    let targets: Vec<_> = stacks.iter().filter(|s| name.is_none_or(|n| *n == s.name)).collect();
    if targets.is_empty() { return Err(format!("unknown stack `{}`", name.unwrap())); }
    // a pattern without `*` that matches nothing is a typo (error); with `*` it only warns
    for p in inc.iter().chain(&exc) {
        if targets.iter().any(|t| t.services.iter().any(|(sv, _, _)| glob(p, &format!("{}/{sv}", t.name)))) { continue; }
        if !p.contains('*') { return Err(format!("no service `{p}` with an image in the selected stacks")); }
        eprintln!("warning: pattern `{p}` matches no service");
    }
    let want0 = |st: &str, sv: &str| { let k = format!("{st}/{sv}"); (inc.is_empty() || inc.iter().any(|p| glob(p, &k))) && !exc.iter().any(|p| glob(p, &k)) };
    let mut rc = 0;
    let (mut n_upd, mut n_stk, mut n_lat, mut n_maj, mut n_skp) = (0, 0, 0, 0, 0); // for the --outdated summary
    let mut n_hint = 0;
    let date = today();
    // one branch per run: `strig/update-<stack>-<date>` for one stack, `strig/update-<date>` for --all, or --branch=<name>
    let branch_name = branch.then(|| bname.clone().unwrap_or_else(|| match name { Some(n) => format!("strig/update-{n}-{date}"), None => format!("strig/update-{date}") }));
    let def = if branch { Some(crate::gitops::default_branch(&root)?) } else { None };
    if let (Some(d), Some(b)) = (&def, &branch_name) { crate::gitops::preflight(&root, d, b)?; }
    // look up registries in parallel up front (not for interactive runs, which would wait for it before the first question)
    if !inter {
        let mut imgs = vec![];
        for s in &targets {
            let Some(f) = ["compose.yml", "compose.yaml", "docker-compose.yml"].iter().map(|f| root.join("stacks").join(&s.name).join(f)).find(|p| p.exists()) else { continue };
            let Ok(t) = std::fs::read_to_string(&f) else { continue };
            map_images(&t, |sv, i| { if want0(&s.name, sv) && !i.contains('$') { imgs.push(i.to_string()); } None });
        }
        prefetch(imgs);
    }
    // one header for all stacks, so the columns are sized over every stack first
    let (mut gw, mut gwi, mut ghdr) = (7, 5, false);
    {
        for s in &targets {
            let Some(f) = ["compose.yml", "compose.yaml", "docker-compose.yml"].iter().map(|f| root.join("stacks").join(&s.name).join(f)).find(|p| p.exists()) else { continue };
            let Ok(t) = std::fs::read_to_string(&f) else { continue };
            map_images(&t, |sv, i| { if want0(&s.name, sv) { gw = gw.max(sv.len() + 1); gwi = gwi.max(i.len()); } None });
        }
    }
    let mut rows: Vec<Value> = vec![];
    let mut on_branch = false; // the branch is created lazily, at the first stack with changes
    let mut done: Vec<(String, String)> = vec![]; // (stack, notes) per commit
    let mut skipped: Vec<(String, String)> = vec![]; // (stack, reason)
    for s in targets {
        let want = |sv: &str| want0(&s.name, sv);
        let dir = root.join("stacks").join(&s.name);
        let Some(file) = ["compose.yml", "compose.yaml", "docker-compose.yml"].iter().map(|f| dir.join(f)).find(|p| p.exists()) else { eprintln!("{}: no compose file", s.name); rc = 1; continue };
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let mut errs = 0;
        let mut quit = false;
        let (mut w, mut wi) = (7, 5); // service column gets +1 below so names never touch the image
        map_images(&text, |sv, i| { if want(sv) { w = w.max(sv.len() + 1); wi = wi.max(i.len()); } None });
        (w, wi) = (gw, gwi);
        let mut header = inter || ghdr;
        let mut env: Option<Result<(String, bool), String>> = None;
        let mut notes: Vec<String> = vec![]; // one line per changed service, for the commit body
        let mut chg: Vec<(String, Option<String>)> = vec![]; // (variable, new value) per image that uses it
        let upd0 = n_upd;
        let new = map_images(&text, |sv, img| {
            if quit || !want(sv) { return None; }
            let who = format!("{:14} {sv:w$}", s.name);
            if !header && !outdated && !json { header = true; println!("{:14} {:w$} {:wi$}  CHANGE", "STACK", "SERVICE", "IMAGE"); }
            let mut skip = |why: &str| { if outdated { n_skp += 1; return; } if json { rows.push(serde_json::json!({"stack": s.name, "service": sv, "image": img, "kind": "skipped", "note": why})); return; } let m = format!("{who} {img:wi$}  skipped ({why})"); if inter { eprintln!("{m}"); } else { println!("{m}"); } };
            // `repo:${VAR}`: the version lives in the stack's .env (default as fallback), so that is what is checked and changed
            let var = split_var(img);
            if var.is_none() && img.contains('$') { skip("variable"); return None; }
            let plain = match &var {
                None => img.to_string(),
                Some(v) => {
                    let cur = match env.get_or_insert_with(|| env_read(&root, &dir)) {
                        Ok((t, _)) => env_get(t, v.name).or(v.def.map(String::from)),
                        Err(e) if mode == Mode::Check => { skip(&format!("variable: .env not readable: {}", e.lines().last().unwrap_or(""))); return None; }
                        Err(e) => { eprintln!("{who} {img}  error: .env not readable: {}", e.lines().last().unwrap_or("")); errs += 1; return None; }
                    };
                    let Some(cur) = cur else { skip("variable"); return None };
                    format!("{}{cur}{}", v.pre, v.post)
                }
            };
            // a variable's new value goes to the .env (collected, applied once per variable below); the compose line stays
            let mut fin = |n: Option<String>| match &var {
                None => n,
                Some(v) => { chg.push((v.name.to_string(), n.and_then(|n| n.strip_prefix(v.pre)?.strip_suffix(v.post).map(String::from)))); None }
            };
            match resolve(&plain, mode, major) {
                // `latest` or a digest pin is only an update/drift if the host's pulled digest differs from the registry's/pinned one
                Ok((_, note, k)) if deployed && (k == Kind::Latest || (k == Kind::Same && split_ref(&plain).2.is_some())) => {
                    let (reg, what) = match split_ref(&plain).2 { Some(d) => (d, "pinned"), None => (note.rsplit(' ').next().unwrap_or("").to_string(), "latest") };
                    let local = ssh.get(&s.host).ok_or(format!("no ssh target for host {}", s.host)).and_then(|t| run_on(t, &format!("docker image inspect --format '{{{{range .RepoDigests}}}}{{{{println .}}}}{{{{end}}}}' '{}'", split_ref(&plain).0 + ":" + split_ref(&plain).1.as_deref().unwrap_or("latest"))));
                    let msg = match local {
                        Ok(l) if l.contains(&reg) => None,
                        Ok(l) => Some(format!("{what}, deployed {} -> registry {reg}", l.lines().next().and_then(|x| x.rsplit('@').next()).unwrap_or("none"))),
                        // image never pulled on the host: a deploy would fetch something new
                        Err(e) if e.contains("No such image") || e.contains("No such object") => Some(format!("{what}, not pulled on host -> registry {reg}")),
                        Err(e) => { eprintln!("{who} {img}  error: {}", e.lines().last().unwrap_or("")); errs += 1; None }
                    };
                    if let Some(m) = msg { n_upd += 1; if json { rows.push(serde_json::json!({"stack": s.name, "service": sv, "image": img, "kind": "update", "note": m})); } else { if !header { header = true; println!("{:14} {:w$} {:wi$}  CHANGE", "STACK", "SERVICE", "IMAGE"); } println!("{who} {img:wi$}  {m}"); } }
                    None
                }
                Ok((_, _, k)) if outdated && k != Kind::Upd => { if k == Kind::Latest { n_lat += 1; } else if k == Kind::Major { n_maj += 1; } None }
                Ok((n, note, k)) if inter => { if k == Kind::Upd { n_upd += 1; } match choose(&who, img, n.as_deref(), &note) { Ok(c) => { if c.is_some() { notes.push(format!("- {sv}: {note}")); } fin(c) } Err(()) => { quit = true; None } } },
                Ok((n, note, k)) => { if note.contains("major available") { n_hint += 1; } if k == Kind::Upd { n_upd += 1; } else if k == Kind::Latest { n_lat += 1; } else if k == Kind::Major { n_maj += 1; } if json { rows.push(serde_json::json!({"stack": s.name, "service": sv, "image": img, "kind": match k { Kind::Upd => "update", Kind::Latest => "latest", Kind::Major => "major", Kind::Same => "current" }, "note": note})); } else { if !header { header = true; println!("{:14} {:w$} {:wi$}  CHANGE", "STACK", "SERVICE", "IMAGE"); } println!("{who} {img:wi$}  {note}"); } if n.is_some() { notes.push(format!("- {sv}: {note}")); } fin(n) }
                Err(e) => { eprintln!("{who} {img}  error: {e}"); errs += 1; None }
            }
        });
        if n_upd > upd0 { n_stk += 1; }
        if header && !inter { ghdr = true; }
        if quit { eprintln!("aborted, {} not written", s.name); return Ok(1); }
        if errs > 0 { rc = 1; if mode != Mode::Check { eprintln!("{}: skipped", s.name); skipped.push((s.name.clone(), "errors while resolving images".into())); } continue; }
        // one value per variable: changed only if every image using it agrees
        let mut set: Vec<(String, String)> = vec![];
        for (n, _) in &chg {
            if set.iter().any(|(x, _)| x == n) { continue; }
            let vals: Vec<_> = chg.iter().filter(|(x, _)| x == n).map(|x| &x.1).collect();
            if vals.iter().any(|v| **v != *vals[0]) { eprintln!("{:14} {n}: images using it get different results, not changed", s.name); }
            else if let Some(v) = vals[0] { set.push((n.clone(), v.clone())); }
        }
        let (mut envt, enc) = match env { Some(Ok(x)) => x, _ => (String::new(), false) };
        if mode == Mode::Check { continue; }
        if dry {
            let rel = |f: &std::path::Path| f.strip_prefix(&root).unwrap_or(f).to_string_lossy().into_owned();
            if !set.is_empty() {
                println!("{:14} would change {}", s.name, rel(&dir.join(".env")));
                for (n, v) in &set { println!("- {n}={}", env_get(&envt, n).unwrap_or_default()); println!("+ {n}={v}"); }
            }
            if new != text {
                println!("{:14} would change {}", s.name, rel(&file));
                for (a, b) in text.lines().zip(new.lines()).filter(|(a, b)| a != b) { println!("- {}", a.trim()); println!("+ {}", b.trim()); }
            }
            continue;
        }
        let files = !set.is_empty() || new != text;
        let fl = if files { "files changed" } else { "files unchanged" };
        let rel = |f: &std::path::Path| f.strip_prefix(&root).unwrap_or(f).to_string_lossy().into_owned();
        let mut changed: Vec<String> = vec![];
        if !set.is_empty() { changed.push(rel(&dir.join(".env"))); }
        if new != text { changed.push(rel(&file)); }
        if commit && files {
            if crate::gitops::dirty(&root, &changed)? { eprintln!("{}: {} has uncommitted changes, skipped", s.name, changed.join(", ")); skipped.push((s.name.clone(), format!("{} has uncommitted changes", changed.join(", ")))); rc = 1; continue; }
            if let (Some(b), false) = (&branch_name, on_branch) { crate::gitops::git(&root, &["switch", "-c", b])?; on_branch = true; }
        }
        if !set.is_empty() {
            for (n, v) in &set { envt = env_set(&envt, n, v); }
            env_write(&root, &dir, &envt, enc)?;
            println!("{:14} files   {} written ({})", s.name, dir.join(".env").display(), set.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(", "));
        }
        if new != text { std::fs::write(&file, &new).map_err(|e| e.to_string())?; println!("{:14} files   {} written", s.name, file.display()); }
        let title = format!("chore({}): {}", s.name, if mode == Mode::Pin { "pin image digests" } else { "update images" });
        if commit && files {
            crate::gitops::commit(&root, &changed, &format!("{title}\n\n{}", notes.join("\n"))).map_err(|e| format!("{}: commit failed ({e}); the files stay written", s.name))?;
            done.push((s.name.clone(), notes.join("\n")));
            println!("{:14} committed: {title}", s.name);
        }
        if files && mode != Mode::Pin { println!("{:14} {fl}, NOT deployed; run: strig deploy {} --wait", s.name, s.name); }
    }
    if push && !done.is_empty() {
        let cur = crate::gitops::current(&root)?;
        crate::gitops::push(&root, &cur).map_err(|e| format!("{e}\ncommits stay local on `{cur}`; retry: git push -u origin {cur}"))?;
        println!("pushed {cur}");
        if let (true, Some(d)) = (pr, &def) {
            let what = if mode == Mode::Pin { "pin image digests" } else { "update images" };
            let title = match name { Some(n) => format!("chore({n}): {what}"), None => format!("chore: {what}") };
            let mut body = if done.len() == 1 { done[0].1.clone() } else { done.iter().map(|(s, n)| format!("### {s}\n{n}")).collect::<Vec<_>>().join("\n\n") };
            if !skipped.is_empty() { body += &format!("\n\nSkipped:\n{}", skipped.iter().map(|(s, r)| format!("- {s}: {r}")).collect::<Vec<_>>().join("\n")); }
            println!("PR: {}", crate::gitops::pr(&root, d, &cur, &title, &body).map_err(|e| format!("{e}\nthe branch `{cur}` is pushed; open the PR by hand: gh pr create --base {d} --head {cur}"))?);
        }
    } else if push { eprintln!("nothing committed, not pushed"); }
    if json { println!("{}", serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?); return Ok(if rc == 0 && n_upd > 0 { 3 } else { rc }); }
    let mut extra = vec![];
    if n_maj > 0 { extra.push(format!("{n_maj} with major update (use --major)")); }
    if n_lat > 0 { extra.push(format!("{n_lat} on latest, not comparable")); }
    if n_skp > 0 { extra.push(format!("{n_skp} skipped")); }
    if rc != 0 { extra.push("with errors, see above".into()); }
    let head = if n_upd == 0 { "all up to date".to_string() } else { format!("{n_upd} updates in {n_stk} stacks") };
    println!("summary: {head}{}", if extra.is_empty() { String::new() } else { format!(" ({})", extra.join(", ")) });
    if mode == Mode::Check && !major {
        println!("note: major versions are excluded (use --major){}", if n_hint > 0 { format!("; major update available for {n_hint} image(s)") } else { String::new() });
    }
    // scripts: 0 = nothing to do, 3 = updates available (--check only; errors stay 1)
    if rc == 0 && mode == Mode::Check && n_upd > 0 { rc = 3; }
    Ok(rc)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(x: &[&str]) -> Vec<String> { x.iter().map(|s| s.to_string()).collect() }
    #[test]
    fn docker_credentials() {
        assert_eq!(b64("dXNlcjpwYXNz").unwrap(), b"user:pass");
        let cfg: Value = serde_json::from_str(r#"{"auths":{"https://index.docker.io/v1/":{"auth":"dXNlcjpwYXNz"},"ghcr.io":{"username":"g","password":"s"}},"credHelpers":{"my.reg":"pass"},"credsStore":"desktop"}"#).unwrap();
        let none = |_: &str, _: &str| None;
        assert_eq!(creds_from(&cfg, "registry-1.docker.io", none), Some(("user".into(), "pass".into())));
        assert_eq!(creds_from(&cfg, "ghcr.io", none), Some(("g".into(), "s".into())));
        let h = |n: &str, k: &str| Some(serde_json::json!({"Username": format!("{n}@{k}"), "Secret": "x"}));
        assert_eq!(creds_from(&cfg, "my.reg", h), Some(("pass@my.reg".into(), "x".into())));
        assert_eq!(creds_from(&cfg, "other.io", h), Some(("desktop@other.io".into(), "x".into())));
        assert_eq!(creds_from(&cfg, "other.io", none), None);
        // no store configured: the platform default helper is asked
        let bare: Value = serde_json::from_str(r#"{"auths":{"https://index.docker.io/v1/":{}}}"#).unwrap();
        assert_eq!(creds_from(&bare, "registry-1.docker.io", |_, _| Some(serde_json::json!({"Username": "u", "Secret": "s"}))), Some(("u".into(), "s".into())));
    }
    #[test]
    fn disk_cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!("strig-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("registry.json");
        assert!(disk_load(&f).is_empty());
        std::fs::create_dir_all(&dir).unwrap();
        let mut m = serde_json::Map::new();
        m.insert("k".into(), serde_json::json!({"t": now(), "v": ["1", "2"]}));
        std::fs::write(&f, Value::Object(m).to_string()).unwrap();
        assert_eq!(disk_load(&f)["k"]["v"], serde_json::json!(["1", "2"]));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn dates() {
        assert_eq!(today().len(), 8);
        assert!(today().starts_with("20"));
    }
    #[test]
    fn globs() {
        assert!(glob("*/db", "shop/db") && !glob("*/db", "shop/db2") && glob("shop/*", "shop/x") && glob("a*b*c", "aXbYc") && !glob("a*b", "abc"));
    }
    #[test]
    fn refs_and_versions() {
        assert_eq!(split_ref("localhost:5000/a/b:1@sha256:x"), ("localhost:5000/a/b".into(), Some("1".into()), Some("sha256:x".into())));
        assert_eq!(split_ref("localhost:5000/a").1, None);
        assert_eq!(newest("0.21.0", &v(&["0.21.0", "0.21.2", "0.22.1", "0.9.9", "latest", "0.23.0-alpine", "1.0"]), false), Some("0.21.2".into()));
        assert_eq!(newest("0.21.0", &v(&["0.21.2", "0.22.1", "1.0.0"]), true), Some("1.0.0".into()));
        assert_eq!(newest("1.2.3", &v(&["1.9.0", "2.0.0"]), false), Some("1.9.0".into()));
        assert_eq!(newest("v1.2-alpine", &v(&["v1.3-alpine", "v1.4", "1.5-alpine"]), false), Some("v1.3-alpine".into()));
        assert_eq!(recent(&v(&["1.0", "1.10", "1.9", "latest", "2.0-rc"]), 2), ["1.10", "1.9"]);
        assert_eq!(registry("nginx").1, "library/nginx");
        assert_eq!(registry("ghcr.io/a/b").0, "ghcr.io");
        assert_eq!(registry("henrygd/beszel").0, "registry-1.docker.io");
    }
    #[test]
    fn rewrites_only_images() {
        let t = "services:\n  a:\n    image: \"x/y:1\" # c\n    command: image: z\n  b:\n    image: ${V}\n";
        assert_eq!(map_images(t, |_, i| (i == "x/y:1").then(|| "x/y:2".into())), t.replace("x/y:1", "x/y:2"));
        let mut seen = vec![];
        let t = "services:\n  a:\n    image: x:1\n  # c\n  \"b\":\n    image: y:1\nvolumes:\n  v: {}\n";
        map_images(t, |s, i| { seen.push((s.to_string(), i.to_string())); None });
        assert_eq!(seen, [("a".to_string(), "x:1".to_string()), ("b".into(), "y:1".into())]);
    }
}
