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

/// The stub `cargo`'s preamble: it records its pid in `pids`, sets `load=1`
/// for a load call (`CARGO_TARGET_DIR` equal to `FLAKE_LOAD_TARGET_DIR`) and
/// logs that call's argv to `load-argv.log`, and logs every other call's argv
/// to `argv.log`.
const STUB_PREAMBLE: &str = r#"echo "$$" >> "$d/pids"
if [ -n "${FLAKE_LOAD_TARGET_DIR:-}" ] && [ "${CARGO_TARGET_DIR:-}" = "$FLAKE_LOAD_TARGET_DIR" ]; then
    load=1
    printf '%s\n' "$*" >> "$d/load-argv.log"
else
    load=0
    printf '%s\n' "$*" >> "$d/argv.log"
fi
"#;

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
            "#!/bin/sh\nd='{}'\n{STUB_PREAMBLE}. \"$d/behavior.sh\"\n",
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

// ## flake-loop.sh

/// A stub behaviour for `flake-loop.sh`: `load` runs for a load call's
/// `nextest run`, `prebuild` for the loop target's `--no-run` prebuild and
/// `run` for a counted `nextest run`. A load prebuild succeeds at once.
fn loop_behavior(load: &str, prebuild: &str, run: &str) -> String {
    format!(
        "if [ \"$load\" = 1 ]; then\n    case \" $* \" in *' --no-run '*) exit 0 ;; esac\n    {load}\nfi\n\
         case \" $* \" in *' --no-run '*) {prebuild} ;; esac\n{run}\n"
    )
}

/// The counted run's output for a named pass.
fn named_pass_run() -> String {
    format!("echo '{}' >&2\nexit 0", nextest_line("PASS", NAMED))
}

/// A load that stays up: each iteration is longer than the 5 s broken-load
/// threshold.
const LONG_LOAD: &str = "sleep 30; exit 0";

/// Kills the loop's recorded process groups if the test panics, so a failed
/// assertion leaves nothing behind. It kills by recorded pid only.
struct RunDirGuard {
    run_dir: PathBuf,
}

impl Drop for RunDirGuard {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        for label in ["setup", "load", "loop"] {
            if let Some(pid) = recorded_pid(&self.run_dir, label) {
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{pid}")])
                    .output();
            }
        }
    }
}

fn recorded_pid(run_dir: &Path, label: &str) -> Option<u32> {
    fs::read_to_string(run_dir.join(format!("{label}.pid")))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Every non-zombie process whose process group or session is `leader`, as
/// `pid state comm`. Zombies are ignored: a container PID 1 may never reap them.
fn live_members(leader: u32) -> Vec<String> {
    let mut members = Vec::new();
    for entry in fs::read_dir("/proc").expect("read /proc").flatten() {
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some((head, rest)) = stat.rsplit_once(") ") else {
            continue;
        };
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let (state, pgrp, session) = (fields[0], fields[2], fields[3]);
        let leader = leader.to_string();
        if state != "Z" && (pgrp == leader || session == leader) {
            members.push(format!(
                "{} {state} {}",
                entry.file_name().to_string_lossy(),
                head.split_once(" (").map_or(head, |(_, comm)| comm)
            ));
        }
    }
    members
}

/// Every stub pid recorded in `pids` that is still alive and not a zombie.
fn live_stub_pids(stub: &Stub) -> Vec<String> {
    let pids = fs::read_to_string(stub.path().join("pids")).unwrap_or_default();
    pids.lines()
        .filter(|pid| {
            fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| {
                    stat.rsplit_once(") ")
                        .map(|(_, rest)| !rest.starts_with('Z'))
                })
                .unwrap_or(false)
        })
        .map(str::to_owned)
        .collect()
}

/// Asserts that no recorded group and no stub process is left alive.
fn assert_nothing_left(stub: &Stub, run_dir: &Path, labels: &[&str]) {
    for label in labels {
        let pid = recorded_pid(run_dir, label)
            .unwrap_or_else(|| panic!("no {label}.pid in {}", run_dir.display()));
        let members = live_members(pid);
        assert!(
            members.is_empty(),
            "{label} group {pid} has live members: {members:?}"
        );
    }
    let stubs = live_stub_pids(stub);
    assert!(stubs.is_empty(), "stub processes still alive: {stubs:?}");
}

