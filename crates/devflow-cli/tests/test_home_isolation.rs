//! R-13 guard for 999.141 (D-07): an e2e `devflow` child keeps its writes
//! inside its own tempdir `HOME`.
//!
//! `a_child_writing_outside_its_tempdir_home_fails` runs a real `devflow
//! start` through `common::hermetic_devflow` and checks that its registry
//! entry lands under the hermetic home. Its negative control runs the same
//! start as a plain `Command` whose `HOME` names a fake "real" home, and shows
//! that home is populated, so the first check is able to fail.
//!
//! `suites_using_common_never_spawn_devflow_raw_or_mutate_the_environment` is
//! a permanent source scan: every `tests/*.rs` that declares `mod common;` must
//! spawn `devflow` only through the builder and must never mutate the test
//! process's environment. A suite is covered as soon as it declares
//! `mod common;`, without editing this file.
//!
//! `suites_using_common_set_path_only_through_hermetic_path` scans the same
//! suites for a child `PATH` set any way but `common::HermeticPath`, which
//! keeps the fake service manager and the agent guard in front.
//!
//! Every scanned token is spelled through `concat!` split inside the token, so
//! this file's own source holds a raw spawn token exactly once: at the
//! negative-control spawn, and a `PATH` override exactly once: in
//! `run_on_path`. Nothing here reads the operator's real
//! `~/.cache/devflow`.

mod common;

use common::HermeticPath;
use devflow_core::phase_id::PhaseId;
use devflow_core::test_support::write_executable;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Bounds the Plan gate a launched supervise run parks at, so a reaper
/// failure cannot leave an immortal monitor.
const GATE_TIMEOUT_SECS: &str = "15";

/// How long a launched run's runner may take to hold its runner lock.
const RUNNER_LOCK_TIMEOUT: Duration = Duration::from_secs(10);

