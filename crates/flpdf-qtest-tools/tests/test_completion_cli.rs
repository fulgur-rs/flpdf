//! `test_completion`, the port of qpdf's `qpdf/test_completion.cc` pty
//! harness, checked against the output of qpdf 12.4.3's own build.

#![cfg(unix)]

use assert_cmd::Command;
use std::fs;

fn harness() -> Command {
    let mut command = Command::cargo_bin("test_completion").expect("test_completion binary");
    // bash only prints the `$ ` prompt the harness waits for when PS1 says
    // so; its built-in default ends in `#` for root.
    command.env("PS1", "$ ");
    command
}

#[test]
fn invoke_and_init_print_the_shell_command_and_its_setup() {
    harness()
        .args(["--shell", "bash", "--invoke"])
        .assert()
        .success()
        .stdout("bash --noprofile --norc\n");
    harness()
        .args(["--shell", "zsh", "--invoke"])
        .assert()
        .success()
        .stdout("zsh -f\n");
    let bash = harness()
        .args(["--shell", "bash", "--init"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(bash.starts_with(b"COMP_QUERY_ITEMS=0\n"));
    assert!(bash.ends_with(b"source <(qpdf --completion-bash)\nPS1=@TE''ST@\n"));
    let zsh = harness()
        .args(["--shell", "zsh", "--init"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(zsh.starts_with(b"autoload -U compinit && compinit -u\n"));
    assert!(zsh.ends_with(b"source <(qpdf --completion-zsh)\nPS1=@TE''ST@\n"));
}

#[test]
fn bad_arguments_print_usage_and_exit_2() {
    let usage =
        "Usage: test_completion --shell {bash|zsh} { --invoke | --init | --tests x } [--debug]\n \
--invoke -- print the command to start the shell\n \
--init -- print the commands to initialize the shell\n \
--tests test_file -- run tests from the given file\n\
To test manually (or substitute zsh with bash below):\n  \
eval $(test_completion --shell zsh --invoke)\n  \
source <(test_completion --shell zsh --init)\n";
    for (args, first) in [
        (&[][..], "--shell is required"),
        (&["--shell"][..], "--shell requires an argument"),
        (
            &["--shell", "bash", "--tests"][..],
            "--tests requires an argument",
        ),
        (&["--bogus"][..], "unknown argument --bogus"),
        (
            &["--shell", "bash"][..],
            "exactly one of --test-file, --invoke, or --init is required",
        ),
        (
            &["--shell", "bash", "--init", "--invoke"][..],
            "exactly one of --test-file, --invoke, or --init is required",
        ),
    ] {
        harness()
            .args(args)
            .assert()
            .code(2)
            .stdout("")
            .stderr(format!("{first}\n{usage}"));
    }
    harness()
        .args(["--shell", "fish", "--invoke"])
        .assert()
        .code(2)
        .stderr("unknown shell fish\n");
}

#[test]
fn test_file_errors_are_retried_with_longer_timeouts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("missing");
    let missing = missing.to_str().expect("utf-8 path");
    let line = format!("test_completion: ERROR: open {missing}: No such file or directory\n");
    harness()
        .args(["--shell", "bash", "--tests", missing])
        .assert()
        .code(2)
        .stdout("*** retrying with longer timeout ***\n*** retrying with longer timeout ***\n")
        .stderr(line.repeat(3));

    let tests = dir.path().join("tests");
    fs::write(
        &tests,
        "# comment\nname: a\ncmd: x\nend: @\n\n\nname: a\ncmd: y\nend: z\nout:\n w\n\ncmd: q\nend: r\nbogus\n",
    )
    .expect("write tests");
    let tests = tests.to_str().expect("utf-8 path");
    let report = "a: out is required if and only if end starts with @\n\
a is duplicated as a test name\n\
a: out is required if and only if end starts with @\n\
a test case is missing a name\n";
    let syntax = format!("{tests}:15: invalid syntax; see comments in test_completion.cc\n");
    let round = format!("{syntax}{report}");
    harness()
        .args(["--shell", "bash", "--tests", tests])
        .assert()
        .code(2)
        .stdout(format!(
            "{round}*** retrying with longer timeout ***\n{round}*** retrying with longer timeout ***\n{round}"
        ))
        .stderr(format!("test_completion: ERROR: errors parsing {tests}\n").repeat(3));
}

#[cfg(target_os = "linux")]
#[test]
fn bash_completion_runs_through_a_pty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let passing = dir.path().join("passing");
    fs::write(&passing, "name: echo\ncmd: ech\nend: o \n").expect("write tests");
    harness()
        .args([
            "--shell",
            "bash",
            "--tests",
            passing.to_str().expect("utf-8"),
        ])
        .assert()
        .success()
        .stdout("All tests passed.\n");

    let failing = dir.path().join("failing");
    fs::write(&failing, "name: echo\ncmd: ech\nend: @\nout:\n echo\n !o\n").expect("write tests");
    harness()
        .args([
            "--shell",
            "bash",
            "--tests",
            failing.to_str().expect("utf-8"),
            "--debug",
        ])
        .assert()
        .code(2)
        .stdout(predicates::str::contains("-- BEGIN TESTS --\nname: echo\n"))
        .stdout(predicates::str::contains(
            "test echo: echo wanted but not seen\n",
        ))
        .stdout(predicates::str::contains(
            "--- test echo (bash) failed; output: ---\n",
        ))
        .stdout(predicates::str::contains(
            "input is unexpectedly ready after expected output\n",
        ))
        .stderr(predicates::str::contains("available input: |"));
}