/// Runs `flake-loop.sh` with `args` after the load package `stub`, with a
/// scratch dir, a run dir and a load target dir inside the stub's temp dir.
fn flake_loop(stub: &Stub, max_seconds: &str, args: &[&str]) -> (Output, PathBuf, RunDirGuard) {
    let scratch = stub.path().join("scratch");
    fs::create_dir_all(&scratch).expect("create scratch");
    let run_dir = scratch.join("run");
    let guard = RunDirGuard {
        run_dir: run_dir.clone(),
    };
    let out = stub
        .command("scripts/flake-loop.sh")
        .arg("stub")
        .args(args)
        .env("FLAKE_SCRATCH", &scratch)
        .env("FLAKE_MAX_SECONDS", max_seconds)
        .env("FLAKE_RUN_DIR", &run_dir)
        .env("FLAKE_LOAD_TARGET_DIR", scratch.join("load-target"))
        .env("DEVFLOW_CI_CPUS", "all")
        .output()
        .expect("spawn scripts/flake-loop.sh");
    (out, run_dir, guard)
}

fn result_file(run_dir: &Path) -> String {
    fs::read_to_string(run_dir.join("result"))
        .unwrap_or_else(|err| panic!("read {}/result: {err}", run_dir.display()))
}

#[test]
fn flake_loop_stops_its_load_process_group_when_the_loop_ends() {
    let stub = Stub::new(&loop_behavior(LONG_LOAD, "exit 0", &named_pass_run()));
    let (out, run_dir, _guard) = flake_loop(&stub, "60", &["nextest", "-p stub", NAMED, "2"]);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    assert_eq!(
        result_file(&run_dir).trim(),
        "passed 2 of 2; named failures 0; sibling failures 0; runner errors 0"
    );
    assert_nothing_left(&stub, &run_dir, &["load", "loop"]);
}

#[test]
fn flake_loop_fails_when_its_load_dies_before_the_loop_ends() {
    let run = format!("sleep 2\n{}", named_pass_run());
    let stub = Stub::new(&loop_behavior("exit 0", "exit 0", &run));
    let (out, run_dir, _guard) = flake_loop(&stub, "60", &["nextest", "-p stub", NAMED, "1"]);
    assert_ne!(out.status.code(), Some(0), "{}", describe(&out));
    assert!(stderr(&out).contains("load.log"), "{}", describe(&out));
    assert!(
        result_file(&run_dir).starts_with("harness failure "),
        "{}",
        describe(&out)
    );
}

#[test]
fn flake_loop_refuses_to_run_without_a_scratch_directory() {
    let stub = Stub::new(&loop_behavior(LONG_LOAD, "exit 0", &named_pass_run()));
    let args = ["stub", "nextest", "-p stub", NAMED, "1"];
    let unset = stub
        .command("scripts/flake-loop.sh")
        .args(args)
        .env("FLAKE_MAX_SECONDS", "60")
        .output()
        .expect("spawn scripts/flake-loop.sh");
    assert_eq!(unset.status.code(), Some(2), "{}", describe(&unset));
    assert!(
        stderr(&unset).contains("FLAKE_SCRATCH"),
        "{}",
        describe(&unset)
    );
    let relative = stub
        .command("scripts/flake-loop.sh")
        .args(args)
        .env("FLAKE_SCRATCH", "tmp")
        .env("FLAKE_MAX_SECONDS", "60")
        .output()
        .expect("spawn scripts/flake-loop.sh");
    assert_eq!(relative.status.code(), Some(2), "{}", describe(&relative));
    assert!(
        stderr(&relative).contains("FLAKE_SCRATCH"),
        "{}",
        describe(&relative)
    );
    assert!(stub.argv_log().is_empty(), "cargo ran: {}", stub.argv_log());
}

#[test]
fn flake_loop_refuses_to_run_without_a_wall_time_cap() {
    let stub = Stub::new(&loop_behavior(LONG_LOAD, "exit 0", &named_pass_run()));
    let scratch = stub.path().join("tmp");
    for cap in [None, Some("0"), Some("ten")] {
        let mut command = stub.command("scripts/flake-loop.sh");
        command
            .args(["stub", "nextest", "-p stub", NAMED, "1"])
            .env("FLAKE_SCRATCH", &scratch);
        if let Some(cap) = cap {
            command.env("FLAKE_MAX_SECONDS", cap);
        }
        let out = command.output().expect("spawn scripts/flake-loop.sh");
        assert_eq!(
            out.status.code(),
            Some(2),
            "cap {cap:?}: {}",
            describe(&out)
        );
        assert!(
            stderr(&out).contains("FLAKE_MAX_SECONDS"),
            "cap {cap:?}: {}",
            describe(&out)
        );
    }
    assert!(stub.argv_log().is_empty(), "cargo ran: {}", stub.argv_log());
}

