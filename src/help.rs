
pub(crate) const HELP: &str = "strig - run Coolify compose stacks without Coolify (Traefik labels, generated secrets, import)

USAGE:
    strig <command> [args]
    strig               In a terminal: interactive dashboard (stacks, drift, doctor, outdated; Tab, /, r, q)

LOCAL STACKS (a directory with a compose file):
    render      Print the final compose YAML of a stack (writes .env.generated)
    up          Render and start a stack with `docker compose up`
    doctor      Check host and stacks for problems
    coolify     Leave Coolify: import, move, proxy (`strig help coolify`)

HOMELAB (Git repo + Ansible; run in the repo or set STRIG_HOME):
    ls          List stacks: host, state, service, image, tag, domains, auth (--show for columns)
    drift       Compare Git with the hosts (missing, extra, differs)
    outdated    List newer image tags (read-only, exit 3 if any)
    update      Bump image tags of a stack (files and git; deploy with `strig deploy`)
    pin         Pin `latest`/untagged images to a digest
    new         Create a stack (compose.yml, meta.yml, vault .env, host_vars)
    add         Add a service to a stack
    env         View or edit the vault-encrypted .env of a stack
    mv          Move a stack to another host (host_vars entry)
    domain      Add or remove a domain of a stack (meta.yml + Traefik rule)
    deploy      Run Ansible for one stack or host

    completions Print a shell completion script: `strig completions bash|zsh|fish|elvish|powershell`
    help        Show help for a command: `strig help <command>`

OPTIONS:
    -h, --help       Show help (also per command: `strig <command> --help`)
    -V, --version    Show version

A stack is a directory with a compose file; its name (lowercase) is the compose project name.";