fn git(root: &Path, args: &[&str]) {
    let output = devflow_core::test_support::git_command(root)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The same `develop`-only repo `start_lock_e2e.rs` starts a phase in.
fn init_repo(root: &Path, phase: PhaseId) {
    git(root, &["init", "-q"]);
    git(root, &["config", "user.email", "devflow@example.com"]);
    git(root, &["config", "user.name", "DevFlow Tests"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["config", "core.hooksPath", "/dev/null"]);
    git(root, &["checkout", "-q", "-b", "develop"]);
    fs::create_dir_all(root.join(".planning")).unwrap();
    fs::write(root.join("README.md"), "base\n").unwrap();
    fs::write(
        root.join(".planning/ROADMAP.md"),
        format!("# Roadmap\n\n### Phase {phase}: home isolation fixture\n"),
    )
    .unwrap();
    let context = common::write_phase_context(root, phase);
    git(
        root,
        &["add", "README.md", ".planning/ROADMAP.md", &context],
    );
    git(root, &["commit", "-q", "-m", "base"]);
}

/// Adds the `start` arguments and the fake-agent `PATH` to `command`, behind
/// the fake service manager already first on its `PATH`.
fn add_start_args(command: &mut Command, root: &Path, phase: PhaseId, fake_bin: &common::FakeBin) {
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let path = format!("{}:{}", fake_bin.path.display(), existing.to_string_lossy());
    command
        .args([
            "start",
            "--phase",
            &phase.to_string(),
            "--agent",
            "codex",
            "--mode",
            "supervise",
            "--no-worktree",
        ])
        .arg(root)
        .current_dir(root)
        .hermetic_path(path)
        .env("DEVFLOW_GATE_TIMEOUT_SECS", GATE_TIMEOUT_SECS);
}

/// The value `command` sets for `name`; panics when it inherits or removes it.
fn env_set_by(command: &Command, name: &str) -> PathBuf {
    let (_, value) = command
        .get_envs()
        .find(|(key, _)| *key == OsStr::new(name))
        .unwrap_or_else(|| panic!("the hermetic command must set {name}; it inherits it"));
    let value =
        value.unwrap_or_else(|| panic!("the hermetic command must set {name}, not remove it"));
    PathBuf::from(value)
}

/// Runs `command` (a `start` built by the caller, whose fake service manager is
/// `home`'s), reaps the runner it launches, and returns every file under `roots`
/// afterwards.
fn run_start_and_list(
    mut command: Command,
    home: &common::HermeticHome,
    root: &Path,
    phase: PhaseId,
    roots: &Path,
) -> Vec<PathBuf> {
    let _reaper = common::LaunchedRunReaper::for_home(home, root, phase);
    let output = command.output().expect("run devflow start");
    // Rule case 2 (#376): the agent sleeps, so start follows its run to 75.
    assert_eq!(
        output.status.code(),
        Some(common::STILL_RUNNING),
        "devflow start did not launch and follow its run\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    common::the_still_running_line(&output, &phase.to_string());
    // Wait for the runner to hold its lock, so the run is live when the files
    // are listed and the reaper ends a runner that is past its launch.
    let runner_lock = devflow_core::liveness::runner_lock_path(root, phase);
    common::wait_for(
        || {
            devflow_core::liveness::probe(&runner_lock)
                .is_ok_and(|held| held == devflow_core::liveness::Held::Live)
        },
        RUNNER_LOCK_TIMEOUT,
        "the launched run's runner lock",
    );
    common::entries_under(roots)
}

#[test]
fn a_child_writing_outside_its_tempdir_home_fails() {
    let phase = PhaseId::new(89);
    let fake_bin = common::fake_bin_dir_for("codex", "exec sleep 60");

    // Hermetic arm: the builder must set HOME and every cache variable under
    // the hermetic home, and the run's registry entry must land there. The
    // environment is checked before the spawn, so a builder that sets nothing
    // fails here instead of writing to the inherited HOME.
    let home = common::HermeticHome::new();
    let repo = tempfile::tempdir().unwrap();
    init_repo(repo.path(), phase);
    let mut hermetic = common::hermetic_devflow(&home);
    add_start_args(&mut hermetic, repo.path(), phase, &fake_bin);
    assert_eq!(
        env_set_by(&hermetic, "HOME"),
        home.home(),
        "HOME must be the hermetic home"
    );
    for (name, expected) in [
        ("XDG_CACHE_HOME", home.home().join(".cache")),
        ("XDG_CONFIG_HOME", home.config_dir()),
        ("DEVFLOW_CACHE_DIR", home.cache_dir()),
    ] {
        let value = env_set_by(&hermetic, name);
        assert!(
            value == expected && value.starts_with(home.home()),
            "{name} must be {} under the hermetic home; it is {}",
            expected.display(),
            value.display()
        );
    }
    let hermetic_roots = home.cache_dir().join("roots");
    let entries = run_start_and_list(hermetic, &home, repo.path(), phase, &hermetic_roots);
    assert!(
        !entries.is_empty(),
        "the hermetic run must register under {}; it holds nothing",
        hermetic_roots.display()
    );

    // Negative control (R-13): the one deliberate non-hermetic devflow spawn
    // in tests/. A child left on an inherited-style HOME writes there, so the
    // assertion above can fail. R2 is a fake "real home", never the operator's.
    let real_home = tempfile::Builder::new()
        .prefix("dfr")
        .tempdir_in("/tmp")
        .expect("create fake real home under /tmp");
    let repo2 = tempfile::tempdir().unwrap();
    init_repo(repo2.path(), phase);
    let mut plain = Command::new(common::devflow_bin());
    plain
        .env("HOME", real_home.path())
        .env_remove("DEVFLOW_CACHE_DIR")
        .env_remove("XDG_CACHE_HOME");
    // Git hermeticity is a separate concern from HOME; keep the control from
    // retargeting a real repository when the suite runs under a hook.
    for name in devflow_core::test_support::REPO_LOCAL_GIT_VARS
        .iter()
        .chain(devflow_core::test_support::ALSO_REDIRECTING_GIT_VARS)
    {
        plain.env_remove(name);
    }
    common::with_fake_service_manager(&mut plain, &home);
    add_start_args(&mut plain, repo2.path(), phase, &fake_bin);
    let control_roots = real_home.path().join(".cache/devflow/roots");
    let entries = run_start_and_list(plain, &home, repo2.path(), phase, &control_roots);
    assert!(
        !entries.is_empty(),
        "the plain-Command control must populate {}; it holds nothing, so the \
         hermetic assertion cannot fail",
        control_roots.display()
    );
}

/// `program` with `args`, run to completion.
fn run_tool(program: &Path, args: &[&str]) -> std::process::Output {
    Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|err| panic!("run {}: {err}", program.display()))
}

/// What a fake `systemctl` reports for `unit`'s `ActiveState`.
fn fake_active_state(systemctl: &Path, unit: &str) -> std::process::Output {
    run_tool(
        systemctl,
        &["--user", "show", "-p", "ActiveState", "--value", unit],
    )
}

fn stdout_line(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn a_hermetic_child_resolves_the_fake_service_manager_first() {
    let home = common::HermeticHome::new();
    let service_bin = home.service_bin();

    // The builder's PATH starts with the fake dir.
    let mut command = common::hermetic_devflow(&home);
    let path = env_set_by(&command, "PATH");
    let first = std::env::split_paths(&path).next();
    assert_eq!(
        first.as_deref(),
        Some(service_bin.as_path()),
        "fake dir not first: the hermetic PATH is {}",
        path.display()
    );

    // The fake answers the calls it handles.
    let systemctl = service_bin.join("systemctl");
    let version = run_tool(&systemctl, &["--user", "show", "-p", "Version", "--value"]);
    assert!(
        version.status.success() && stdout_line(&version) == common::FAKE_SYSTEMD_VERSION,
        "the fake systemctl must print its version; it printed {:?} ({})",
        stdout_line(&version),
        version.status
    );
    let unit = "devflow-test.service";
    assert_eq!(
        stdout_line(&fake_active_state(&systemctl, unit)),
        "inactive"
    );
    fs::write(service_bin.join(format!("{unit}.deactivating")), "").unwrap();
    assert_eq!(
        stdout_line(&fake_active_state(&systemctl, unit)),
        "deactivating"
    );
    fs::write(service_bin.join(format!("{unit}.fail")), "").unwrap();
    let failed = fake_active_state(&systemctl, unit);
    assert_eq!(
        failed.status.code(),
        Some(1),
        "a .fail marker must fail the call"
    );
    let reset = run_tool(&systemctl, &["--user", "reset-failed", unit]);
    assert!(reset.status.success(), "reset-failed must succeed");

    // Every fake fails an unplanned call loudly, naming itself.
    for (tool, args) in [
        ("systemctl", &["--user", "frobnicate"][..]),
        ("systemd-run", &["--user", "true"][..]),
        ("loginctl", &["show-user"][..]),
    ] {
        let output = run_tool(&service_bin.join(tool), args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.code() == Some(1) && stderr.contains(&format!("fake {tool}: unhandled:")),
            "unhandled call passed: {tool} {args:?} exited {} with stderr {stderr:?}",
            output.status
        );
    }

    // A suite's own PATH entries go behind the fake dir.
    let extra = home.home().join("extra-bin");
    command.hermetic_path(&extra);
    let expected = format!("{}:{}", service_bin.display(), extra.display());
    assert_eq!(
        env_set_by(&command, "PATH"),
        PathBuf::from(&expected),
        "hermetic_path must keep the fake dir first"
    );

    // Control: a command the builder did not make is refused, by name.
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Command::new("true").hermetic_path(&extra);
    }));
    let payload = refused.expect_err("hermetic_path accepted a raw command");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    assert!(
        message.contains("hermetic_devflow"),
        "the refusal must name hermetic_devflow; it said {message:?}"
    );
}