#[test]
fn flake_loop_stops_at_its_wall_time_cap_and_leaves_no_process() {
    let run = format!("sleep 30\n{}", named_pass_run());
    let stub = Stub::new(&loop_behavior(LONG_LOAD, "exit 0", &run));
    let started = std::time::Instant::now();
    let (out, run_dir, _guard) = flake_loop(&stub, "3", &["nextest", "-p stub", NAMED, "5"]);
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(4), "{}", describe(&out));
    assert!(took.as_secs() < 20, "took {took:?}\n{}", describe(&out));
    assert!(
        format!("{}{}", stdout(&out), stderr(&out))
            .contains("wall-time cap of 3 s reached after 0 of 5 runs"),
        "{}",
        describe(&out)
    );
    assert!(
        result_file(&run_dir).starts_with("capped after 0 of 5; "),
        "{}",
        describe(&out)
    );
    assert_nothing_left(&stub, &run_dir, &["load", "loop"]);
}

#[test]
fn flake_loop_counts_its_setup_against_the_wall_time_cap() {
    let stub = Stub::new(&loop_behavior(
        LONG_LOAD,
        "sleep 60; exit 0",
        &named_pass_run(),
    ));
    let started = std::time::Instant::now();
    let (out, run_dir, _guard) = flake_loop(&stub, "3", &["nextest", "-p stub", NAMED, "5"]);
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(4), "{}", describe(&out));
    assert!(took.as_secs() < 20, "took {took:?}\n{}", describe(&out));
    assert!(
        format!("{}{}", stdout(&out), stderr(&out))
            .contains("wall-time cap of 3 s reached during setup"),
        "{}",
        describe(&out)
    );
    assert_eq!(result_file(&run_dir).trim(), "capped during setup");
    assert_nothing_left(&stub, &run_dir, &["setup"]);
}

#[test]
fn flake_loop_prebuilds_with_the_target_and_runs_with_the_runner_args() {
    let stub = Stub::new(&loop_behavior(LONG_LOAD, "exit 0", &named_pass_run()));
    let (out, _run_dir, _guard) = flake_loop(
        &stub,
        "60",
        &["nextest", "-p stub", NAMED, "2", "-", "--test-threads 16"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let argv = stub.argv_log();
    let prebuild: Vec<&str> = argv.lines().filter(|l| l.contains("--no-run")).collect();
    assert_eq!(prebuild, ["test -p stub --no-run"], "argv.log:\n{argv}");
    let runs: Vec<&str> = argv
        .lines()
        .filter(|l| l.starts_with("nextest run"))
        .collect();
    assert_eq!(runs.len(), 2, "argv.log:\n{argv}");
    for run in runs {
        assert!(run.contains(" --test-threads 16 "), "run call `{run}`");
    }
}

// ---------------------------------------------------------------------------
// scripts/flake-campaign.sh: a detached queue of flake-loop.sh rows (54.5-07).
// ---------------------------------------------------------------------------

/// The campaign queue's header, tab-separated.
const QUEUE_HEADER: &str =
    "where\tpackage\tmode\ttarget\trunner_args\tname\tcount\tfilterset\testimate_s\tcap_s";

/// A host nextest queue row for [`NAMED`] with the load package `stub`.
fn host_row(target: &str, count: u32, cap_s: u32) -> String {
    format!("host\tstub\tnextest\t{target}\t-\t{NAMED}\t{count}\t-\t1\t{cap_s}")
}

/// A stub fixture with a campaign scratch dir and a queue file.
struct Campaign {
    stub: Stub,
    queue: PathBuf,
}

impl Campaign {
    fn new(behavior: &str, rows: &[String]) -> Self {
        let stub = Stub::new(behavior);
        fs::create_dir(stub.path().join("scratch")).expect("create campaign scratch");
        let campaign = Self {
            queue: stub.path().join("queue.tsv"),
            stub,
        };
        campaign.write_queue("queue.tsv", rows);
        campaign
    }

    fn scratch(&self) -> PathBuf {
        self.stub.path().join("scratch")
    }

    fn write_queue(&self, file: &str, rows: &[String]) -> PathBuf {
        let path = self.stub.path().join(file);
        fs::write(&path, format!("{QUEUE_HEADER}\n{}\n", rows.join("\n"))).expect("write queue");
        path
    }

    fn run(&self, args: &[&str]) -> Output {
        self.stub
            .command("scripts/flake-campaign.sh")
            .args(args)
            .env("FLAKE_SCRATCH", self.scratch())
            .env("FLAKE_LOAD_TARGET_DIR", self.scratch().join("load-target"))
            .env("DEVFLOW_CI_CPUS", "all")
            .output()
            .expect("spawn scripts/flake-campaign.sh")
    }

    fn queue_arg(&self) -> &str {
        self.queue.to_str().expect("utf-8 queue path")
    }

    /// Polls `status` every 200 ms until it exits `want` or `within` passes;
    /// returns the last output.
    fn wait_status(&self, want: i32, within: std::time::Duration) -> Output {
        let started = std::time::Instant::now();
        loop {
            let out = self.run(&["status", self.queue_arg()]);
            if out.status.code() == Some(want) || started.elapsed() > within {
                return out;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    fn guard(&self) -> CampaignGuard {
        CampaignGuard {
            scratch: self.scratch(),
        }
    }
}

/// Kills, by recorded pid only, every campaign runner, row and loop session
/// under the scratch dir if the test panics.
struct CampaignGuard {
    scratch: PathBuf,
}

impl Drop for CampaignGuard {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        let Ok(runs) = fs::read_dir(&self.scratch) else {
            return;
        };
        for run in runs.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            let mut pids = Vec::new();
            for entry in fs::read_dir(&run).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    for label in ["setup", "load", "loop"] {
                        pids.extend(recorded_pid(&path, label));
                    }
                } else if let Some(label) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".pid"))
                {
                    pids.extend(recorded_pid(&run, label));
                }
            }
            for pid in pids {
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{pid}")])
                    .output();
            }
        }
    }
}

