//! clap definitions for the commands already moved off the hand-written parsers.
//! clap's own help is off: `help.rs` owns `--help` / `strig help <cmd>`.
use clap::{Args, Parser, Subcommand, ValueEnum};

fn env_kv(s: &str) -> Result<String, String> {
    let ok = s.split_once('=').is_some_and(|(k, v)| !k.is_empty() && !k.starts_with(|c: char| c.is_ascii_digit()) && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !v.contains(['\n', '\r']));
    if ok { Ok(s.into()) } else { Err("expected KEY=VALUE (name: letters, digits, _; no line breaks)".into()) }
}
fn image(s: &str) -> Result<String, String> {
    if !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c.is_control()) { Ok(s.into()) } else { Err("image must not contain whitespace".into()) }
}

/// Options shared by `new` and `add`.
#[derive(Args)]
pub(crate) struct Common {
    #[arg(long, value_parser = image)] pub image: String,
    #[arg(long)] pub domain: Option<String>,
    #[arg(long, default_value_t = 80, requires = "domain")] pub port: u16,
    #[arg(long = "env", value_parser = env_kv)] pub env: Vec<String>,
    /// Deploy without asking
    #[arg(short, long)] pub yes: bool,
    #[arg(long)] pub dry_run: bool,
}

#[derive(Parser)]
#[command(name = "strig", disable_help_flag = true, disable_help_subcommand = true, disable_version_flag = true)]
pub(crate) struct Cli { #[command(subcommand)] pub cmd: Cmd }

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum DomainOp { Add, Rm }

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum EnvAction { View, Edit }

#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// List homelab stacks
    Ls { stacks: Vec<String>, #[arg(long = "host")] hosts: Vec<String>, #[arg(long, value_delimiter = ',')] show: Option<Vec<String>>, /// Print a JSON array of objects (one per row, every cell filled)
        #[arg(long)] json: bool },
    /// Compare Git with the hosts
    Drift {
        /// Print a JSON array of findings ({host, stack, kind}); `[]` = no drift
        #[arg(long)] json: bool,
    },
    /// View or edit the vault-encrypted .env of a stack
    Env { action: EnvAction, stack: String },
    /// Create a homelab stack
    New { name: String, #[arg(long)] host: String, #[arg(long)] auth: bool, #[command(flatten)] c: Common },
    /// Add a service to a homelab stack
    Add { stack: String, service: String, #[command(flatten)] c: Common },
    /// Add or remove a domain of a stack
    Domain { op: DomainOp, stack: String, domain: String, #[arg(long)] dry_run: bool },
    /// Move a stack to another host
    Mv { stack: String, #[arg(long)] to: String, #[arg(long)] dry_run: bool },
    /// Print the final compose YAML of a stack
    Render { #[arg(required_unless_present = "all")] dir: Option<String>, #[arg(long, value_name = "ROOT", num_args = 0..=1, default_missing_value = ".", conflicts_with = "dir")] all: Option<String> },
    /// Render and start a stack with `docker compose up`
    #[command(trailing_var_arg = true)]
    Up { dir: String, #[arg(allow_hyphen_values = true)] compose_args: Vec<String> },
    /// Check host and stacks for problems
    Doctor {
        #[arg(long)] fix: bool,
        #[arg(long, value_name = "ROOT", num_args = 0..=1, default_missing_value = ".", conflicts_with = "rest")] all: Option<String>,
        /// `[fix] [<dir>]` (a leading `fix` is the old spelling of --fix)
        rest: Vec<String>,
    },
    /// Leave Coolify: import, move, proxy (incl. route)
    #[command(subcommand)]
    Coolify(Coolify),
    /// Bump image tags of a stack (files and git only; deploy with `strig deploy`)
    Update(crate::update::UpdateArgs),
    /// List newer image tags (read-only; exit 3 if there are any)
    Outdated(crate::update::OutdatedArgs),
    /// Pin `latest`/untagged images to a digest
    Pin(crate::update::PinArgs),
    /// Print a shell completion script (bash, zsh, fish, ...)
    Completions { shell: clap_complete::Shell },
    /// Run Ansible for one stack or host; flags after the stack go to ansible-playbook
    #[command(trailing_var_arg = true)]
    Deploy {
        #[arg(long, conflicts_with = "stack")] host: Option<String>,
        stack: Option<String>,
        #[arg(long)] pull: bool,
        #[arg(long)] remove_orphans: bool,
        /// After Ansible, wait up to 120 s until the stack's containers are healthy (needs a stack)
        #[arg(long)] wait: bool,
        #[arg(allow_hyphen_values = true)] ansible: Vec<String>,
    },
}

/// Commands handled here; everything else still goes through the old parsers.
pub(crate) const CMDS: [&str; 16] = ["ls", "drift", "env", "deploy", "new", "add", "domain", "mv", "render", "up", "doctor", "coolify", "update", "outdated", "pin", "completions"];

#[derive(Subcommand)]
pub(crate) enum Coolify {
    /// Copy services/applications from a Coolify host (--secrets: take over their generated secrets)
    Import(ImportArgs),
    /// Move one Coolify service/application here in one go
    Move {
        name: String, target_dir: String,
        #[arg(long = "coolify-host", default_value = "local")] from: String,
        #[arg(long)] stop: bool,
        #[arg(long)] trust: Option<String>,
        #[arg(long)] dry_run: bool,
    },
    /// Start/stop the inner Traefik behind Coolify's Traefik
    #[command(subcommand)]
    Proxy(Proxy),
}

#[derive(Args)]
pub(crate) struct ImportArgs {
    pub host: String,
    pub target_dir: String,
    #[arg(long, value_delimiter = ',')] pub only: Vec<String>,
    /// Second step: take over the generated secrets of already imported services and remove the import lock
    #[arg(long)] pub secrets: bool,
    #[arg(long)] pub dry_run: bool,
}

#[derive(Subcommand)]
pub(crate) enum Proxy {
    Up {
        #[arg(long)] trust: String,
        #[arg(long, default_value_t = 8080)] port: u16,
        #[arg(long = "host", default_value = "local")] to: String,
        #[arg(long)] dry_run: bool,
    },
    Down { #[arg(long = "host", default_value = "local")] to: String },
    /// Make Coolify's Traefik forward a stack's domains to the stack host
    Route {
        dir: String,
        #[arg(long = "coolify-host")] from: Option<String>,
        #[arg(long = "host")] to: Option<String>,
        #[arg(long)] upstream: Option<String>,
        #[arg(long)] dest: Option<String>,
        #[arg(long)] resolver: Option<String>,
        #[arg(long)] dry_run: bool,
    },
}