/// Text the planted stand-in for a developer's real agent CLI prints.
const REAL_AGENT_TEXT: &str = "the developer's real agent ran";

/// Text a test's own working stub prints.
const OWN_STUB_TEXT: &str = "the test's own stub ran";

/// A dir holding an executable `name` per entry of `names`, each with `body`.
fn dir_of_programs(names: &[&str], body: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("create a program dir");
    for name in names {
        let path = dir.path().join(name);
        write_executable(&path, body);
    }
    dir
}

/// `program` resolved and run on exactly `path`, the way DevFlow launches an
/// agent by name. The one PATH override in this file: it runs a planted
/// program, never `devflow`, on a PATH built from temp dirs only.
fn run_on_path(program: &str, path: &OsStr) -> std::process::Output {
    Command::new(program)
        .env("PATH", path)
        .output()
        .unwrap_or_else(|err| panic!("run {program} on PATH {path:?}: {err}"))
}

fn joined(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).expect("temp dirs hold no ':'")
}

#[test]
fn a_hermetic_path_never_falls_through_to_a_real_agent_cli() {
    let home = common::HermeticHome::new();
    let service_bin = home.service_bin();
    let programs = common::agent_programs();
    for registry_name in ["claude", "codex", "opencode", "pi", "agy", "hermes"] {
        assert!(
            programs.contains(&registry_name),
            "agent_programs() must name {registry_name}; it is {programs:?}"
        );
    }

    // Stand-in for the developer's PATH: a working fake of every agent name.
    let real = dir_of_programs(
        &programs,
        &format!("#!/bin/sh\necho \"{REAL_AGENT_TEXT}\"\n"),
    );
    let parent = joined(&[real.path()]);
    // A test stub whose interpreter is missing: exec fails with ENOENT.
    let broken = dir_of_programs(&["codex"], "#!/nonexistent/interpreter\n");
    let own = dir_of_programs(
        &["codex"],
        &format!("#!/bin/sh\necho \"{OWN_STUB_TEXT}\"\n"),
    );

    // Control: without the guard, the broken stub falls through to the real CLI.
    let unguarded = run_on_path("codex", &joined(&[broken.path(), real.path()]));
    assert!(
        String::from_utf8_lossy(&unguarded.stdout).contains(REAL_AGENT_TEXT),
        "the control must reach the planted real codex past the broken stub, or this \
         test cannot fail; it printed {unguarded:?}"
    );

    // Guarded: the same PATH stops at the guard, loudly, for every agent name.
    let guarded = common::guarded_path(
        &service_bin,
        &joined(&[broken.path(), real.path()]),
        &parent,
    );
    for program in &programs {
        let output = run_on_path(program, &guarded);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.code() == Some(common::NO_STUB_EXIT)
                && stderr.contains(&format!("fake {program}{}", common::NO_STUB_TEXT))
                && !String::from_utf8_lossy(&output.stdout).contains(REAL_AGENT_TEXT),
            "{program} on the guarded PATH {guarded:?} must stop at the guard; it \
             exited {} with stdout {:?} and stderr {stderr:?}",
            output.status,
            String::from_utf8_lossy(&output.stdout)
        );
    }

    // A test's own working stub still wins over the guard.
    let with_stub =
        common::guarded_path(&service_bin, &joined(&[own.path(), real.path()]), &parent);
    let output = run_on_path("codex", &with_stub);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        OWN_STUB_TEXT,
        "the test's own stub must answer first on {with_stub:?}; got {output:?}"
    );

    // The real builder and helper put the guard right after the fake service
    // dir, before everything inherited from this process's PATH.
    let mut command = common::hermetic_devflow(&home);
    let second = |command: &Command| std::env::split_paths(&env_set_by(command, "PATH")).nth(1);
    assert_eq!(
        second(&command).as_deref(),
        Some(home.agent_guard().as_path()),
        "hermetic_devflow must put the agent guard second on PATH"
    );
    let stub_then_inherited = format!(
        "{}:{}",
        own.path().display(),
        std::env::var_os("PATH")
            .unwrap_or_default()
            .to_string_lossy()
    );
    command.hermetic_path(&stub_then_inherited);
    let path = env_set_by(&command, "PATH");
    let entries: Vec<PathBuf> = std::env::split_paths(&path).collect();
    assert_eq!(
        entries.get(..3),
        Some(
            &[
                service_bin.clone(),
                own.path().to_path_buf(),
                home.agent_guard()
            ][..]
        ),
        "hermetic_path must keep the fake dir, then the test's own dir, then the guard; \
         PATH is {}",
        path.display()
    );
}

