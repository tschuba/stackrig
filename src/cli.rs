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
    Ls { stacks: Vec<String>, #[arg(long = "host")] hosts: Vec<String>, #[arg(long, value_delimiter = ',')] show: Option<Vec<String>> },
    /// Compare Git with the hosts
    Drift,
    /// View or edit the vault-encrypted .env of a stack
    Env { action: EnvAction, stack: String },
    /// Create a homelab stack
    New { name: String, #[arg(long)] host: String, #[arg(long)] auth: bool, #[command(flatten)] c: Common },
    /// Add a service to a homelab stack
    Add { stack: String, service: String, #[command(flatten)] c: Common },
    /// Add or remove a domain of a stack
    Domain { op: DomainOp, stack: String, domain: String, #[arg(long)] dry_run: bool },
    /// Move a stack to another host
    #[command(visible_alias = "move")]
    Mv { stack: String, #[arg(long)] to: String, #[arg(long)] dry_run: bool },
    /// Run Ansible for one stack or host; flags after the stack go to ansible-playbook
    #[command(trailing_var_arg = true)]
    Deploy {
        #[arg(long, conflicts_with = "stack")] host: Option<String>,
        stack: Option<String>,
        #[arg(long)] pull: bool,
        #[arg(long)] remove_orphans: bool,
        #[arg(allow_hyphen_values = true)] ansible: Vec<String>,
    },
}

/// Commands handled here; everything else still goes through the old parsers.
pub(crate) const CMDS: [&str; 9] = ["ls", "drift", "env", "deploy", "new", "add", "domain", "mv", "move"];