/// The run directory `start` printed.
fn started_run_dir(out: &Output) -> PathBuf {
    stdout(out)
        .lines()
        .find_map(|l| l.strip_prefix("run directory: "))
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("no run directory line\n{}", describe(out)))
}

fn row_result(run_dir: &Path, row: u32) -> String {
    result_file(&run_dir.join(format!("row-{row}")))
        .trim()
        .to_owned()
}

const CLEAN_TWO: &str = "passed 2 of 2; named failures 0; sibling failures 0; runner errors 0";

/// Behaviour where a counted run of target `-p slow` sleeps 30 s first.
fn slow_run() -> String {
    format!(
        "case \" $* \" in *' -p slow '*) sleep 30 ;; esac\n{}",
        named_pass_run()
    )
}

#[test]
fn campaign_start_returns_at_once_and_its_queue_runs_to_done() {
    let campaign = Campaign::new(
        &loop_behavior(LONG_LOAD, "exit 0", &named_pass_run()),
        &[host_row("-p stub", 2, 60), host_row("-p stub", 2, 60)],
    );
    let _guard = campaign.guard();
    let started = std::time::Instant::now();
    let out = campaign.run(&["start", campaign.queue_arg()]);
    let took = started.elapsed();
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    assert!(took.as_secs() < 5, "start took {took:?}");
    let run_dir = started_run_dir(&out);
    let status = campaign.wait_status(0, std::time::Duration::from_secs(60));
    assert_eq!(status.status.code(), Some(0), "{}", describe(&status));
    assert!(stdout(&status).contains("done"), "{}", describe(&status));
    for row in 1..=2 {
        assert_eq!(row_result(&run_dir, row), CLEAN_TWO, "row {row}");
    }
}

#[test]
fn campaign_status_reports_running_before_the_queue_ends() {
    let run = format!("sleep 2\n{}", named_pass_run());
    let campaign = Campaign::new(
        &loop_behavior(LONG_LOAD, "exit 0", &run),
        &[host_row("-p stub", 1, 60), host_row("-p stub", 1, 60)],
    );
    let _guard = campaign.guard();
    let out = campaign.run(&["start", campaign.queue_arg()]);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let status = campaign.run(&["status", campaign.queue_arg()]);
    assert_eq!(status.status.code(), Some(3), "{}", describe(&status));
    assert!(stdout(&status).contains("running"), "{}", describe(&status));
    assert!(
        stdout(&status).contains("current: row 1 of 2"),
        "{}",
        describe(&status)
    );
    let end = campaign.wait_status(0, std::time::Duration::from_secs(60));
    assert_eq!(end.status.code(), Some(0), "{}", describe(&end));
}

#[test]
fn campaign_refuses_a_second_start_while_one_runs() {
    let campaign = Campaign::new(
        &loop_behavior(LONG_LOAD, "exit 0", &slow_run()),
        &[host_row("-p slow", 1, 60)],
    );
    let _guard = campaign.guard();
    let first = campaign.run(&["start", campaign.queue_arg()]);
    assert_eq!(first.status.code(), Some(0), "{}", describe(&first));
    let run_dir = started_run_dir(&first);
    let other = campaign.write_queue("other.tsv", &[host_row("-p stub", 1, 60)]);
    let second = campaign.run(&["start", other.to_str().expect("utf-8 path")]);
    assert_ne!(second.status.code(), Some(0), "{}", describe(&second));
    let refusal = stderr(&second);
    assert!(refusal.contains("campaign.lock"), "{}", describe(&second));
    assert!(
        refusal.contains(&run_dir.display().to_string()),
        "{}",
        describe(&second)
    );
    let stop = campaign.run(&["stop", campaign.queue_arg()]);
    assert_eq!(stop.status.code(), Some(0), "{}", describe(&stop));
}