/// `src` with every `//` comment (line, doc and trailing) removed. A `//`
/// inside a string, raw string or char literal is not a comment.
fn code_only(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut index = 0;
    while index < chars.len() {
        index = match chars[index] {
            '/' if chars.get(index + 1) == Some(&'/') => skip_to_line_end(&chars, index),
            '"' => copy_string(&chars, index, &mut out),
            'r' if raw_string_hashes(&chars, index).is_some() => {
                copy_raw_string(&chars, index, &mut out)
            }
            '\'' => copy_char_or_lifetime(&chars, index, &mut out),
            other => {
                out.push(other);
                index + 1
            }
        };
    }
    out
}

fn skip_to_line_end(chars: &[char], mut index: usize) -> usize {
    while index < chars.len() && chars[index] != '\n' {
        index += 1;
    }
    index
}

/// Copies a `"…"` literal starting at `start`, honouring `\` escapes.
fn copy_string(chars: &[char], start: usize, out: &mut String) -> usize {
    out.push('"');
    let mut index = start + 1;
    while index < chars.len() {
        out.push(chars[index]);
        match chars[index] {
            '\\' if index + 1 < chars.len() => {
                out.push(chars[index + 1]);
                index += 2;
            }
            '"' => return index + 1,
            _ => index += 1,
        }
    }
    index
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The `#` count of a raw string (`r"`, `r#"`, `br"`…) starting at the `r` at
/// `index`, or `None` when that `r` is part of an identifier or not followed
/// by `#*"`.
fn raw_string_hashes(chars: &[char], index: usize) -> Option<usize> {
    let before = index.checked_sub(1).map(|i| chars[i]);
    let prefix_ok = match before {
        None => true,
        Some('b') => index < 2 || !is_ident_char(chars[index - 2]),
        Some(c) => !is_ident_char(c),
    };
    if !prefix_ok {
        return None;
    }
    let hashes = chars[index + 1..].iter().take_while(|&&c| c == '#').count();
    (chars.get(index + 1 + hashes) == Some(&'"')).then_some(hashes)
}

fn copy_raw_string(chars: &[char], start: usize, out: &mut String) -> usize {
    let hashes = raw_string_hashes(chars, start).expect("caller checked the raw-string opener");
    let body = start + 2 + hashes;
    out.extend(&chars[start..body]);
    let mut index = body;
    while index < chars.len() {
        let closes = chars[index] == '"'
            && chars[index + 1..]
                .iter()
                .take(hashes)
                .filter(|&&c| c == '#')
                .count()
                == hashes;
        if closes {
            out.extend(&chars[index..=index + hashes]);
            return index + hashes + 1;
        }
        out.push(chars[index]);
        index += 1;
    }
    index
}

/// Copies a char literal (`'x'`, `'\''`, `'\u{1F600}'`) or, for a lifetime
/// or label, only its quote.
fn copy_char_or_lifetime(chars: &[char], start: usize, out: &mut String) -> usize {
    let end = if chars.get(start + 1) == Some(&'\\') {
        chars
            .get(start + 2..)
            .unwrap_or_default()
            .iter()
            .position(|&c| c == '\'')
            .map(|offset| start + 2 + offset)
    } else if chars.get(start + 2) == Some(&'\'') {
        Some(start + 2)
    } else {
        None
    };
    match end {
        Some(end) => {
            out.extend(&chars[start..=end]);
            end + 1
        }
        None => {
            out.push('\'');
            start + 1
        }
    }
}

/// Raw devflow spawns in comment-stripped `code`: the two direct
/// `Command::new` forms and Cargo's binary path variable.
fn raw_devflow_spawns(code: &str) -> usize {
    [
        concat!("Command::new(", "devflow_bin())"),
        concat!("Command::new(common::", "devflow_bin())"),
        concat!("CARGO_BIN_EXE_", "devflow"),
    ]
    .iter()
    .map(|token| code.matches(token).count())
    .sum()
}

/// Occurrences of each of `tokens` in `code` as a whole identifier, so
/// `a_set_variable` does not count as `set_var`.
fn whole_identifiers(code: &str, tokens: &[&str]) -> usize {
    tokens
        .iter()
        .map(|token| {
            code.match_indices(token)
                .filter(|&(at, _)| {
                    let before = code[..at].chars().next_back();
                    let after = code[at + token.len()..].chars().next();
                    !before.is_some_and(is_ident_char) && !after.is_some_and(is_ident_char)
                })
                .count()
        })
        .sum()
}

/// Process-environment mutations in comment-stripped `code`, counted as whole
/// identifiers so `a_set_variable` is not one.
fn env_mutations(code: &str) -> usize {
    whole_identifiers(code, &[concat!("set_", "var"), concat!("remove_", "var")])
}

/// Uses of the CLI's former test env lock in stripped `code`: its static and
/// its accessor, as whole identifiers.
fn env_lock_uses(code: &str) -> usize {
    whole_identifiers(code, &[concat!("ENV_", "MUTEX"), concat!("env_", "lock")])
}

/// `src` with every comment (`//` line and doc comments, nested `/* */`
/// block comments) removed and the body of every string, byte-string, raw
/// string and char literal dropped, leaving an empty literal in its place.
/// Unlike [`code_only`], a token named only in a literal or a comment is
/// gone, so `concat!("env::", "set_var")` holds no `set_var`.
fn code_without_literals(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut index = 0;
    while index < chars.len() {
        index = match chars[index] {
            '/' if chars.get(index + 1) == Some(&'/') => skip_to_line_end(&chars, index),
            '/' if chars.get(index + 1) == Some(&'*') => skip_block_comment(&chars, index),
            '"' => {
                out.push_str("\"\"");
                skip_string(&chars, index)
            }
            'r' if raw_string_hashes(&chars, index).is_some() => {
                out.push_str("r\"\"");
                skip_raw_string(&chars, index)
            }
            '\'' => match char_literal_end(&chars, index) {
                Some(end) => {
                    out.push_str("''");
                    end + 1
                }
                None => {
                    out.push('\'');
                    index + 1
                }
            },
            other => {
                out.push(other);
                index + 1
            }
        };
    }
    out
}

/// The index just past the (possibly nested) block comment opening at `start`.
fn skip_block_comment(chars: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut index = start;
    while index < chars.len() {
        match (chars[index], chars.get(index + 1)) {
            ('/', Some('*')) => {
                depth += 1;
                index += 2;
            }
            ('*', Some('/')) => {
                depth -= 1;
                index += 2;
                if depth == 0 {
                    return index;
                }
            }
            _ => index += 1,
        }
    }
    index
}

/// The index just past the `"…"` literal opening at `start`, honouring `\`
/// escapes.
fn skip_string(chars: &[char], start: usize) -> usize {
    let mut index = start + 1;
    while index < chars.len() {
        match chars[index] {
            '\\' => index += 2,
            '"' => return index + 1,
            _ => index += 1,
        }
    }
    index
}

/// The index just past the raw string whose `r` is at `start`.
fn skip_raw_string(chars: &[char], start: usize) -> usize {
    let hashes = raw_string_hashes(chars, start).expect("caller checked the raw-string opener");
    let mut index = start + 2 + hashes;
    while index < chars.len() {
        let closes = chars[index] == '"'
            && chars[index + 1..]
                .iter()
                .take(hashes)
                .filter(|&&c| c == '#')
                .count()
                == hashes;
        if closes {
            return index + hashes + 1;
        }
        index += 1;
    }
    index
}

/// The index of the closing quote of the char literal (`'x'`, `'\''`,
/// `'\u{1F600}'`) opening at `start`, or `None` for a lifetime or label.
fn char_literal_end(chars: &[char], start: usize) -> Option<usize> {
    if chars.get(start + 1) == Some(&'\\') {
        chars
            .get(start + 3..)
            .unwrap_or_default()
            .iter()
            .position(|&c| c == '\'')
            .map(|offset| start + 3 + offset)
    } else if chars.get(start + 2) == Some(&'\'') {
        Some(start + 2)
    } else {
        None
    }
}

/// Every `*.rs` file under `dir`, recursively, sorted.
fn rs_files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in
            fs::read_dir(&current).unwrap_or_else(|err| panic!("read {}: {err}", current.display()))
        {
            let path = entry.expect("read source dir entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension() == Some(OsStr::new("rs")) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// Child `PATH` overrides in comment-stripped `code`: `.env("PATH",`,
/// `.env_remove("PATH")`, `.env_clear()` and `.envs(`. Whitespace is removed
/// first, so a call rustfmt wrapped across lines still counts.
fn path_overrides(code: &str) -> usize {
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    [
        concat!(".env(\"PA", "TH\","),
        concat!(".env_remove(\"PA", "TH\")"),
        concat!(".env_", "clear()"),
        concat!(".en", "vs("),
    ]
    .iter()
    .map(|token| compact.matches(token).count())
    .sum()
}

fn read_source(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn declares_mod_common(code: &str) -> bool {
    code.lines().any(|line| line.trim() == "mod common;")
}

/// Every `*.rs` directly under `tests/` whose code declares `mod common;`,
/// sorted, with its comment-stripped code.
fn suites_using_common(tests_dir: &Path) -> Vec<(PathBuf, String)> {
    let mut paths: Vec<PathBuf> = fs::read_dir(tests_dir)
        .unwrap_or_else(|err| panic!("read {}: {err}", tests_dir.display()))
        .map(|entry| entry.expect("read tests dir entry").path())
        .filter(|path| path.is_file() && path.extension() == Some(OsStr::new("rs")))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let code = code_only(&read_source(&path));
            (path, code)
        })
        .filter(|(_, code)| declares_mod_common(code))
        .collect()
}

#[test]
fn suites_using_common_never_spawn_devflow_raw_or_mutate_the_environment() {
    // (1) Planted controls: each scanner flags its planted positive and
    // passes the look-alike.
    let planted_spawn = concat!("let out = Command::new(", "devflow_bin()).output();");
    assert_eq!(
        raw_devflow_spawns(&code_only(planted_spawn)),
        1,
        "a planted raw spawn must be flagged"
    );
    let commented_spawn = format!("// {planted_spawn}\n");
    assert_eq!(
        raw_devflow_spawns(&code_only(&commented_spawn)),
        0,
        "a commented spawn must pass"
    );
    let planted_mutation = concat!("std::env::", "set_", "var(\"HOME\", \"/x\");");
    assert_eq!(
        env_mutations(&code_only(planted_mutation)),
        1,
        "a planted env mutation must be flagged"
    );
    assert_eq!(
        env_mutations(&code_only("let a_set_variable = 1;")),
        0,
        "a_set_variable must pass"
    );

    // (2) Every suite that declares `mod common;`; this file always does.
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let suites = suites_using_common(&tests_dir);
    assert!(
        suites
            .iter()
            .any(|(path, _)| path.ends_with("test_home_isolation.rs")),
        "no suite under {} declares `mod common;`, not even test_home_isolation.rs",
        tests_dir.display()
    );

    // (3) Raw spawns: none, except exactly the one R-13 control here.
    for (path, code) in &suites {
        let found = raw_devflow_spawns(code);
        let allowed = usize::from(path.ends_with("test_home_isolation.rs"));
        assert_eq!(
            found,
            allowed,
            "{} has {found} raw devflow spawn(s); it must have {allowed} \
             (spawn through common::hermetic_devflow; test_home_isolation.rs keeps exactly its R-13 control)",
            path.display()
        );
    }

    // (4) No process-environment mutation in common/mod.rs or any suite.
    let common_path = tests_dir.join("common").join("mod.rs");
    let common_code = code_only(&read_source(&common_path));
    for (path, code) in std::iter::once((&common_path, &common_code))
        .chain(suites.iter().map(|(path, code)| (path, code)))
    {
        let found = env_mutations(code);
        assert_eq!(
            found,
            0,
            "{} has {found} process-environment mutation(s); set the variable on the child Command",
            path.display()
        );
    }
}

/// 54.5 D-14 (#286): no source in either crate mutates the process
/// environment or takes an env lock. Under `cargo test` every test in a
/// binary shares one process environment, so a mutation races every reader.
#[test]
fn no_source_in_either_crate_mutates_the_process_environment() {
    // (1) Planted controls: real uses count, look-alikes and mentions in a
    // literal or a comment do not.
    let controls: [(&str, usize, usize); 9] = [
        (concat!("std::env::", "set_", "var(\"A\", \"1\");"), 1, 0),
        ("let a_set_variable = 1;", 0, 0),
        (concat!("let _g = env_", "lock();"), 0, 1),
        (concat!("let ENV_", "MUTEX_GUARD = 1;"), 0, 0),
        (
            concat!("// std::env::", "set_", "var(\"A\", \"1\");\n"),
            0,
            0,
        ),
        (concat!("let s = \"set_", "var\";"), 0, 0),
        (concat!("let s = r#\"ENV_", "MUTEX\"#;"), 0, 0),
        (concat!("/* env_", "lock() */"), 0, 0),
        (
            concat!("fn f<'a>(x: &'a str) { std::env::", "remove_", "var(x) }"),
            1,
            0,
        ),
    ];
    for (planted, mutations, locks) in controls {
        let code = code_without_literals(planted);
        assert_eq!(
            (env_mutations(&code), env_lock_uses(&code)),
            (mutations, locks),
            "planted control {planted:?} must count ({mutations}, {locks})"
        );
    }

    // (2) Every `.rs` file under both crates' `src/` and `tests/`; each crate
    // must yield files, so a moved root cannot pass vacuously.
    let cli = Path::new(env!("CARGO_MANIFEST_DIR"));
    let core = cli.join("..").join("devflow-core");
    let mut offenders = Vec::new();
    for crate_dir in [cli, core.as_path()] {
        let files: Vec<PathBuf> = ["src", "tests"]
            .iter()
            .flat_map(|sub| rs_files_under(&crate_dir.join(sub)))
            .collect();
        assert!(
            !files.is_empty(),
            "no .rs file under {}/src or tests",
            crate_dir.display()
        );
        for path in files {
            let code = code_without_literals(&read_source(&path));
            let (mutations, locks) = (env_mutations(&code), env_lock_uses(&code));
            if mutations + locks > 0 {
                offenders.push(format!(
                    "{}: {mutations} env mutation(s), {locks} env lock use(s)",
                    path.display()
                ));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "these sources mutate the process environment or take an env lock; \
         pass the value directly or set it on the child Command (54.5 D-13):\n{}",
        offenders.join("\n")
    );
}

#[test]
fn suites_using_common_set_path_only_through_hermetic_path() {
    // (1) Planted controls: both override forms are flagged once, a call
    // rustfmt wrapped is still flagged, and the look-alikes pass.
    let planted_env = concat!("command.env(\"PA", "TH\", x);");
    assert_eq!(
        path_overrides(&code_only(planted_env)),
        1,
        "a planted PATH override must be flagged"
    );
    let planted_envs = concat!("command.en", "vs(pairs);");
    assert_eq!(
        path_overrides(&code_only(planted_envs)),
        1,
        "a planted envs call must be flagged"
    );
    let planted_wrapped = concat!(
        "command\n    .env(\n        \"PA",
        "TH\",\n        x,\n    );"
    );
    assert_eq!(
        path_overrides(&code_only(planted_wrapped)),
        1,
        "a wrapped PATH override must be flagged"
    );
    let planted_paths = concat!("command.env(\"PA", "THS\", x);");
    assert_eq!(
        path_overrides(&code_only(planted_paths)),
        0,
        "a PATHS variable must pass"
    );
    let commented = format!("// {planted_env}\n");
    assert_eq!(
        path_overrides(&code_only(&commented)),
        0,
        "a commented-out override must pass"
    );

    // (2) Every suite but service_e2e.rs sets PATH only through
    // hermetic_path; this file keeps exactly its run_on_path helper.
    let tests_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let suites = suites_using_common(&tests_dir);
    let is_service_suite = |path: &Path| path.ends_with("service_e2e.rs");
    assert!(
        suites.iter().any(|(path, _)| is_service_suite(path)),
        "service_e2e.rs must declare `mod common;` for its exemption to mean anything"
    );
    let mut offenders = Vec::new();
    for (path, code) in suites.iter().filter(|(path, _)| !is_service_suite(path)) {
        let found = path_overrides(code);
        let allowed = usize::from(path.ends_with("test_home_isolation.rs"));
        if found != allowed {
            offenders.push(format!(
                "{} has {found} PATH override(s), not {allowed}",
                path.display()
            ));
        }
        if code.contains(concat!("host_service_", "devflow(")) {
            offenders.push(format!(
                "{} uses the real-PATH builder, which only service_e2e.rs may use",
                path.display()
            ));
        }
    }
    assert!(
        offenders.is_empty(),
        "set PATH with common::HermeticPath::hermetic_path, so the fake service manager and \
         the agent guard stay in front (test_home_isolation.rs keeps exactly its run_on_path \
         helper):\n{}",
        offenders.join("\n")
    );

    // (3) service_e2e.rs is exempt because it is the host-only suite that
    // `scripts/check.sh service` runs against the real user manager: every
    // test in it that talks to a unit must be ignored, so no default run reaches
    // that manager. The pure `settle_unit_reads` tests read only closures and the
    // pure `stop_outcome` tests only recorded journal records (#279), so they run
    // everywhere (F11) and are the only unignored ones.
    const PURE_SERVICE_TESTS: &[&str] = &[
        "fn a_failed_read_before_inactive_is_reported_with_its_result()",
        "fn an_inactive_read_after_deactivating_settles()",
        "fn reads_that_never_settle_time_out_naming_the_last_read()",
        "fn a_stop_recorded_with_a_unit_result_reads_as_failed()",
        "fn a_stop_recorded_without_a_unit_result_reads_as_clean()",
        "fn a_stop_not_yet_recorded_done_is_still_pending()",
    ];
    let service = code_only(&read_source(&tests_dir.join("service_e2e.rs")));
    for pure in PURE_SERVICE_TESTS {
        assert!(
            service.contains(pure),
            "service_e2e.rs no longer holds the pure test {pure}: update PURE_SERVICE_TESTS"
        );
    }
    let tests = service.matches("#[test]").count();
    let ignored = service.matches("#[ignore").count();
    assert!(
        tests > PURE_SERVICE_TESTS.len(),
        "service_e2e.rs holds no host #[test]"
    );
    assert_eq!(
        tests - PURE_SERVICE_TESTS.len(),
        ignored,
        "service_e2e.rs has {tests} #[test], {} of them pure, but {ignored} #[ignore]: every \
         test there that talks to a unit must be ignored so only scripts/check.sh service runs it",
        PURE_SERVICE_TESTS.len()
    );
}
