//! Behavioural tests for `scripts/repeat-named-test.sh` and
//! `scripts/flake-loop.sh`, the counted loops that decide whether a listed
//! flaky test reproduces (54.5 D-15, D-16).
//!
//! Every test runs the real script against a stub `cargo` placed first on the
//! child's `PATH`. The stub appends its own argv to `argv.log` and then sources
//! `behavior.sh`, which each test writes to choose the stub's output and exit
//! code. Every fixture lives in its own `TempDir`; `HOME`, `XDG_*`, `TMPDIR` and
//! `PATH` are set on the child `Command`, never in this process.
//!
//! The counting tests pair up as controls: a run that fails every other time
//! must count two named failures, the always-passing stub must count none, and a
//! named pass beside a failing sibling must not count as a reproduction.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use devflow_core::test_support::write_executable;

/// The test name every stub reports as the test under measurement.
const NAMED: &str = "suite::named_test";

/// The libtest pass line for [`NAMED`].
const NAMED_OK_LINE: &str = "test suite::named_test ... ok";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

/// A temp dir holding a stub `cargo`, its behaviour file and its argv log.
struct Stub {
    dir: tempfile::TempDir,
}

impl Stub {
    /// Writes the stub `cargo` and `behavior` as its `behavior.sh`. The
    /// behaviour runs inside the stub with `$d` naming the temp dir and the
    /// stub's own arguments in `"$@"`.
    fn new(behavior: &str) -> Self {
        let dir = tempfile::tempdir().expect("create stub temp dir");
        for sub in [
            "bin",
            "home",
            "xdg-config",
            "xdg-cache",
            "xdg-data",
            "xdg-state",
            "tmp",
        ] {
            fs::create_dir(dir.path().join(sub)).expect("create stub sub dir");
        }
        let stub = Self { dir };
        let cargo = format!(
            "#!/bin/sh\nd='{}'\nprintf '%s\\n' \"$*\" >> \"$d/argv.log\"\n. \"$d/behavior.sh\"\n",
            stub.path().display()
        );
        write_executable(&stub.path().join("bin/cargo"), &cargo);
        fs::write(stub.path().join("behavior.sh"), behavior).expect("write stub behaviour");
        stub
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// Writes an executable test binary stub at `bin/<name>` that logs its argv.
    fn write_binary(&self, name: &str, body: &str) -> PathBuf {
        let binary = self.path().join("bin").join(name);
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}/argv.log'\n{body}\n",
            self.path().display()
        );
        write_executable(&binary, &script);
        binary
    }

    fn argv_log(&self) -> String {
        fs::read_to_string(self.path().join("argv.log")).unwrap_or_default()
    }

    /// A `Command` for `script` with the stub first on `PATH` and every home
    /// and temp variable pointed into the temp dir.
    fn command(&self, script: &str) -> Command {
        let root = self.path();
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let mut path = std::ffi::OsString::from(root.join("bin"));
        path.push(":");
        path.push(inherited);
        let mut command = Command::new(repo_root().join(script));
        command
            .env_clear()
            .env("PATH", path)
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("xdg-config"))
            .env("XDG_CACHE_HOME", root.join("xdg-cache"))
            .env("XDG_DATA_HOME", root.join("xdg-data"))
            .env("XDG_STATE_HOME", root.join("xdg-state"))
            .env("TMPDIR", root.join("tmp"))
            .env("LC_ALL", "C")
            .current_dir(root);
        command
    }

    fn repeat(&self, args: &[&str], keep_dir: Option<&Path>) -> Output {
        let mut command = self.command("scripts/repeat-named-test.sh");
        command.args(args);
        if let Some(keep) = keep_dir {
            command.env("REPEAT_KEEP_DIR", keep);
        }
        command
            .output()
            .expect("spawn scripts/repeat-named-test.sh")
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn describe(out: &Output) -> String {
    format!(
        "status {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        out.status.code(),
        stdout(out),
        stderr(out)
    )
}

/// A nextest status line for `name` with the given first field.
fn nextest_line(status: &str, name: &str) -> String {
    format!("        {status} [   0.004s] stub::bin {name}")
}

#[test]
fn repeat_counts_a_run_that_fails_every_other_time_and_keeps_its_log() {
    let behavior = format!(
        "n=$(cat \"$d/calls\" 2>/dev/null || echo 0)\nn=$((n + 1))\necho \"$n\" > \"$d/calls\"\n\
         if [ $((n % 2)) -eq 1 ]; then echo '{}' >&2; exit 0; fi\necho '{}' >&2\nexit 100\n",
        nextest_line("PASS", NAMED),
        nextest_line("FAIL", NAMED)
    );
    let stub = Stub::new(&behavior);
    let keep = stub.path().join("keep");
    fs::create_dir(&keep).expect("create keep dir");
    let out = stub.repeat(&["nextest", "-p stub", NAMED, "4"], Some(&keep));
    let text = stdout(&out);
    assert!(text.contains("passed 2 of 4"), "{}", describe(&out));
    assert!(text.contains("named failures 2;"), "{}", describe(&out));
    assert_eq!(out.status.code(), Some(1), "{}", describe(&out));
    let kept = fs::read_dir(&keep).expect("read keep dir").count();
    assert_eq!(kept, 2, "two failing logs kept\n{}", describe(&out));
}

#[test]
fn repeat_counts_every_run_of_a_test_that_always_passes() {
    let behavior = format!("echo '{}' >&2\nexit 0\n", nextest_line("PASS", NAMED));
    let stub = Stub::new(&behavior);
    let out = stub.repeat(&["nextest", "-p stub", NAMED, "4"], None);
    let text = stdout(&out);
    assert!(text.contains("passed 4 of 4"), "{}", describe(&out));
    assert!(
        text.contains("named failures 0; sibling failures 0; runner errors 0"),
        "{}",
        describe(&out)
    );
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    for run in 1..=4 {
        let prefix = format!("run {run}: ");
        let line = text
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap_or_else(|| panic!("no `{prefix}` line\n{}", describe(&out)));
        assert!(line.ends_with(" ms pass"), "run line `{line}`");
    }
}

#[test]
fn repeat_does_not_count_a_sibling_failure_against_the_named_test() {
    let behavior = format!(
        "echo '{}' >&2\necho '{}' >&2\nexit 100\n",
        nextest_line("PASS", NAMED),
        nextest_line("FAIL", "suite::sibling_test")
    );
    let stub = Stub::new(&behavior);
    let out = stub.repeat(&["nextest", "-p stub", NAMED, "1"], None);
    let text = stdout(&out);
    assert!(text.contains("passed 1 of 1"), "{}", describe(&out));
    assert!(
        text.contains("named failures 0; sibling failures 1;"),
        "{}",
        describe(&out)
    );
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let argv = stub.argv_log();
    let run_call = argv
        .lines()
        .find(|line| line.starts_with("nextest run"))
        .unwrap_or_else(|| panic!("no nextest run call in argv.log:\n{argv}"));
    assert!(
        run_call
            .split_whitespace()
            .any(|arg| arg == "--no-fail-fast"),
        "nextest run call without --no-fail-fast: `{run_call}`"
    );
}

#[test]
fn repeat_counts_a_renamed_test_as_a_runner_error() {
    let behavior = format!(
        "echo '{}' >&2\nexit 0\n",
        nextest_line("PASS", "suite::renamed_test")
    );
    let stub = Stub::new(&behavior);
    let out = stub.repeat(&["nextest", "-p stub", NAMED, "2"], None);
    let text = stdout(&out);
    assert!(text.contains("passed 0 of 2"), "{}", describe(&out));
    assert!(text.contains("runner errors 2"), "{}", describe(&out));
    assert!(
        stderr(&out).contains("matched 0 times"),
        "{}",
        describe(&out)
    );
    assert_eq!(out.status.code(), Some(1), "{}", describe(&out));
}

#[test]
fn repeat_direct_mode_counts_the_one_libtest_ok_line() {
    let once = Stub::new("exit 99\n");
    let binary = once.write_binary("once", &format!("echo '{NAMED_OK_LINE}'"));
    let binary = binary.to_str().expect("utf-8 binary path");
    let out = once.repeat(&["direct", binary, NAMED, "1"], None);
    assert!(stdout(&out).contains("passed 1 of 1"), "{}", describe(&out));
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    assert!(
        once.argv_log()
            .lines()
            .any(|line| line == format!("--exact {NAMED}")),
        "binary not run as `--exact NAME`: {}",
        once.argv_log()
    );

    let twice = Stub::new("exit 99\n");
    let binary = twice.write_binary(
        "twice",
        &format!("echo '{NAMED_OK_LINE}'\necho '{NAMED_OK_LINE}'"),
    );
    let binary = binary.to_str().expect("utf-8 binary path");
    let out = twice.repeat(&["direct", binary, NAMED, "1"], None);
    assert!(stdout(&out).contains("passed 0 of 1"), "{}", describe(&out));
    assert!(
        stdout(&out).contains("runner errors 1"),
        "{}",
        describe(&out)
    );
    assert_eq!(out.status.code(), Some(1), "{}", describe(&out));
}
