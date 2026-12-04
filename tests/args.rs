//! Argument validation of the clap-based commands. All cases are rejected before any homelab repo is read.
use std::process::{Command, Output};

fn strig(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_strig")).args(args).env("STRIG_HOME", "/nonexistent-strig-home").output().unwrap()
}
fn err(o: &Output) -> String { String::from_utf8_lossy(&o.stderr).into_owned() }

/// Every case must be a usage error (exit 2) whose message contains the needle.
fn usage_errors(cases: &[(&[&str], &str)]) {
    for (args, needle) in cases {
        let o = strig(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", err(&o));
        assert!(err(&o).contains(needle), "{args:?}: {}", err(&o));
    }
}

#[test]
fn env_values_must_be_key_value_without_line_breaks() {
    usage_errors(&[
        (&["new", "a", "--host", "h", "--image", "i", "--domain", "a.org", "--env", "NOEQUALS"], "KEY=VALUE"),
        (&["new", "a", "--host", "h", "--image", "i", "--domain", "a.org", "--env", "1BAD=x"], "KEY=VALUE"),
        (&["new", "a", "--host", "h", "--image", "i", "--domain", "a.org", "--env", "A=x\n  privileged: true"], "KEY=VALUE"),
        (&["add", "s", "v", "--image", "i", "--env", "bad key=x"], "KEY=VALUE"),
    ]);
}

#[test]
fn image_must_not_contain_whitespace() {
    usage_errors(&[
        (&["new", "a", "--host", "h", "--image", "a b", "--domain", "a.org"], "whitespace"),
        (&["add", "s", "v", "--image", "x\ny"], "whitespace"),
        (&["add", "s", "v", "--image", ""], "whitespace"),
    ]);
}

#[test]
fn options_without_effect_are_rejected() {
    usage_errors(&[
        (&["add", "s", "v", "--image", "i", "--auth"], "--auth"),
        (&["add", "s", "v", "--image", "i", "--host", "h"], "--host"),
        (&["add", "s", "v", "--image", "i", "--port", "81"], "--domain"),
        (&["drift", "--foo"], "--foo"),
        (&["ls", "--bogus"], "--bogus"),
        (&["domain", "bogus", "s", "d.org"], "possible values"),
        (&["env", "x", "s"], "possible values"),
        (&["mv", "s"], "--to"),
        (&["deploy", "--host", "h", "s"], "cannot be used"),
    ]);
}

#[test]
fn new_needs_a_domain_and_move_is_an_alias_of_mv() {
    let o = strig(&["new", "a", "--host", "h", "--image", "i"]);
    assert!(err(&o).contains("--domain"), "{}", err(&o));
    // runtime error (no repo), not a usage error: the alias was parsed
    let o = strig(&["move", "s", "--to", "h"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
}

#[test]
fn deploy_passes_unknown_flags_to_ansible() {
    // without a repo it fails at the lookup, but clap must accept the trailing flags
    let o = strig(&["deploy", "s", "--check", "--diff"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    let o = strig(&["deploy", "--pull", "s"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
}

#[test]
fn completions_cover_every_command_and_update_options() {
    for sh in ["bash", "zsh", "fish"] {
        let o = strig(&["completions", sh]);
        assert!(o.status.success(), "{sh}: {}", err(&o));
        let t = String::from_utf8_lossy(&o.stdout);
        for w in ["render", "drift", "coolify", "single-branch", "remove-orphans", "trust"] { assert!(t.contains(w), "{sh} misses {w}"); }
    }
    usage_errors(&[(&["completions", "nope"], "possible values")]);
}