#[test]
fn campaign_stop_leaves_no_process_and_reads_aborted() {
    let campaign = Campaign::new(
        &loop_behavior(LONG_LOAD, "exit 0", &slow_run()),
        &[host_row("-p slow", 2, 120)],
    );
    let _guard = campaign.guard();
    let out = campaign.run(&["start", campaign.queue_arg()]);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let run_dir = started_run_dir(&out);
    let row_dir = run_dir.join("row-1");
    let started = std::time::Instant::now();
    while recorded_pid(&row_dir, "loop").is_none() && started.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let runner = recorded_pid(&run_dir, "campaign").expect("campaign.pid");
    let sessions: Vec<u32> = ["load", "loop"]
        .iter()
        .map(|label| recorded_pid(&row_dir, label).unwrap_or_else(|| panic!("no {label}.pid")))
        .collect();
    let stop = campaign.run(&["stop", campaign.queue_arg()]);
    assert_eq!(stop.status.code(), Some(0), "{}", describe(&stop));
    for leader in std::iter::once(runner).chain(sessions) {
        let members = live_members(leader);
        assert!(
            members.is_empty(),
            "group {leader} has live members: {members:?}"
        );
    }
    let stubs = live_stub_pids(&campaign.stub);
    assert!(stubs.is_empty(), "stub processes still alive: {stubs:?}");
    let status = campaign.run(&["status", campaign.queue_arg()]);
    assert_eq!(status.status.code(), Some(4), "{}", describe(&status));
    assert!(stdout(&status).contains("aborted"), "{}", describe(&status));
}

#[test]
fn campaign_records_a_capped_entry_and_runs_the_next() {
    let campaign = Campaign::new(
        &loop_behavior(LONG_LOAD, "exit 0", &slow_run()),
        &[host_row("-p slow", 2, 3), host_row("-p stub", 2, 60)],
    );
    let _guard = campaign.guard();
    let out = campaign.run(&["start", campaign.queue_arg()]);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let run_dir = started_run_dir(&out);
    let status = campaign.wait_status(0, std::time::Duration::from_secs(60));
    assert_eq!(status.status.code(), Some(0), "{}", describe(&status));
    let capped = row_result(&run_dir, 1);
    assert!(
        capped.starts_with("capped after 0 of 2; "),
        "row 1: {capped}"
    );
    assert_eq!(row_result(&run_dir, 2), CLEAN_TWO, "row 2");
}

#[test]
fn campaign_caps_a_row_stalled_in_setup() {
    let prebuild = "case \" $* \" in *' -p slow '*) sleep 60 ;; esac; exit 0";
    let campaign = Campaign::new(
        &loop_behavior(LONG_LOAD, prebuild, &named_pass_run()),
        &[host_row("-p slow", 2, 3), host_row("-p stub", 2, 60)],
    );
    let _guard = campaign.guard();
    let started = std::time::Instant::now();
    let out = campaign.run(&["start", campaign.queue_arg()]);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let run_dir = started_run_dir(&out);
    let status_log = run_dir.join("status.log");
    let row_one_ended = || {
        fs::read_to_string(&status_log)
            .unwrap_or_default()
            .lines()
            .any(|l| l.starts_with("row 1 "))
    };
    while !row_one_ended() && started.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let took = started.elapsed();
    assert!(took.as_secs() < 30, "row 1 still running after {took:?}");
    assert_eq!(row_result(&run_dir, 1), "capped during setup");
    let status = campaign.wait_status(0, std::time::Duration::from_secs(60));
    assert_eq!(status.status.code(), Some(0), "{}", describe(&status));
    assert_eq!(row_result(&run_dir, 2), CLEAN_TWO, "row 2");
}

// Campaign result gates: `measured`, `zero-failures` and `rerun-of` (54.5-07).

const CLEAN_ONE_OF_TWO_FAILED: &str =
    "passed 1 of 2; named failures 1; sibling failures 0; runner errors 0";

/// Writes a finished (`done`) campaign for the fixture's queue whose row
/// results are `results`, as `start` and the runner would have left it.
fn write_finished_campaign(campaign: &Campaign, results: &[&str]) {
    let run_dir = campaign.scratch().join("queue-finished");
    fs::create_dir(&run_dir).expect("create run dir");
    fs::copy(&campaign.queue, run_dir.join("queue.tsv")).expect("copy queue");
    fs::write(run_dir.join("state"), "done\n").expect("write state");
    for (i, result) in results.iter().enumerate() {
        let row_dir = run_dir.join(format!("row-{}", i + 1));
        fs::create_dir(&row_dir).expect("create row dir");
        fs::write(row_dir.join("result"), format!("{result}\n")).expect("write result");
    }
    fs::write(
        campaign.scratch().join("queue.latest"),
        format!("{}\n", run_dir.display()),
    )
    .expect("write latest record");
}