pub(crate) fn help_for(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "coolify" => "strig coolify <import|move|proxy> ...

    import    Copy services/applications from a Coolify host (`--secrets`: take over their generated secrets)
    move      Move one Coolify service/application here in one go (data, up, route)
    proxy     Start/stop the inner Traefik behind Coolify's Traefik; `proxy route` points Coolify's Traefik at a stack

Details: `strig help coolify <command>` or `strig coolify <command> --help`.",
        "render" => "strig render <dir> | strig render --all [<root>]

Renders the compose file of <dir>: fills SERVICE_URL/FQDN/PASSWORD/... variables, adds Traefik
labels, the project name and the external network `proxy`. The YAML goes to stdout.
While an inner Traefik exists (`strig help proxy`) the labels are plain `http` only (no tls/certresolver/redirect).
Side effect: creates/extends <dir>/.env.generated (mode 600); existing values are never changed.

    --all [<root>] Render every stack dir below <root> (default: current directory); prints OK/ERROR per stack, exit 1 on any error

Refused if <dir>/.lock exists (its content is the reason).",
        "up" => "strig up <dir> [compose up args]

Renders <dir> into docker-compose.generated.yml and runs `docker compose up -d` with
--env-file .env (if present) and .env.generated.
Extra arguments replace the default `-d` and are passed to `docker compose up`.
Refused if <dir>/.lock exists.",
        "proxy" => "strig coolify proxy up --trust <ip> [--port 8080] [--host <host>] [--dry-run]
strig coolify proxy down [--host <host>]

up    Creates network `proxy` if missing and starts the inner Traefik `stackrig-proxy` (label stackrig.proxy=true)
      that routes the stacks by their labels on plain http, published on --port (default 8080). Run it again to update it.
down  Removes the container.

    --trust <ip>  Address Coolify's Traefik connects from (seen by the inner one); only it may set X-Forwarded-*. Required.
    --host <host> Stack host (user@host over ssh, or `local`, default). Needs docker there.
    --dry-run     Print the compose file only

While a container with that label exists (running or not), `render`/`up` emit plain http labels (no TLS, no redirect)
because Coolify's Traefik terminates TLS. STRIG_BEHIND_PROXY=1|0 forces the mode. Then: `strig coolify proxy route`.",
        "route" => "strig coolify proxy route <dir> [--coolify-host <host>] [--host <host>] [--upstream <url>] [--dest <path>] [--resolver <name>] [--dry-run]

Makes Coolify's Traefik forward the domains of the stack in <dir> to a stack host, by writing
<dest>/stackrig-<stack>.yaml (one file per stack, entryPoint https, certResolver letsencrypt) on the Coolify host.
Coolify's Traefik reloads it by itself. Use together with STRIG_BEHIND_PROXY=1 and an inner Traefik (see README).

    <dir>        Stack directory here (compose file; the domains come from its SERVICE_URL/FQDN)
    --coolify-host <h>  Coolify host (user@host over ssh, or `local`, default): the file is written THERE (`sudo -n tee`);
                 the directory is read from the coolify-proxy container
    --host <h>   Stack host (default `local`): the inner Traefik is the container with label stackrig.proxy=true,
                 its published port and this host's address (Linux `ip`) become the upstream
    --upstream   Use this URL (e.g. http://192.168.178.50:8080) instead of looking it up on --host
    --dest       Use this directory on --coolify-host instead of the one coolify-proxy reads
    --resolver   certResolver name (default letsencrypt)
    --dry-run    Print the config, write nothing

Refused if <dir>/.lock exists. Writes .env.generated like `render`.",
        "doctor" => "strig doctor [--fix] [<dir> | --all [<root>]]

Checks: Docker and Compose reachable, network `proxy`. With a dir: renders a temp copy and reports
locks, render errors, variables without a value, secrets `up` would newly generate, and .env* readable by others.

    --fix        Create network `proxy`, set .env/.env.generated to mode 600
    <dir>        Check one stack
    --all [<root>] Check every stack dir below <root> (default: current directory)

Exit code 1 if errors remain (warnings do not count).",
        "import" => "strig coolify import [--secrets] <host|local> <target-dir> [--only a,b] [--dry-run]

    import            Writes per Coolify service/application docker-compose.yml (domains filled in) and the
                      user's .env into <target-dir>/<name>/. Never overwrites. Sets .lock so render/up refuse
                      the stack until `import --secrets` ran.
    import --secrets  Second step: takes over the generated SERVICE_* secrets into .env.generated and removes the import
                      lock (only the one `import` wrote).

    <host>      user@host over ssh (needs `sudo -n` for docker and /data/coolify), or `local` to run on the Coolify machine
    --only a,b  Only these Coolify services/applications (default: all); unknown names are an error
    --dry-run   Run the real code on a throw-away copy; nothing below <target-dir> changes

Exit code 1 on errors (and for --secrets when stacks need attention).",
        "coolify-move" => "strig coolify move <name> <target-dir> [--coolify-host <host|local>] [--stop] [--trust <ip>] [--dry-run]

Runs on the stack host (here). Steps: stop the Coolify containers (--stop), start the inner Traefik if missing (--trust),
import into <target-dir>/<name> (+ --secrets for services), copy named volumes into <stack>_<volume>, `up`, `route` into Coolify's Traefik.

    --coolify-host <h>  Coolify host (user@host, or `local` = Coolify runs on this machine, default). Needed if Coolify is elsewhere.
    --stop        Stop the running Coolify containers; without it a still-running service/application aborts the move
    --trust <ip>  Needed only if no inner Traefik exists yet (see `strig help proxy`)
    --dry-run     Print the plan, change nothing (still reads from the Coolify host)

Needs on the Coolify host (if remote): key-based ssh (BatchMode) and `sudo -n` for docker and /data/coolify.
Volumes are copied with `alpine` (docker run), so both hosts need docker and that image.

Coolify's containers stay stopped (not removed): to roll back, `docker compose down` here, delete
stackrig-<stack>.yaml in Coolify's Traefik dir, `docker start` the containers. Afterwards disable the app in Coolify,
or a redeploy there starts it again. Services: volumes are expected as `<uuid>_<key>`.",
        "ls" => "strig ls [<stack>...] [--host <host>...] [--show <columns>] [--json]

Read-only. Run in the homelab repo (or set STRIG_HOME). Git is the target state: host_vars/<host>/stacks.yml,
stacks/<name>/{compose.yml,meta.yml}, inventory.yml (ssh target = ansible_user@ansible_host, key-based).

Lists per stack: host, running/all containers, services (name, image, tag), domains (one line per service/domain, the other columns only on the first).

    <stack>...     Only these stacks (several allowed)
    --host <host>  Only stacks on this host, repeatable (other hosts are not contacted)
    --show <cols>  Comma list of columns, in this order: stack, host, state, service, image, tag, domains, auth (default: all).
                   `auth` is yes/no per domain (meta.yml `auth` / `auth_domains`).
                   With --show, rows are sorted by these columns in this order (empty last); by default stacks by name, services in compose order. Only `state` needs SSH; without it no host is contacted.
                   E.g. `--show domains,stack,host,auth` lists all domains.

    --json         Print a JSON array of objects (keys = the shown columns, one object per row, every cell filled, same order and
                   filters). Empty cells are empty strings; `state` is `?` if the host is unreachable.

Stacks are OR-ed, hosts are OR-ed, both together AND-ed. Any unknown stack/host (or a stack not on the given
hosts) is an error: exit 1, nothing printed. Hosts that are not reachable over SSH are skipped with a warning.",
        "drift" => "strig drift [--json]

Read-only. Run in the homelab repo (or set STRIG_HOME). Git is the target state: host_vars/<host>/stacks.yml,
stacks/<name>/compose.yml, inventory.yml (ssh target = ansible_user@ansible_host, key-based).

Compares Git with what runs on each host; prints one line per finding, or `no drift`:
    missing   stack is in Git but has no containers on the host
    extra     stack is running on the host but not in Git
    differs   ~/homelab/stacks/<n>/compose.yml on the host is missing or != compose.yml in Git (only compose.yml is compared)

--json prints an array of {host, stack, kind} (kind: missing|differs|extra; `[]` = no drift).
Exit 1 on findings. Hosts that are not reachable over SSH are skipped with a warning.",
        "update" => "strig update [select] [git] [-i] [--major] <stack> | --all      (exactly one stack or --all)

Bumps fixed tags in compose.yml to the newest one (same format: prefix, suffix, number of parts).
    -i, --interactive  Per image `Y` apply, `n` keep, a tag to use that version instead (checked in the registry),
                       `q` abort (nothing written). Images without a newer tag can be changed by typing a tag, too.
                       Prompts go to stderr.
    --major            Also take major jumps. Default: stay in the same major (for 0.x the first non-zero part counts: 0.21.x stays 0.21.x);
                       a higher one is only shown as `(major available: ...)`.

SELECT
    --include <pattern>  Only matching services (repeatable; `--include=<pattern>` works too). <pattern> is `service` or `stack/service`;
                       `*` matches any text, quote it (`'db*'`). A pattern without `*` that matches nothing is an error. Works with --all.
    --exclude <pattern>  Skip matching services (repeatable, wins over --include). Only matching images are edited and checked.

GIT
    --dry-run          Only show what would change (`would change <file>`, `- old` / `+ new`); writes and commits nothing.
    --commit           Commit the written files (one commit per stack, `chore(<stack>): update images`) on the current branch. No branch
                       check (use a pre-commit hook for that); a failing commit stops the run, the files stay written.
                       Aborts a stack whose compose/.env files have uncommitted changes (exit 1).
    --branch[=<name>]  Commit on a new branch, started from the repo's default branch (must be checked out and not behind origin;
                       an existing branch aborts). One branch per run: `strig/update-<stack>-<YYYYMMDD>`, with --all
                       `strig/update-<YYYYMMDD>` (one commit per stack). Stays on it afterwards. Implies --commit.
    --push             Push the current branch. Implies --commit. Skipped stacks do not stop the others.
    --pr               Open a PR against the default branch via `gh pr create`. Implies --branch and --push. Skipped stacks are listed in the PR.

DETAILS
    Never deploys: run `strig deploy <stack> --wait` afterwards (on the merged state). Exit 1 on errors; usage errors exit 2.
    Images with `${VAR}` are listed as `skipped (variable)` and never changed; a downgrade (typed tag older than current) is not reported.
    To only look: `strig outdated`. To pin digests: `strig pin`.

Registry access: `crane` if installed, else curl (+ `docker buildx imagetools` for digests). Run in the homelab repo or set STRIG_HOME.",
        "outdated" => "strig outdated [--full] [--deployed] [--json] [--major] [--include <p>] [--exclude <p>] <stack> | --all

Read-only: shows newer tags (and the registry digest of `latest`); writes nothing. Exit 3 if updates are available, 0 if none, 1 on errors.
Registry answers are cached for 10 minutes in ~/.cache/strig/registry.json (STRIG_CACHE_TTL=<seconds>, 0 turns it off; STRIG_CACHE_REFRESH=1 ignores it once, still writing); errors are never cached.
For private registries and Docker Hub limits, `docker login` credentials from ~/.docker/config.json are used.
By default only services with an update are listed; `latest` and major-only services are counted in the summary line.
    --full             List every service.
    --deployed         Compare `latest`/pinned digests with the digest pulled on the host (ssh, docker image inspect);
                       a different digest counts as an update.
    --major            Also take major jumps (see `strig help update`).
    --json             Print a JSON array of {stack, service, image, kind, note} (kind: update|latest|major|current) instead of the table.
    --include/--exclude  Select services, as for `strig update`.

Registry access: `crane` if installed, else curl (+ `docker buildx imagetools` for digests). Run in the homelab repo or set STRIG_HOME.",
        "pin" => "strig pin [--include <p>] [--exclude <p>] [--commit|--branch[=<name>]] [--push] [--pr] <stack> | --all

Rewrites `latest`/untagged images to repo:<tag>@sha256:<digest> (tag found by digest among the 20 newest plain version tags;
else repo:latest@sha256:...). Edits compose.yml only (and commits with `chore(<stack>): pin image digests` if asked); never deploys.
Select and git options work as for `strig update` (`strig help update`).",
        "domain" => "strig domain add|rm <stack> <domain|sub> [--dry-run]

Adds/removes a domain in stacks/<stack>/meta.yml and in the Traefik Host(...) rule of the compose file.
A bare `sub` is completed with the parent of the stack's first domain. Refuses domains used by another stack
and rules it cannot edit safely (&&, PathPrefix, several Host rules). Warns if DNS has no record. Deploy afterwards.",
        "mv" => "strig mv <stack> --to <host> [--dry-run]

Moves the entry of <stack> from its host's host_vars/<host>/stacks.yml to the one of <host> (line-wise, comments stay).
Nothing else changes: volumes/data stay on the old host (copy them by hand), and the old host keeps its containers.
Afterwards: `strig deploy <stack>` (new host), then stop the stack on the old host and move its data.
Refuses unknown stacks/hosts and a stack that is already on <host>.",
        "new" => "strig new <name> --host <host> --image <image> --domain <domain> [--port 80] [--auth] [--env K=V]... [--yes] [--dry-run]

Creates stacks/<name>/ (compose.yml with Traefik labels in the format of the existing stacks, meta.yml, ansible-vault encrypted .env),
and appends the stack to host_vars/<host>/stacks.yml. SERVICE_PASSWORD_*/USER_*/BASE64_* ... used in the compose text are generated into
.env, SERVICE_FQDN_*/URL_* are set from --domain; existing values are never overwritten. Needs ansible-vault and .vault-pass.
Asks before `strig deploy <name>` (--yes: deploy without asking). Refuses existing stacks and domains used elsewhere.",
        "env" => "strig env <view|edit> <stack>

Runs `ansible-vault view|edit` on stacks/<stack>/.env in the homelab repo (or STRIG_HOME). `edit` re-encrypts on save. Needs ansible-vault and .vault-pass.",
        "add" => "strig add <stack> <service> --image <image> [--domain <domain> [--port 80]] [--env K=V]... [--yes] [--dry-run]

Appends a service to stacks/<stack>/compose.yml (with --domain: Traefik labels, `proxy` network, domain in meta.yml).
Magic variables (SERVICE_PASSWORD_* ...) in the new service are added to the encrypted .env; existing values are never overwritten.
Asks before `strig deploy <stack>` (--yes: deploy without asking).",
        "completions" => "strig completions <bash|zsh|fish|elvish|powershell>

Prints the completion script to stdout. E.g. `strig completions zsh > ~/.zfunc/_strig`, or `source <(strig completions bash)`.",
        "deploy" => "strig deploy <stack> | --host <host> [--pull] [--remove-orphans] [--wait] [ansible-playbook flags]

Runs `ansible-playbook site.yml --limit <host> [-e only=<stack>]` in the homelab repo (or STRIG_HOME).
The host comes from host_vars. Extra flags go to Ansible, e.g. `strig deploy beszel --check --diff`.
--pull    Always pull images (`-e pull_always=true`), so a newer `latest` is fetched. Pinned digests stay: use `strig update`.
--remove-orphans  Remove containers no longer in the compose file (`-e remove_orphans=true`); the playbook must honor it.
--wait    After Ansible succeeds, wait up to 120 s until all containers of the stack are healthy (Docker healthcheck, else running without
         restarts; one-shot containers that exited 0 are fine). Exit 1 if not. Needs a stack, not --host.",
        _ => return None,
    })
}

/// Handles `help`, `-h/--help`, `-V/--version`; returns the exit code if one applied.
pub(crate) fn help_main(a: &[String]) -> Option<i32> {
    let cmd = a.get(1).map(String::as_str);
    let ask = |t: Option<&str>| match t.and_then(help_for) { Some(h) => { println!("{h}"); 0 } None => { println!("{HELP}"); 0 } };
    match cmd {
        None => { eprintln!("{HELP}"); Some(2) }
        Some("-V" | "--version") => { println!("strig {}", env!("CARGO_PKG_VERSION")); Some(0) }
        Some("-h" | "--help") => Some(ask(None)),
        Some("help") => match a.get(2).map(String::as_str) {
            Some(t) if help_for(t).is_none() => { eprintln!("error: unknown command `{t}`\n\n{HELP}"); Some(2) }
            t => Some(ask(t)),
        },
        Some(c) if a[2..].iter().any(|x| x == "-h" || x == "--help") && help_for(c).is_some() => Some(ask(Some(c))),
        _ => None,
    }
}
