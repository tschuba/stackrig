use std::process::{Command, Output};

fn strig(args: &[&str]) -> Output { Command::new(env!("CARGO_BIN_EXE_strig")).args(args).output().unwrap() }
fn out(o: &Output) -> String { String::from_utf8_lossy(&o.stdout).into_owned() }
fn err(o: &Output) -> String { String::from_utf8_lossy(&o.stderr).into_owned() }

const CMDS: [&str; 15] = ["new", "add", "render", "up", "coolify", "proxy", "doctor", "import", "ls", "drift", "deploy", "update", "outdated", "pin", "completions"];

#[test]
fn overview_lists_all_commands() {
    for args in [&["--help"][..], &["-h"], &["help"]] {
        let o = strig(args);
        assert!(o.status.success(), "{args:?}");
        for c in CMDS { assert!(out(&o).contains(c), "{args:?} misses {c}"); }
    }
}

#[test]
fn no_args_and_unknown_command_print_help_to_stderr_with_exit_2() {
    for args in [&[][..], &["bogus"]] {
        let o = strig(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(err(&o).contains("USAGE:"), "{args:?}");
    }
}

#[test]
fn version() {
    for f in ["-V", "--version"] {
        assert_eq!(out(&strig(&[f])).trim(), concat!("strig ", env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn every_command_has_help_in_both_forms() {
    for c in CMDS {
        let (a, b, d) = (strig(&["help", c]), strig(&[c, "--help"]), strig(&[c, "-h"]));
        assert!(a.status.success() && b.status.success() && d.status.success(), "{c}");
        assert!(out(&a).starts_with("strig "), "{c}");
        assert_eq!(out(&a), out(&b), "{c}");
        assert_eq!(out(&a), out(&d), "{c}");
    }
}

#[test]
fn help_for_unknown_command_fails() {
    let o = strig(&["help", "foo"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("unknown command `foo`"));
}

#[test]
fn help_does_not_touch_the_filesystem() {
    // `--help` must win over a dir argument: no stack is rendered, no error about a missing dir
    let o = strig(&["render", "/nonexistent-strig-dir", "--help"]);
    assert!(o.status.success() && out(&o).contains("strig render"), "{}", err(&o));
}

#[test]
fn coolify_namespace_and_moved_commands() {
    assert!(out(&strig(&["coolify", "--help"])).contains("strig coolify <import"));
    assert_eq!(out(&strig(&["help", "coolify", "proxy"])), out(&strig(&["coolify", "proxy", "--help"])));
    for c in ["import", "proxy"] {
        let o = strig(&[c, "x"]);
        assert_eq!(o.status.code(), Some(2), "{c}");
        assert!(err(&o).contains(&format!("moved to `strig coolify {c}`")), "{c}");
    }
    assert!(err(&strig(&["migrate", "x"])).contains("import --secrets"));
    assert!(err(&strig(&["route", "x"])).contains("proxy route"));
    assert_eq!(out(&strig(&["help", "coolify", "proxy", "route"])), out(&strig(&["coolify", "proxy", "route", "--help"])));
    assert!(out(&strig(&["coolify", "proxy", "route", "--help"])).starts_with("strig coolify proxy route"));
    assert_eq!(strig(&["coolify", "bogus"]).status.code(), Some(2));
    for a in [["coolify", "proxy", "down", "--to"], ["coolify", "move", "n", "--from"]] { assert_eq!(strig(&a).status.code(), Some(2), "{a:?}"); }
}

#[test]
fn mv_and_move_are_aliases() {
    assert_eq!(out(&strig(&["help", "mv"])), out(&strig(&["move", "--help"])));
    assert!(out(&strig(&["mv", "--help"])).starts_with("strig mv|move"));
    assert_eq!(strig(&["mv", "x"]).status.code(), Some(2));
}