fn two_row_campaign() -> Campaign {
    Campaign::new(
        "exit 0",
        &[host_row("-p stub", 2, 60), host_row("-p other", 2, 60)],
    )
}

#[test]
fn campaign_measured_refuses_a_capped_row() {
    let campaign = two_row_campaign();
    write_finished_campaign(
        &campaign,
        &[
            CLEAN_TWO,
            "capped after 1 of 2; passed 1; named failures 0; sibling failures 0; runner errors 0",
        ],
    );
    let out = campaign.run(&["measured", campaign.queue_arg()]);
    assert_eq!(out.status.code(), Some(1), "{}", describe(&out));
    assert!(
        stderr(&out).contains("row 2: capped after 1 of 2"),
        "{}",
        describe(&out)
    );
    assert!(!stderr(&out).contains("row 1:"), "{}", describe(&out));
}

#[test]
fn campaign_zero_failures_refuses_a_row_with_a_named_failure() {
    let campaign = two_row_campaign();
    write_finished_campaign(&campaign, &[CLEAN_TWO, CLEAN_ONE_OF_TWO_FAILED]);
    let measured = campaign.run(&["measured", campaign.queue_arg()]);
    assert_eq!(measured.status.code(), Some(0), "{}", describe(&measured));
    let zero = campaign.run(&["zero-failures", campaign.queue_arg()]);
    assert_eq!(zero.status.code(), Some(1), "{}", describe(&zero));
    assert!(
        stderr(&zero).contains(&format!("row 2: {CLEAN_ONE_OF_TWO_FAILED}")),
        "{}",
        describe(&zero)
    );
}

#[test]
fn campaign_measured_and_zero_failures_accept_a_clean_finished_campaign() {
    let campaign = two_row_campaign();
    write_finished_campaign(&campaign, &[CLEAN_TWO, CLEAN_TWO]);
    for verb in ["measured", "zero-failures"] {
        let out = campaign.run(&[verb, campaign.queue_arg()]);
        assert_eq!(out.status.code(), Some(0), "{verb}: {}", describe(&out));
    }
}

/// An image nextest queue row for [`NAMED`].
fn image_row(count: u32, cap_s: u32) -> String {
    format!("image\tstub\tnextest\t-p stub\t-\t{NAMED}\t{count}\t-\t1\t{cap_s}")
}

/// Runs `rerun-of before after [names]` over two queues written in the stub.
fn rerun_of(before: &[String], after: &[String], names: &[&str]) -> Output {
    let campaign = Campaign::new("exit 0", before);
    let after = campaign.write_queue("after.tsv", after);
    let mut args = vec![
        "rerun-of",
        campaign.queue_arg(),
        after.to_str().expect("utf-8 path"),
    ];
    args.extend_from_slice(names);
    campaign.run(&args)
}

#[test]
fn rerun_of_refuses_a_changed_count() {
    let out = rerun_of(
        &[host_row("-p stub", 50, 900)],
        &[host_row("-p stub", 40, 900)],
        &[],
    );
    assert_eq!(out.status.code(), Some(1), "{}", describe(&out));
    assert!(stderr(&out).contains("after row 1"), "{}", describe(&out));
}

#[test]
fn rerun_of_refuses_a_missing_named_row() {
    let out = rerun_of(
        &[host_row("-p stub", 50, 900), image_row(50, 900)],
        &[host_row("-p stub", 50, 900)],
        &[NAMED],
    );
    assert_eq!(out.status.code(), Some(1), "{}", describe(&out));
    assert!(
        stderr(&out).contains(&format!("before row 2 (image {NAMED})")),
        "{}",
        describe(&out)
    );
}

#[test]
fn rerun_of_accepts_a_faithful_rerun() {
    let before = [host_row("-p stub", 50, 900), image_row(50, 900)];
    // Estimates and caps differ; every other column is the same.
    let after = [
        host_row("-p stub", 50, 1200).replace("\t-\t1\t", "\t-\t7\t"),
        image_row(50, 2000).replace("\t-\t1\t", "\t-\t9\t"),
    ];
    for names in [&[][..], &[NAMED][..]] {
        let out = rerun_of(&before, &after, names);
        assert_eq!(
            out.status.code(),
            Some(0),
            "names {names:?}: {}",
            describe(&out)
        );
    }
}

// ## Sibling logs, the run clock, the runner's result writes and pid identity

#[test]
fn repeat_keeps_the_log_of_a_run_whose_only_failures_are_siblings_and_names_them() {
    let behavior = format!(
        "echo '{}' >&2\necho '{}' >&2\necho '{}' >&2\nexit 100\n",
        nextest_line("PASS", NAMED),
        nextest_line("FAIL", "suite::sibling_a"),
        nextest_line("FAIL", "suite::sibling_b")
    );
    let stub = Stub::new(&behavior);
    let keep = stub.path().join("keep");
    fs::create_dir(&keep).expect("create keep dir");
    let out = stub.repeat(&["nextest", "-p stub", NAMED, "1"], Some(&keep));
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let line = stdout(&out)
        .lines()
        .find(|line| line.starts_with("run 1: "))
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("no run line\n{}", describe(&out)));
    assert!(
        line.ends_with(" ms pass (+2 sibling failures: suite::sibling_a, suite::sibling_b)"),
        "run line `{line}`"
    );
    let kept: Vec<_> = fs::read_dir(&keep)
        .expect("read keep dir")
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(kept, ["run-1.log"], "{}", describe(&out));
}

#[test]
fn repeat_never_reports_a_negative_time_when_the_realtime_clock_steps_back() {
    let behavior = format!("echo '{}' >&2\nexit 0\n", nextest_line("PASS", NAMED));
    let stub = Stub::new(&behavior);
    // Each call reads half a second earlier than the one before.
    let date = format!(
        "#!/bin/sh\nn=$(cat '{d}/clock' 2>/dev/null || echo 2000000000000000000)\n\
         echo $((n - 500000000)) > '{d}/clock'\necho \"$n\"\n",
        d = stub.path().display()
    );
    write_executable(&stub.path().join("bin/date"), &date);
    let out = stub.repeat(&["nextest", "-p stub", NAMED, "3"], None);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let text = stdout(&out);
    for run in 1..=3 {
        let prefix = format!("run {run}: ");
        let line = text
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap_or_else(|| panic!("no `{prefix}` line\n{}", describe(&out)));
        let ms: i64 = line[prefix.len()..]
            .split(' ')
            .next()
            .and_then(|ms| ms.parse().ok())
            .unwrap_or_else(|| panic!("no time in `{line}`"));
        assert!(ms >= 0, "negative time in `{line}`");
    }
}

#[test]
fn flake_loop_exits_3_when_its_run_directory_cannot_be_created() {
    let stub = Stub::new(&loop_behavior(LONG_LOAD, "exit 0", &named_pass_run()));
    let scratch = stub.path().join("scratch");
    fs::create_dir_all(&scratch).expect("create scratch");
    let blocker = scratch.join("blocker");
    fs::write(&blocker, "").expect("write blocker file");
    let out = stub
        .command("scripts/flake-loop.sh")
        .args(["stub", "nextest", "-p stub", NAMED, "1"])
        .env("FLAKE_SCRATCH", &scratch)
        .env("FLAKE_MAX_SECONDS", "60")
        .env("FLAKE_RUN_DIR", blocker.join("run"))
        .env("DEVFLOW_CI_CPUS", "all")
        .output()
        .expect("spawn scripts/flake-loop.sh");
    assert_eq!(out.status.code(), Some(3), "{}", describe(&out));
    assert!(
        stderr(&out).contains("cannot create FLAKE_RUN_DIR"),
        "{}",
        describe(&out)
    );
}

#[test]
fn flake_loop_exits_3_and_records_a_harness_failure_on_an_unexpected_error() {
    // The prebuild leaves a directory where the loop writes its load log.
    let prebuild = r#"mkdir "$FLAKE_RUN_DIR/load.log"; exit 0"#;
    let stub = Stub::new(&loop_behavior(LONG_LOAD, prebuild, &named_pass_run()));
    let (out, run_dir, _guard) = flake_loop(&stub, "60", &["nextest", "-p stub", NAMED, "1"]);
    assert_eq!(out.status.code(), Some(3), "{}", describe(&out));
    assert_eq!(
        result_file(&run_dir).trim(),
        "harness failure 1",
        "{}",
        describe(&out)
    );
}

/// A `docker` for image rows: `run` plays a rootful container. It writes a
/// clean result read-only and, when it had to create the row directory
/// itself, leaves that directory unwritable, as root-owned files are to the
/// runner on rootful Docker. Every other call succeeds silently.
const ROOTFUL_DOCKER: &str = r#"#!/bin/sh
[ "$1" = run ] || exit 0
d=$FLAKE_RUN_DIR
if [ -d "$d" ]; then made=0; else mkdir -p "$d"; made=1; fi
echo 'passed 2 of 2; named failures 0; sibling failures 0; runner errors 0' > "$d/result"
chmod 444 "$d/result"
[ "$made" = 0 ] || chmod 555 "$d"
exit 0
"#;

/// Makes everything under a path writable again when dropped, so a fixture a
/// test left read-only can be removed.
struct Writable(PathBuf);

impl Drop for Writable {
    fn drop(&mut self) {
        let _ = Command::new("chmod")
            .arg("-R")
            .arg("u+w")
            .arg(&self.0)
            .output();
    }
}

#[test]
fn campaign_replaces_an_image_row_result_left_by_a_rootful_container() {
    let campaign = Campaign::new("exit 0", &[image_row(2, 60), image_row(2, 60)]);
    write_executable(&campaign.stub.path().join("bin/docker"), ROOTFUL_DOCKER);
    // check-in-container.sh runs git in the repo; a CI checkout owned by
    // another user needs it marked safe in the stub HOME's git config, as
    // the CI job marks it in the real one.
    fs::write(
        campaign.stub.path().join("home/.gitconfig"),
        format!("[safe]\n\tdirectory = {}\n", repo_root().display()),
    )
    .expect("write stub gitconfig");
    let _writable = Writable(campaign.scratch());
    let _guard = campaign.guard();
    let out = campaign.run(&["start", campaign.queue_arg()]);
    assert_eq!(out.status.code(), Some(0), "{}", describe(&out));
    let run_dir = started_run_dir(&out);
    let status = campaign.wait_status(0, std::time::Duration::from_secs(60));
    assert_eq!(status.status.code(), Some(0), "{}", describe(&status));
    let log = fs::read_to_string(run_dir.join("campaign.log")).expect("read campaign.log");
    assert!(!log.contains("cannot write"), "campaign.log:\n{log}");
    for row in 1..=2 {
        assert_eq!(row_result(&run_dir, row), CLEAN_TWO, "row {row}");
    }
}

/// A process that is not the campaign's, as a reused pid would be: a session
/// leader whose arguments may name files of the run directory (as a `tail` of
/// a row log would) but that the campaign did not start.
struct Stranger(std::process::Child);

impl Stranger {
    fn spawn(args: &[&Path]) -> Self {
        let child = Command::new("setsid")
            .args(["sh", "-c", "sleep 60; exit 0", "stranger"])
            .args(args)
            .env_clear()
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn setsid sh");
        Self(child)
    }

    fn alive(&mut self) -> bool {
        self.0.try_wait().expect("poll the stranger").is_none()
    }
}

impl Drop for Stranger {
    fn drop(&mut self) {
        // Its session leader's pid is its group id: kill the group, child included.
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", self.0.id())])
            .output();
        let _ = self.0.wait();
    }
}

fn finished_run_dir(campaign: &Campaign) -> PathBuf {
    write_finished_campaign(campaign, &[CLEAN_TWO, CLEAN_TWO]);
    campaign.scratch().join("queue-finished")
}

#[test]
fn campaign_stop_leaves_alone_a_process_that_reuses_the_runner_pid() {
    let campaign = two_row_campaign();
    let run_dir = finished_run_dir(&campaign);
    let mut stranger = Stranger::spawn(&[&run_dir.join("row-1.log"), &run_dir.join("row-1")]);
    fs::write(
        run_dir.join("campaign.pid"),
        format!("{}\n", stranger.0.id()),
    )
    .expect("write campaign.pid");
    let stop = campaign.run(&["stop", campaign.queue_arg()]);
    assert_eq!(stop.status.code(), Some(0), "{}", describe(&stop));
    assert!(
        stranger.alive(),
        "stop killed a process that is not the campaign's"
    );
}

#[test]
fn campaign_status_reads_a_reused_runner_pid_as_dead() {
    let campaign = two_row_campaign();
    let run_dir = finished_run_dir(&campaign);
    fs::write(run_dir.join("state"), "running\n").expect("write state");
    let stranger = Stranger::spawn(&[]);
    fs::write(
        run_dir.join("campaign.pid"),
        format!("{}\n", stranger.0.id()),
    )
    .expect("write campaign.pid");
    let status = campaign.run(&["status", campaign.queue_arg()]);
    assert_eq!(status.status.code(), Some(4), "{}", describe(&status));
    assert!(
        stdout(&status).contains("state: dead"),
        "{}",
        describe(&status)
    );
}

#[test]
fn campaign_status_counts_the_last_queue_row_without_a_final_newline() {
    let campaign = two_row_campaign();
    let run_dir = finished_run_dir(&campaign);
    let queue = fs::read_to_string(run_dir.join("queue.tsv")).expect("read queue");
    fs::write(run_dir.join("queue.tsv"), queue.trim_end()).expect("write queue");
    let status = campaign.run(&["status", campaign.queue_arg()]);
    assert_eq!(status.status.code(), Some(0), "{}", describe(&status));
    assert!(
        stdout(&status).contains("rows finished: 0 of 2"),
        "{}",
        describe(&status)
    );
}
