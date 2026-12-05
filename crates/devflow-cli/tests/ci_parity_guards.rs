//! Regression guards for the CI/local parity contract.
//!
//! **Structure changed (Phase 23 follow-up).** CI used to inline its cargo
//! commands in `.github/workflows/ci.yml`, and a second workflow
//! (`devcontainer.yml`) re-ran them inside the devcontainer via a `runCmd:
//! |` block. Both are gone: every CI job now runs the pinned devcontainer
//! image and invokes `scripts/check.sh`, the same script developers run via
//! `scripts/check-in-container.sh`. One definition of "green", one image.
//!
//! The historical findings these tests encode did not go away with that
//! restructure — they moved:
//!
//! * **CR-01 (15-REVIEW.md).** `devcontainer.yml`'s `runCmd` ran several
//!   commands under `bash -c` with no `set -e`, so only the *last* command's
//!   exit code counted and a failing `cargo test` could not fail the job.
//!   That block no longer exists; the equivalent exposure is now
//!   `scripts/check.sh` running several cargo commands in sequence, so this
//!   asserts the script fails fast before its first cargo invocation.
//!
//! * **WR-08 (17-REVIEW.md).** `cargo clippy -- -D warnings` does not compile
//!   test targets, so a lint firing only inside a `#[cfg(test)]` module
//!   passes it. WR-08 verified this empirically: injecting
//!   `format!("{}", (&r).to_string())` into a test module gives exit 0 under
//!   the narrow form and exit 101 under `--workspace --all-targets`. The
//!   clippy invocation now lives in `scripts/check.sh`, so that is where the
//!   scope is asserted — plus a check that the workflow really does delegate
//!   to the script, without which the scope guard would be guarding a file
//!   CI no longer runs.

use std::path::{Path, PathBuf};

/// Cargo test binaries run with cwd = the crate dir; these files live at the
/// repo root.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Trimmed, non-blank, non-comment lines. Guards that count occurrences must
/// use this: a bare search over the raw source counts prose, so documentation
/// mentioning a forbidden value would fail a guard about code.
fn code_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Every `cargo clippy` invocation must lint the whole workspace *including
/// test targets*, or the gate silently stops covering `#[cfg(test)]` code —
/// which is the majority of this repo's `unsafe` blocks. See WR-08.
fn assert_clippy_lines_are_workspace_wide(source: &str, path: &Path) {
    let clippy_lines: Vec<&str> = source
        .lines()
        .map(str::trim)
        .map(|l| l.trim_start_matches("- run:").trim())
        .filter(|l| l.starts_with("cargo clippy"))
        .collect();

    assert!(
        !clippy_lines.is_empty(),
        "expected at least one `cargo clippy` invocation in {}",
        path.display()
    );

    for line in &clippy_lines {
        assert!(
            line.contains("--workspace") && line.contains("--all-targets"),
            "clippy invocation in {} must include both `--workspace` and \
             `--all-targets` — the narrow `cargo clippy -- -D warnings` form \
             does not compile test targets, so lints inside `#[cfg(test)]` \
             modules go undetected (17-REVIEW.md WR-08). Found: {line:?}",
            path.display()
        );
        assert!(
            line.contains("-D warnings"),
            "clippy invocation in {} must fail on warnings (`-D warnings`). \
             Found: {line:?}",
            path.display()
        );
    }
}

/// CR-01, at its new home. `scripts/check.sh` runs fmt, clippy and test in
/// sequence; without fail-fast an early failure would be masked by a later
/// command's exit code, exactly the CI-lies-to-you bug CR-01 fixed.
#[test]
fn check_script_fails_fast_before_any_cargo_invocation() {
    let path = repo_root().join("scripts/check.sh");
    let script = read(&path);

    let lines: Vec<&str> = script
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();

    let set_idx = lines
        .iter()
        .position(|l| l.starts_with("set -") && l.contains('e'))
        .expect("expected a `set -e`-family line in scripts/check.sh");

    assert!(
        lines[set_idx].contains("-euo pipefail") || lines[set_idx].contains("pipefail"),
        "scripts/check.sh must use `set -euo pipefail`, not a weaker form — \
         an unset variable or a failing command in a pipe would otherwise \
         pass silently. Found: {:?}",
        lines[set_idx]
    );

    if let Some(first_cargo_idx) = lines.iter().position(|l| l.contains("cargo ")) {
        assert!(
            set_idx < first_cargo_idx,
            "fail-fast (line {set_idx}) must precede every `cargo` invocation \
             (first at line {first_cargo_idx}) — see 15-REVIEW.md CR-01."
        );
    }
}

/// WR-08, at its new home: the clippy scope now lives in the shared script.
#[test]
fn check_script_clippy_lints_test_targets() {
    let path = repo_root().join("scripts/check.sh");
    let script = read(&path);
    assert_clippy_lines_are_workspace_wide(&script, &path);
}

/// D-16 (47-CONTEXT.md), at the one place CI's required Test job and the
/// pre-push gate both run the tests. Since 54.5 (D-07) the gate runner is
/// cargo-nextest, a process per test, and `cargo test` runs only the doctests.
/// `run_test` must invoke the gate as
/// `env -u INSTA_FORCE_UPDATE INSTA_UPDATE=no cargo nextest run --workspace …`
/// with `--no-fail-fast --no-tests=fail --retries 0`, and both INSTA halves are
/// load-bearing: an exported `INSTA_UPDATE=always` silently rewrites a drifted
/// `.snap` baseline and exits 0, and `INSTA_FORCE_UPDATE=1` OVERRIDES
/// `INSTA_UPDATE=no` and does the same (47-RESEARCH.md § A-2, § A-3). 47-01
/// observed the second on this repository: with the plain invocation,
/// `INSTA_FORCE_UPDATE=1 scripts/check.sh test` exited 0 and re-blessed a
/// drifted baseline; with this wiring the same run exited 101 and left it intact.
///
/// Source-asserting rather than script-executing (contrast
/// `plan_bashism_scanner.rs`, whose header says when each idiom is right): the
/// behaviour here is running `scripts/check.sh test`, and doing that from inside
/// a test would recurse the entire workspace suite.
///
/// The filter is deliberately tighter than
/// `check_script_fails_fast_before_any_cargo_invocation`'s comment strip. The
/// same command string also sits in `run_test`'s rationale comment and in its
/// `echo "==> …"` banner, and the usage block names the test commands on a line
/// starting `test`, which is neither a comment nor an `echo`. Keeping only lines
/// whose first word is `env` or `cargo` leaves invocations alone. The assertion
/// is on the COUNT, not on `.find()`: with `.find()`, a stale banner or a second
/// invocation could satisfy it while the line that actually runs had lost
/// `env -u`.
#[test]
fn check_script_pins_snapshots_against_env_override() {
    let path = repo_root().join("scripts/check.sh");
    let script = read(&path);

    let invocations: Vec<&str> = code_lines(&script)
        .into_iter()
        .filter(|l| matches!(l.split_whitespace().next(), Some("env" | "cargo")))
        .collect();

    let nextest: Vec<&str> = invocations
        .iter()
        .copied()
        .filter(|l| l.contains("cargo nextest run --workspace"))
        .collect();
    assert_eq!(
        nextest.len(),
        1,
        "{} must contain exactly ONE `cargo nextest run --workspace` invocation \
         line, the gate's test run (54.5 D-07; comments, `echo` banners and the \
         usage block excluded). Zero means the gate no longer runs nextest or the \
         first-word anchor no longer matches; two means a second, possibly \
         unpinned, run was added. Found: {nextest:?}",
        path.display()
    );
    let line = nextest[0];
    assert!(
        line.contains("--no-fail-fast"),
        "the nextest gate line in {} must carry `--no-fail-fast`: without it one \
         failing test hides every later failure. Found: {line:?}",
        path.display()
    );
    assert!(
        line.contains("--no-tests=fail"),
        "the nextest gate line in {} must carry `--no-tests=fail`: a run that \
         matches no test must not read as green. Found: {line:?}",
        path.display()
    );
    assert!(
        line.contains("--retries 0"),
        "the nextest gate line in {} must carry `--retries 0` (54.5 D-08): on the \
         command line it outranks both a profile and `NEXTEST_RETRIES`, so a test \
         that fails and then passes on a retry still fails the gate. Found: {line:?}",
        path.display()
    );
    assert!(
        line.contains("env -u INSTA_FORCE_UPDATE"),
        "the nextest gate line in {} must carry `env -u INSTA_FORCE_UPDATE` \
         (47-CONTEXT.md D-16, 47-RESEARCH.md § A-3): `INSTA_FORCE_UPDATE=1` \
         overrides `INSTA_UPDATE=no` and re-blesses a drifted snapshot baseline \
         green. Found: {line:?}",
        path.display()
    );
    assert!(
        line.contains("INSTA_UPDATE=no"),
        "the nextest gate line in {} must carry `INSTA_UPDATE=no` (47-CONTEXT.md \
         D-16, 47-RESEARCH.md § A-2): without it an exported \
         `INSTA_UPDATE=always` rewrites a drifted snapshot baseline and exits 0. \
         Found: {line:?}",
        path.display()
    );

    let cargo_test: Vec<&str> = invocations
        .iter()
        .copied()
        .filter(|l| l.contains("cargo test"))
        .collect();
    assert_eq!(
        cargo_test.len(),
        1,
        "{} must contain exactly ONE `cargo test` invocation line, the doctest run \
         (nextest cannot run doctests). A second one means `cargo test` came back \
         as a second gate beside nextest. Found: {cargo_test:?}",
        path.display()
    );
    let doc = cargo_test[0];
    assert!(
        doc.contains("--workspace"),
        "the `cargo test` line in {} must carry `--workspace`, or the published \
         crate's doctests drop out of the gate. Found: {doc:?}",
        path.display()
    );
    assert!(
        doc.contains("--doc"),
        "the `cargo test` line in {} must carry `--doc`: it runs only the doctests; \
         unit and integration tests belong to the nextest line. Found: {doc:?}",
        path.display()
    );
}

/// The scope guard above only means something if CI actually runs that
/// script. Without this, someone could reinline a narrow `cargo clippy` into
/// the workflow and both guards would still pass while CI linted nothing.
#[test]
fn ci_workflow_delegates_to_the_shared_check_script() {
    let path = repo_root().join(".github/workflows/ci.yml");
    let workflow = read(&path);

    for target in [
        "scripts/check.sh test",
        "scripts/check.sh clippy",
        "scripts/check.sh fmt",
        "scripts/check.sh deps",
        "scripts/check.sh service",
    ] {
        assert!(
            workflow.contains(target),
            "{} must invoke `{target}` so local and CI runs execute the same \
             commands. If this moved, move the parity guards with it.",
            path.display()
        );
    }

    let inlined: Vec<&str> = workflow
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("- run: cargo ") || l.starts_with("run: cargo "))
        .collect();
    assert!(
        inlined.is_empty(),
        "{} must not invoke cargo directly — every check goes through \
         scripts/check.sh so CI and local cannot drift. Found: {inlined:?}",
        path.display()
    );
}

/// CR-01 for `devcontainer.yml`'s `runCmd`, which runs under `bash -c`:
/// without `set -e` as the first line, only the LAST command's exit code
/// counts and a failing check cannot fail the job.
#[test]
fn devcontainer_runcmd_fails_fast_before_any_check() {
    let path = repo_root().join(".github/workflows/devcontainer.yml");
    let workflow = read(&path);

    let mut lines = workflow.lines();
    for line in lines.by_ref() {
        if line.trim_start() == "runCmd: |" {
            break;
        }
    }
    let block_indent = workflow
        .lines()
        .find(|l| l.trim_start() == "runCmd: |")
        .map(|l| l.len() - l.trim_start().len())
        .expect("find `runCmd: |` in devcontainer.yml");

    let mut cmd_lines = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() - line.trim_start().len() <= block_indent {
            break;
        }
        cmd_lines.push(line.trim());
    }

    assert!(
        !cmd_lines.is_empty(),
        "could not locate command lines inside `runCmd: |` in {}",
        path.display()
    );
    assert_eq!(
        cmd_lines[0], "set -e",
        "`runCmd`'s first command line must be exactly `set -e` (15-REVIEW.md \
         CR-01). Found: {:?}\nfull runCmd: {cmd_lines:#?}",
        cmd_lines[0]
    );
    assert!(
        cmd_lines.iter().any(|l| l.contains("scripts/check.sh")),
        "devcontainer.yml must delegate to scripts/check.sh so it does not \
         become a second definition of green. Found: {cmd_lines:#?}"
    );
}

/// This workflow's job name is a REQUIRED status check on `develop`, declared
/// in the `develop-merge-or-squash` ruleset — which classic branch protection
/// does not report. Deleting the workflow or renaming this job makes a
/// required check that can never report, wedging every merge to develop. That
/// happened on 2026-07-26; this guard exists so it cannot happen silently.
#[test]
fn devcontainer_job_name_matches_the_required_status_check() {
    let path = repo_root().join(".github/workflows/devcontainer.yml");
    let workflow = read(&path);
    assert!(
        workflow.contains("name: Build + test in devcontainer"),
        "{} must define a job named exactly `Build + test in devcontainer` — \
         it is a required status check on develop. Verify with:\n  \
         gh api repos/denniyahh/devflow/rules/branches/develop",
        path.display()
    );
}

/// CI must run the same pinned image the devcontainer declares, or "local
/// parity" is a claim with nothing behind it.
#[test]
fn ci_workflow_runs_the_pinned_devcontainer_image() {
    let root = repo_root();
    let workflow = read(&root.join(".github/workflows/ci.yml"));
    let devcontainer = read(&root.join(".devcontainer/devcontainer.json"));

    let image = devcontainer
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("\"image\""))
        .and_then(|l| l.split('"').nth(3))
        .expect("read \"image\" from devcontainer.json")
        .to_string();

    assert!(
        !image.contains(":latest") && image.contains(':'),
        "devcontainer image must be pinned to an explicit tag, never a \
         floating one. Found: {image:?}"
    );

    let container_lines = workflow
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("image:"))
        .count();
    assert!(
        container_lines > 0,
        "ci.yml must run its jobs in a `container:` so the OS and toolchain \
         match the devcontainer"
    );

    for line in workflow
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("image:"))
    {
        let ci_image = line.trim_start_matches("image:").trim();
        assert_eq!(
            ci_image, image,
            "ci.yml runs {ci_image:?} but devcontainer.json declares \
             {image:?} — they must be identical or local checks stop \
             predicting CI (scripts/assert-image-parity.sh enforces this at \
             runtime too)."
        );
    }
}

/// The weekly dependency workflow repeats ci.yml's `Dependency checks` job
/// outside the push/PR triggers, so it must run the same pinned image and the
/// same `scripts/check.sh deps`, on a schedule. Nothing else compares its
/// image with the devcontainer's, so without this a bump in the other two
/// files would leave it silently on the old image.
#[test]
fn scheduled_deps_workflow_runs_the_pinned_image() {
    let root = repo_root();
    let workflow = read(&root.join(".github/workflows/scheduled-deps.yml"));
    let devcontainer = read(&root.join(".devcontainer/devcontainer.json"));
    let image = devcontainer
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("\"image\""))
        .and_then(|l| l.split('"').nth(3))
        .expect("read \"image\" from devcontainer.json");

    let lines = code_lines(&workflow);
    let images: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.trim().strip_prefix("image:"))
        .map(str::trim)
        .collect();
    assert_eq!(
        images,
        [image],
        "scheduled-deps.yml must run exactly one container, the image \
         devcontainer.json declares"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.trim() == "- run: scripts/check.sh deps"),
        "scheduled-deps.yml must run `scripts/check.sh deps`"
    );
    assert!(
        lines.iter().any(|l| l.trim() == "schedule:"),
        "scheduled-deps.yml must run on a schedule"
    );
}

/// CI must carry the **load shape** the local pre-push gate already runs:
/// `fmt` → `clippy` → `test` sequentially, in one job, squeezed onto two
/// CPUs. Every reproduction of the 999.47 `/proc` fork-inheritance race
/// needed the sequential ordering *under CPU pressure*; `devcontainer.yml`
/// supplies the ordering but runs unpinned on the whole runner, so the pin is
/// the missing ingredient. See 46-CONTEXT.md D-01/D-02 (a new job in `ci.yml`
/// inside the pinned image, not a change to the required devcontainer job),
/// D-03 (the pin has ONE definition site, sourced by both consumers — a
/// re-typed literal is exactly the drift this forbids), and D-04 (the job
/// prints the shape it actually got).
///
/// Deleting the job, dropping the pin, or re-typing the CPU list into the
/// workflow all fail here rather than silently reverting CI to the
/// three-parallel-jobs shape that has rejected 0 of the pushes the local gate
/// rejected 2 of 2.
///
/// **The pin is invoked through `cpu_pin_prefix` (46-04), not through a
/// literal `taskset` line.** Do not go looking for `taskset -c` in `ci.yml` —
/// the suite step expands `"${CPU_PIN[@]}"`, which the fragment sets to
/// `(taskset -c "$CPUS")` or, under `DEVFLOW_CI_CPUS=all`, to an empty array.
///
/// **Job-scoped since 46-04 (46-REVIEWS.md C-02).** The three assertions used
/// to search the whole file independently, so a comment or a decoy job could
/// supply all three tokens while `sequential` itself carried none. Both
/// bypasses were demonstrated. The logic now lives in
/// `recognise_pinned_sequential_job`, a function over `&str` whose negative
/// cases are exercised against fixtures in `tests/fixtures/ci-parity/` —
/// without those, the guard can only ever be observed passing on the live
/// file, which cannot be made to fail on demand.
#[test]
fn ci_workflow_runs_the_sequential_check_under_a_cpu_pin() {
    let root = repo_root();
    let path = root.join(".github/workflows/ci.yml");
    let workflow = read(&path);

    if let Err(why) = recognise_pinned_sequential_job(&workflow) {
        panic!(
            "{}: {why}\n\n\
             The `{SEQUENTIAL_JOB_NAME}` job is the only place CI runs the local \
             gate's sequential-under-CPU-pressure load shape (46-CONTEXT.md \
             D-01/D-02). CPU affinity is inherited across fork/exec, so the pin \
             is what puts rustc AND the test harness threads under the same \
             mask; `--test-threads=N` is not a substitute, because it throttles \
             the harness only and leaves compilation unpinned. The CPU list \
             itself must come from scripts/lib/ci-cpus.sh rather than being \
             re-typed (46-CONTEXT.md D-03).",
            path.display()
        );
    }

    let fragment = root.join("scripts/lib/ci-cpus.sh");
    assert!(
        fragment.is_file(),
        "{} must exist — it is the single definition site both \
         scripts/check-in-container.sh and .github/workflows/ci.yml source \
         (46-CONTEXT.md D-03). A missing fragment makes the CI sourcing step \
         fail loudly under `set -e` rather than running the suite unpinned.",
        fragment.display()
    );
}

/// The CPU list the pinned CI job and the local pre-push gate share must have
/// exactly ONE definition site (46-CONTEXT.md D-03). Two copies let the gate
/// and CI measure different load shapes while both report green — and the
/// whole reason the pinned job exists is that its load shape matches the
/// gate's.
///
/// This repository has already been bitten by precisely this class once: the
/// container image tag is duplicated into `ci.yml` because GitHub Actions
/// cannot interpolate `env` into `jobs.*.container.image`, and the fix was
/// `scripts/assert-image-parity.sh` — a mechanism, not a "keep in sync"
/// comment. A comment cannot fail a build. This test can.
///
/// Comment lines are stripped before counting, so prose that merely *mentions*
/// the value cannot trip the guard; the third demonstration in 46-01 confirms
/// that direction passes for the right reason.
#[test]
fn cpu_pin_has_exactly_one_definition_site() {
    let root = repo_root();

    // (a) The fragment defines the value exactly once.
    let fragment_path = root.join("scripts/lib/ci-cpus.sh");
    let fragment = read(&fragment_path);
    let definitions: Vec<&str> = code_lines(&fragment)
        .into_iter()
        .filter(|l| l.starts_with("CPUS="))
        .collect();
    assert_eq!(
        definitions.len(),
        1,
        "{} must contain exactly one `CPUS=` assignment — it is the single \
         definition site for the CI CPU pin (46-CONTEXT.md D-03), and a \
         second assignment makes which one wins depend on line order. \
         Found: {definitions:?}",
        fragment_path.display()
    );

    // (b) The local gate reads it rather than re-declaring it.
    let gate_path = root.join("scripts/check-in-container.sh");
    let gate = read(&gate_path);
    let redeclared: Vec<&str> = code_lines(&gate)
        .into_iter()
        .filter(|l| l.starts_with("CPUS="))
        .collect();
    assert!(
        redeclared.is_empty(),
        "{} must not assign `CPUS=` itself — it sources \
         scripts/lib/ci-cpus.sh, and re-typing the value here is exactly the \
         drift that lets the local gate and CI pin different core counts \
         while both look green (46-CONTEXT.md D-03). Found: {redeclared:?}",
        gate_path.display()
    );
    assert!(
        gate.contains("scripts/lib/ci-cpus.sh"),
        "{} must source scripts/lib/ci-cpus.sh — without it the gate runs \
         with CPUS unset, and `set -u` fails it rather than silently \
         unpinning, but the shared definition site is gone either way.",
        gate_path.display()
    );

    // (c) CI reads it rather than re-typing the literal.
    let ci_path = root.join(".github/workflows/ci.yml");
    let ci = read(&ci_path);
    let retyped: Vec<&str> = code_lines(&ci)
        .into_iter()
        .filter(|l| l.contains("0,1"))
        .collect();
    assert!(
        retyped.is_empty(),
        "{} must not re-type the CPU list literal — the \
         `Sequential 2-CPU check` job sources scripts/lib/ci-cpus.sh so the \
         pin has one definition site (46-CONTEXT.md D-03). A literal here \
         drifts from the local gate the moment either is bumped. \
         Found: {retyped:?}",
        ci_path.display()
    );
    assert!(
        ci.contains("scripts/lib/ci-cpus.sh"),
        "{} must source scripts/lib/ci-cpus.sh in the \
         `Sequential 2-CPU check` job. Dropping the source line while keeping \
         `taskset -c \"$CPUS\"` would expand to an empty list and change what \
         the job measures.",
        ci_path.display()
    );
}

/// The five status contexts BOTH `develop` and `main` require, declared in the
/// `develop-merge-or-squash` and `main-squash-only` rulesets (read with
/// `gh api repos/denniyahh/devflow/rules/branches/{develop,main}` on
/// 2026-12-05, 54.5-01). Four come from `.github/workflows/ci.yml`; the fifth,
/// `Build + test in devcontainer`, lives in `devcontainer.yml`.
const REQUIRED_STATUS_CONTEXTS: [&str; 5] = [
    "Test",
    "Clippy",
    "Format",
    "Build + test in devcontainer",
    "Service tests (host user manager)",
];

/// The advisory sequential job added in 46-01. Deliberately absent from
/// `REQUIRED_STATUS_CONTEXTS`.
const SEQUENTIAL_JOB_NAME: &str = "Sequential 2-CPU check";

/// `Sequential 2-CPU check` is ADVISORY, and it is advisory for exactly one
/// reason: its name is not in the required-check set the branch rulesets
/// declare. Nothing in the workflow marks it advisory — there is no such key —
/// so a rename in EITHER direction changes its merge-blocking status silently,
/// and only this guard makes that loud. See 46-CONTEXT.md D-05.
///
/// Renaming it INTO the required set would not add a check; it would HIJACK an
/// existing required context, so the real `Test` (or whichever) would stop
/// reporting and every merge to that branch would wedge. That has happened
/// here before, on 2026-07-26, when deleting `devcontainer.yml` orphaned a
/// required context.
///
/// The `continue-on-error` assertion encodes the other half of D-05. That key
/// was considered and explicitly REJECTED: it makes a job report SUCCESS on a
/// real suite failure, which would poison every `gh pr checks` reading this
/// repository's own rules require as the acceptance evidence — a false-green
/// generator aimed squarely at the one signal used to accept the job.
#[test]
fn sequential_job_name_is_not_a_required_status_check() {
    let path = repo_root().join(".github/workflows/ci.yml");
    let workflow = read(&path);

    let job_name_line = format!("name: {SEQUENTIAL_JOB_NAME}");
    assert!(
        workflow.lines().map(str::trim).any(|l| l == job_name_line),
        "{} must define a job named exactly `{SEQUENTIAL_JOB_NAME}`. If it was \
         renamed, check whether the new name collides with a REQUIRED status \
         context before shipping — classic branch protection under-reports \
         them, so check the rulesets:\n  \
         gh api repos/denniyahh/devflow/rules/branches/develop\n  \
         gh api repos/denniyahh/devflow/rules/branches/main",
        path.display()
    );

    assert!(
        !REQUIRED_STATUS_CONTEXTS.contains(&SEQUENTIAL_JOB_NAME),
        "`{SEQUENTIAL_JOB_NAME}` must NOT be one of the required status \
         contexts {REQUIRED_STATUS_CONTEXTS:?} (46-CONTEXT.md D-05). Sharing a \
         name hijacks that required context rather than adding an advisory \
         one, so the real job stops reporting and merges wedge. Promotion is \
         deferred past this milestone and is a ruleset change, not a rename. \
         Verify the current set with:\n  \
         gh api repos/denniyahh/devflow/rules/branches/develop\n  \
         gh api repos/denniyahh/devflow/rules/branches/main"
    );

    let masking: Vec<&str> = code_lines(&workflow)
        .into_iter()
        .filter(|l| l.contains("continue-on-error"))
        .collect();
    assert!(
        masking.is_empty(),
        "{} must not set `continue-on-error` on any job — it reports SUCCESS \
         on a real suite failure, which is worse than no job at all because \
         `gh pr checks` then shows green for a red suite (46-CONTEXT.md D-05 \
         rejected it explicitly). Advisory-ness comes from being outside the \
         required-check set, not from masking the exit code. Found: {masking:?}",
        path.display()
    );
}

/// A `run:` step in a **container** job defaults to `sh -e {0}`, not
/// `bash -e {0}` — GitHub only uses bash on a bare runner. This repo's images
/// are Debian-based, so `/bin/sh` is dash, which has no `set -o pipefail`.
///
/// This is not hypothetical. PR #208 shipped the `Sequential 2-CPU check` job
/// with two `set -euo pipefail` steps and no shell declaration. Both died on
/// their FIRST line — `set: Illegal option -o pipefail`, exit 2, 42 seconds —
/// so `scripts/check.sh` never executed, and the job reported as a red check
/// rather than as the misconfiguration it was. A reviewer reading only the
/// check name would conclude the suite failed under the pin. It had not run.
///
/// The failure mode this guards is therefore *not* "the job is red" — red was
/// at least visible. It is the inverse case: a bashism whose failure happens
/// to be benign under dash (`[[`, `${x,,}`, arrays) would let the step exit 0
/// having silently done the wrong thing, which is the same false-green class
/// as `${PIPESTATUS[0]}` expanding to nothing under the executor's zsh
/// (CLAUDE.md, verification habits).
///
/// Job-scoped rather than file-scoped on purpose: a bare `workflow.contains
/// ("shell: bash")` would pass while the declaration sat on some *other* job
/// than the one using the bashism.
#[test]
fn container_jobs_using_bash_syntax_declare_a_bash_shell() {
    let path = repo_root().join(".github/workflows/ci.yml");
    let workflow = read(&path);

    // Bash-only constructs that dash either rejects outright or mishandles.
    const BASHISMS: &[&str] = &["pipefail", "[[", "PIPESTATUS", "declare -A"];

    let jobs = split_jobs(&workflow);
    let keys: Vec<&str> = jobs.iter().map(|(k, _)| k.as_str()).collect();

    // ANTI-VACUITY, replacing the `jobs.len() >= 4` this used to carry
    // (46-REVIEWS.md C-02). That count was satisfiable by two NON-jobs: the
    // old splitter anchored to nothing, so `push:` and `pull_request:` under
    // the top-level `on:` block parsed as job headers and it reported 6
    // headers for 4 real jobs. Asserting the exact key list is what makes a
    // broken splitter loud — a broken splitter would otherwise pass this test
    // vacuously by finding no bashisms anywhere.
    for expected in LIVE_CI_JOB_KEYS {
        assert!(
            keys.contains(&expected),
            "expected to parse job `{expected}` out of {}, got {keys:?} — the \
             block splitter is broken",
            path.display()
        );
    }
    for not_a_job in ["push", "pull_request"] {
        assert!(
            !keys.contains(&not_a_job),
            "`{not_a_job}` is a key under the top-level `on:` block, not a job, \
             but the splitter returned it in {keys:?}. That is the exact \
             miscount 46-REVIEWS.md C-02 found: it let `jobs.len() >= 4` pass \
             on two non-jobs."
        );
    }

    for (name, body) in &jobs {
        let used: Vec<&str> = BASHISMS
            .iter()
            .copied()
            .filter(|b| body.contains(b))
            .collect();
        if used.is_empty() {
            continue;
        }
        assert!(
            body.contains("shell: bash"),
            "job `{name}` in {} uses bash-only syntax {used:?} but does not declare \
             `shell: bash`. Container jobs get `sh -e {{0}}` (dash), where \
             `set -o pipefail` is an ERROR and other bashisms fail quietly. Add:\n    \
             defaults:\n      run:\n        shell: bash\n  \
             to that job. See PR #208, where this cost the job its entire first run.",
            path.display()
        );
    }
}

// ---------------------------------------------------------------------------
// 46-04 / 46-REVIEWS.md C-02: a job-scoped, fixture-driven parity recogniser.
// ---------------------------------------------------------------------------

/// The six real jobs in `.github/workflows/ci.yml`, in file order. `push` and
/// `pull_request` are deliberately absent — they are keys under the top-level
/// `on:` block, and the pre-46-04 splitter counted them as jobs.
const LIVE_CI_JOB_KEYS: [&str; 6] = ["test", "clippy", "fmt", "sequential", "deps", "service"];

/// The argv prefix the pinned suite step expands. `cpu_pin_prefix` in
/// `scripts/lib/ci-cpus.sh` sets `CPU_PIN` to `(taskset -c "$CPUS")`, or to an
/// empty array under `DEVFLOW_CI_CPUS=all`.
const PIN_TOKEN: &str = "\"${CPU_PIN[@]}\"";

/// Read one of the recogniser's fixtures. These exist so the negative cases
/// actually run: a guard that only ever inspects the live workflow cannot be
/// made to fail on demand, and one that has only been observed passing is not
/// evidence of anything.
fn ci_parity_fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/ci-parity")
        .join(name);
    read(&path)
}

/// Split a workflow's top-level `jobs:` mapping into `(job_key, body)` pairs.
///
/// **Anchored to `jobs:` (46-04, 46-REVIEWS.md C-02).** The previous version
/// anchored to nothing and treated any two-space key as a job header, so
/// `push:` and `pull_request:` under the top-level `on:` block parsed as jobs.
/// Measured on the live file at the time: six headers for four real jobs,
/// which is what let `assert!(jobs.len() >= 4)` be satisfied by two non-jobs.
///
/// Operates on RAW lines on purpose. Indentation is the ONLY signal that
/// separates a top-level key from a nested one, and `code_lines` maps
/// `str::trim` over everything — it has destroyed that signal before this
/// function could use it. `code_lines` stays correct for the
/// occurrence-COUNTING guards that use it; it is simply the wrong tool here.
fn split_jobs(workflow: &str) -> Vec<(String, String)> {
    let mut jobs: Vec<(String, String)> = Vec::new();
    let mut inside_jobs_mapping = false;

    for line in workflow.lines() {
        let blank = line.trim().is_empty();
        let indent = line.len() - line.trim_start().len();

        if !inside_jobs_mapping {
            if indent == 0 && line.trim_end() == "jobs:" {
                inside_jobs_mapping = true;
            }
            continue;
        }

        // A non-blank line back at column 0 ends the `jobs:` mapping.
        if !blank && indent == 0 {
            break;
        }

        let is_job_header = !blank
            && indent == 2
            && line.trim_end().ends_with(':')
            && !line.trim_start().starts_with('#');

        if is_job_header {
            jobs.push((line.trim().trim_end_matches(':').to_string(), String::new()));
        } else if let Some(last) = jobs.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }

    jobs
}

/// Decide whether a workflow really runs the pinned sequential suite, scoped
/// to the `Sequential 2-CPU check` job's OWN body.
///
/// Returns the job's key on success. Every failure names what the job itself
/// is missing, not what the file is missing — that distinction is the whole of
/// 46-REVIEWS.md C-02, which demonstrated two bypasses against the previous
/// whole-file `contains` checks.
///
/// Within that body, after dropping whole comment lines, it requires:
///   (a) a line mentioning `scripts/lib/ci-cpus.sh` — the single definition
///       site for the CPU list AND for the `all` special-case (D-03, C-06);
///   (b) a line whose TRIMMED content STARTS WITH [`PIN_TOKEN`] and also
///       contains `scripts/check.sh all`.
///
/// **The starts-with rule in (b) is the entire echoed-command defence**, and
/// `tests/fixtures/ci-parity/echoed-command.yml` is the case that proves it:
/// `- run: echo '"${CPU_PIN[@]}" scripts/check.sh all'` trims to a line
/// starting with `- run: echo`, so it is rejected. A `contains` check would
/// accept it — mentioning the pinned command is not running it.
///
/// Comment stripping is WHOLE-LINE only (drop lines whose first non-space
/// character is `#`), and is applied only AFTER the splitter has used
/// indentation. A mid-line `#` is not reliably a comment in YAML, so a
/// stripper that assumed it was would corrupt the very lines being recognised
/// — `- run: echo "a#b"` is one value, not a command plus a comment.
fn recognise_pinned_sequential_job(workflow: &str) -> Result<String, String> {
    let name_line = format!("name: {SEQUENTIAL_JOB_NAME}");

    let (key, body) = split_jobs(workflow)
        .into_iter()
        .find(|(_, body)| body.lines().map(str::trim).any(|l| l == name_line))
        .ok_or_else(|| {
            format!(
                "no job body contains `{name_line}` — the job is missing, \
                 renamed, or the line sits outside any job block"
            )
        })?;

    let code: Vec<&str> = body
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();

    if !code.iter().any(|l| l.contains("scripts/lib/ci-cpus.sh")) {
        return Err(format!(
            "job `{key}` does not source `scripts/lib/ci-cpus.sh` in its own \
             body — the CPU list and the `all` override both live there, and a \
             mention elsewhere in the file (another job, or a comment) does not \
             put the pin on this job"
        ));
    }

    if !code.iter().any(|l| {
        let trimmed = l.trim();
        trimmed.starts_with(PIN_TOKEN) && trimmed.contains("scripts/check.sh all")
    }) {
        return Err(format!(
            "job `{key}` has no line whose trimmed content STARTS WITH \
             `{PIN_TOKEN}` and runs `scripts/check.sh all` — the pinned \
             invocation is missing, commented out, or merely echoed"
        ));
    }

    Ok(key)
}

/// POSITIVE CONTROL. Without it a recogniser that rejected every input would
/// satisfy all four negative fixtures and still report green.
#[test]
fn recogniser_accepts_a_valid_pinned_sequential_job() {
    let workflow = ci_parity_fixture("valid.yml");
    assert_eq!(
        recognise_pinned_sequential_job(&workflow),
        Ok("sequential".to_string()),
        "valid.yml carries the job name, the ci-cpus.sh source line and a \
         command line starting with the pin token — the recogniser must accept \
         it, or every negative case below passes for the wrong reason."
    );
}

/// agy's demonstrated bypass (46-REVIEWS.md C-02). Measured against the
/// pre-46-04 guard: commenting the suite step out left it reporting
/// `1 passed`.
#[test]
fn recogniser_rejects_a_commented_out_pinned_suite_step() {
    let workflow = ci_parity_fixture("commented-out.yml");
    let err = recognise_pinned_sequential_job(&workflow)
        .expect_err("a commented-out pinned suite step must not satisfy the guard");
    assert!(
        err.contains("pinned"),
        "the error must name the missing pinned invocation. Found: {err:?}"
    );
}

/// codex's demonstrated bypass (46-REVIEWS.md C-02): the tokens are all
/// present in the file, just not in the job that has to carry them.
#[test]
fn recogniser_rejects_a_decoy_job_carrying_the_pin() {
    let workflow = ci_parity_fixture("decoy-job.yml");
    let err = recognise_pinned_sequential_job(&workflow)
        .expect_err("tokens in a DIFFERENT job must not satisfy the guard");
    assert!(
        err.contains("ci-cpus.sh") || err.contains("pinned"),
        "the error must name what the sequential job itself is missing. \
         Found: {err:?}"
    );
}

/// Mentioning the pinned command is not running it. This is the whole of the
/// starts-with rule's justification.
#[test]
fn recogniser_rejects_an_echoed_pin_command() {
    let workflow = ci_parity_fixture("echoed-command.yml");
    let err = recognise_pinned_sequential_job(&workflow)
        .expect_err("an echoed pin command must not satisfy the guard");
    assert!(
        err.contains("pinned"),
        "the error must name the missing pinned invocation. Found: {err:?}"
    );
}

/// Without the pin the job is just a fourth unpinned runner, which is the
/// exact shape 46-01 added it to escape.
#[test]
fn recogniser_rejects_an_unpinned_suite_step() {
    let workflow = ci_parity_fixture("no-pin.yml");
    let err = recognise_pinned_sequential_job(&workflow)
        .expect_err("an unpinned `scripts/check.sh all` must not satisfy the guard");
    assert!(
        err.contains("pinned"),
        "the error must name the missing pinned invocation. Found: {err:?}"
    );
}

/// The splitter must anchor to the top-level `jobs:` key. `push:` and
/// `pull_request:` sit at the same two-space indent under `on:`, which is why
/// indentation alone is not enough — and why these lines must NOT be routed
/// through `code_lines`, whose `str::trim` destroys the only signal that
/// distinguishes a top-level key from a nested one.
#[test]
fn job_splitter_excludes_on_block_keys() {
    let workflow = ci_parity_fixture("valid.yml");
    let keys: Vec<String> = split_jobs(&workflow).into_iter().map(|(k, _)| k).collect();
    assert_eq!(
        keys,
        vec!["test".to_string(), "sequential".to_string()],
        "valid.yml has exactly two jobs; `push` and `pull_request` are `on:` \
         keys. Got: {keys:?}"
    );
}

/// The same assertion against the live workflow, pinned to the exact key list
/// rather than to a count. Measured before 46-04: the old splitter returned
/// six keys — `push`, `pull_request`, `test`, `clippy`, `fmt`, `sequential` —
/// for four real jobs, so `assert!(jobs.len() >= 4)` was satisfiable by two
/// non-jobs.
#[test]
fn job_splitter_finds_exactly_the_live_ci_jobs() {
    let workflow = read(&repo_root().join(".github/workflows/ci.yml"));
    let keys: Vec<String> = split_jobs(&workflow).into_iter().map(|(k, _)| k).collect();
    assert_eq!(
        keys,
        LIVE_CI_JOB_KEYS
            .iter()
            .map(|k| k.to_string())
            .collect::<Vec<_>>(),
        "the splitter must return exactly the six real jobs. Got: {keys:?}"
    );
}

// ---------------------------------------------------------------------------
// 46-04 / 46-REVIEWS.md C-03: the pinned-vs-unpinned comparison is a DECISION,
// and the decision is testable because the decider does not measure.
//
// `scripts/assert-cpu-pin.sh <cpu_list> <unpinned_nproc> <pinned_nproc>` takes
// the three values as arguments; the CI step does the real `nproc`/pin
// measuring and hands them over. That split is the whole point: a decider
// embedded in `ci.yml` can only ever be observed on a runner that happens to
// disagree with itself, so its failing direction would never run. Here every
// branch runs on every developer's machine.
// ---------------------------------------------------------------------------

/// Run the decider and return `(exit code, stdout, stderr)`. Invoked directly
/// rather than through `bash <path>`, so a lost exec bit fails here instead of
/// in CI.
fn run_assert_cpu_pin(args: &[&str]) -> (Option<i32>, String, String) {
    let root = repo_root();
    let path = root.join("scripts/assert-cpu-pin.sh");
    assert!(
        path.is_file(),
        "{} must exist — it is the decider the `Sequential 2-CPU check` job's \
         load-shape step calls instead of echoing (46-REVIEWS.md C-03).",
        path.display()
    );
    let out = std::process::Command::new(&path)
        .args(args)
        .current_dir(&root)
        .output()
        .unwrap_or_else(|e| {
            panic!(
                "run {} {args:?}: {e} (is the exec bit set?)",
                path.display()
            )
        });
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The ordinary CI case: 4 visible CPUs unpinned, 2 under the pin.
#[test]
fn assert_cpu_pin_passes_when_the_pin_narrowed_the_core_count() {
    let (code, stdout, stderr) = run_assert_cpu_pin(&["0,1", "4", "2"]);
    assert_eq!(code, Some(0), "stdout: {stdout:?}\nstderr: {stderr:?}");
    assert!(
        stdout.contains("PASSED"),
        "a silent pass is indistinguishable from a silent skip in a job log. \
         stdout: {stdout:?}"
    );
    assert!(
        stdout.contains('4') && stdout.contains('2'),
        "the pass message must name both counts. stdout: {stdout:?}"
    );
}

/// **The C-03 failing direction.** The entire finding is that before this
/// script existed there was no command in the repository that could produce
/// this outcome: the step echoed the two counts and exited 0 whether or not
/// they differed.
#[test]
fn assert_cpu_pin_fails_when_the_pin_did_not_narrow_the_core_count() {
    let (code, stdout, stderr) = run_assert_cpu_pin(&["0,1", "4", "4"]);
    assert_ne!(
        code,
        Some(0),
        "the pin visibly failed to narrow anything and the decider still \
         exited 0 — that is C-03 unfixed. stdout: {stdout:?}\nstderr: {stderr:?}"
    );
    assert!(
        stderr.contains("did not narrow"),
        "the failure must say what went wrong on stderr. stderr: {stderr:?}"
    );
    assert!(
        stderr.contains('4'),
        "the failure must name the counts it compared. stderr: {stderr:?}"
    );
}

/// Without this skip the C-03 fix would contradict C-06: under
/// `DEVFLOW_CI_CPUS=all` there is no pin, so there is nothing to narrow.
#[test]
fn assert_cpu_pin_skips_and_says_why_for_the_all_override() {
    let (code, stdout, stderr) = run_assert_cpu_pin(&["all", "4", "4"]);
    assert_eq!(code, Some(0), "stdout: {stdout:?}\nstderr: {stderr:?}");
    assert!(
        stdout.contains("SKIPPED") && stdout.contains("all"),
        "a SILENT skip reads as a pass to anyone scanning the job log, which is \
         the C-03 defect wearing a different hat. stdout: {stdout:?}"
    );
}

/// A 2-CPU pin cannot narrow a 2-CPU machine, so a failure here would be an
/// artefact of the host rather than a fact about the pin.
#[test]
fn assert_cpu_pin_skips_and_says_why_on_a_two_cpu_host() {
    let (code, stdout, stderr) = run_assert_cpu_pin(&["0,1", "2", "2"]);
    assert_eq!(code, Some(0), "stdout: {stdout:?}\nstderr: {stderr:?}");
    assert!(
        stdout.contains("SKIPPED") && stdout.contains('2'),
        "the skip must name the 2-CPU host as its reason. stdout: {stdout:?}"
    );
}

/// A decider invoked wrongly must say so rather than silently deciding.
#[test]
fn assert_cpu_pin_rejects_a_wrong_argument_count() {
    let (code, stdout, stderr) = run_assert_cpu_pin(&["0,1", "4"]);
    assert_ne!(code, Some(0), "stdout: {stdout:?}\nstderr: {stderr:?}");
    assert!(
        stderr.contains("usage") || stderr.contains("Usage"),
        "a wrong argument count must print usage. stderr: {stderr:?}"
    );
}

/// Guarded explicitly so bad input reads as bad input. Left to `[ ... -lt ... ]`
/// it would die under `set -e` with "integer expression expected", which reads
/// as a broken script rather than as a bad argument.
#[test]
fn assert_cpu_pin_rejects_a_non_numeric_count() {
    let (code, stdout, stderr) = run_assert_cpu_pin(&["0,1", "four", "2"]);
    assert_ne!(code, Some(0), "stdout: {stdout:?}\nstderr: {stderr:?}");
    assert!(
        stderr.contains("four"),
        "the error must quote the offending argument. stderr: {stderr:?}"
    );
    assert!(
        !stderr.contains("integer expression expected"),
        "bad input must be rejected explicitly, not by letting `[` error out — \
         that message reads as a broken script. stderr: {stderr:?}"
    );
}

/// The decider is only worth anything if CI calls it. Without this, the script
/// could be perfect and the workflow could still be echoing.
#[test]
fn ci_workflow_calls_the_cpu_pin_decider_instead_of_echoing() {
    let path = repo_root().join(".github/workflows/ci.yml");
    let workflow = read(&path);
    let (_, body) = split_jobs(&workflow)
        .into_iter()
        .find(|(k, _)| k == "sequential")
        .expect("the `sequential` job must exist");

    let calls: Vec<&str> = body
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter(|l| l.contains("scripts/assert-cpu-pin.sh"))
        .collect();
    assert!(
        !calls.is_empty(),
        "the `sequential` job must invoke scripts/assert-cpu-pin.sh in its own \
         body. Echoing the two counts under a comment calling one the negative \
         control for the other is what 46-REVIEWS.md C-03 found: three bare \
         `echo`s that always exit 0. Documenting a gate is not implementing one."
    );
}

/// The code lines of devcontainer.yml's `runCmd: |` block, as [`code_lines`] trims them.
fn runcmd_code_lines(workflow: &str) -> Vec<&str> {
    let mut lines = workflow.lines();
    let Some(header) = lines.by_ref().find(|l| l.trim_start() == "runCmd: |") else {
        return Vec::new();
    };
    let block_indent = header.len() - header.trim_start().len();
    lines
        .filter(|l| !l.trim().is_empty())
        .take_while(|l| l.len() - l.trim_start().len() > block_indent)
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .collect()
}

/// Whether runCmd exports `DEVFLOW_E2E_POLL_BUDGET_SECS` before it runs `scripts/check.sh all`.
fn devcontainer_sets_poll_budget(workflow: &str) -> bool {
    let lines = runcmd_code_lines(workflow);
    let export = lines
        .iter()
        .position(|l| l.starts_with("export DEVFLOW_E2E_POLL_BUDGET_SECS="));
    let check = lines
        .iter()
        .position(|l| l.contains("scripts/check.sh all"));
    matches!((export, check), (Some(export), Some(check)) if export < check)
}

/// Whether the container gate's run passes `-e DEVFLOW_E2E_POLL_BUDGET_SECS=`.
fn container_gate_passes_poll_budget(script: &str) -> bool {
    code_lines(script)
        .iter()
        .any(|l| l.starts_with("-e DEVFLOW_E2E_POLL_BUDGET_SECS="))
}

/// The devcontainer job's runCmd before #301's budget was added.
const RUNCMD_WITHOUT_BUDGET: &str = "          runCmd: |
            set -e
            git config --global --add safe.directory \"$PWD\"
            scripts/check.sh all
";

/// check-in-container.sh's run before #301's budget was added.
const CONTAINER_RUN_WITHOUT_BUDGET: &str = "exec \"${DOCKER[@]}\" run --rm -t \\
    -w /workspace \\
    -e CARGO_TARGET_DIR=/ctarget \\
    -e CARGO_TERM_COLOR=always \\
    \"$IMAGE\" \\
    \"${CPU_PIN[@]}\" scripts/check.sh \"$TARGET\"
";

/// #301: the devcontainer job and the local container gate see no `CI`, so both set
/// phase7_cli's polling budget explicitly.
#[test]
fn both_container_gates_set_the_e2e_poll_budget() {
    let root = repo_root();
    let workflow = read(&root.join(".github/workflows/devcontainer.yml"));
    let script = read(&root.join("scripts/check-in-container.sh"));
    assert!(
        devcontainer_sets_poll_budget(&workflow),
        "the devcontainer job does not set the e2e poll budget"
    );
    assert!(
        container_gate_passes_poll_budget(&script),
        "the container gate does not pass the e2e poll budget"
    );
    assert!(
        !devcontainer_sets_poll_budget(RUNCMD_WITHOUT_BUDGET)
            && !container_gate_passes_poll_budget(CONTAINER_RUN_WITHOUT_BUDGET),
        "planted control: a gate without the budget passed the check"
    );
}

/// Leading spaces on a raw workflow line.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Decide whether a workflow's `push:` trigger runs only for `main` and
/// `develop` (54.5 D-01, #263). A bare `push:` runs CI for every branch push,
/// so a feature branch with an open PR runs each workflow twice per commit:
/// once for `push`, once for `pull_request`.
///
/// Anchored like [`split_jobs`], on RAW lines: the column-0 `on:` block, its
/// indent-2 `push:` key, and an indent-4 `branches: [...]` line inside that
/// key. The `push:` mapping ends at the next line indented 2 or less, so a
/// `branches:` under `pull_request:` can never satisfy this check.
fn recognise_trunk_push_filter(workflow: &str) -> Result<(), String> {
    let mut lines = workflow
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
    if !lines.any(|l| l.trim_end() == "on:") {
        return Err("the workflow has no column-0 `on:` block".to_string());
    }
    let on_block: Vec<&str> = lines.take_while(|l| indent(l) > 0).collect();
    let mut from_push = on_block
        .into_iter()
        .skip_while(|l| l.trim_end() != "  push:");
    if from_push.next().is_none() {
        return Err("the `on:` block has no `push:` trigger".to_string());
    }
    let list = from_push
        .take_while(|l| indent(l) > 2)
        .find_map(|l| l.strip_prefix("    branches:"))
        .ok_or_else(|| {
            "the `push:` trigger has no `branches:` filter, so every branch push runs \
             this workflow (#263)"
                .to_string()
        })?
        .trim();
    let Some(inner) = list.strip_prefix('[').and_then(|l| l.strip_suffix(']')) else {
        return Err(format!(
            "the `push:` branch filter {list:?} is not a `[...]` list"
        ));
    };
    let mut names: Vec<&str> = inner
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    if names.is_empty() {
        return Err("the `push:` branch list names no branch".to_string());
    }
    let extra: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| !matches!(*n, "main" | "develop"))
        .collect();
    if !extra.is_empty() {
        return Err(format!(
            "the `push:` branch list names {extra:?} besides main and develop"
        ));
    }
    names.sort_unstable();
    if names != ["develop", "main"] {
        return Err(format!(
            "the `push:` branch list must name main and develop once each, found {names:?}"
        ));
    }
    Ok(())
}

/// The workflows whose `push:` trigger must be filtered to the trunk branches.
/// `scheduled-deps.yml` has no `push:` trigger and is deliberately absent (D-03).
const TRUNK_PUSH_WORKFLOWS: [&str; 2] = [
    ".github/workflows/ci.yml",
    ".github/workflows/devcontainer.yml",
];

/// An `on:` block whose `push:` names `branch_list`, with a filtered
/// `pull_request:` after it and a minimal job, for the recogniser's edge cases.
fn workflow_with_push_branches(branch_list: &str) -> String {
    format!(
        "name: Fixture CI\n\non:\n  push:\n    branches: {branch_list}\n  pull_request:\n    \
         branches: [main, develop]\n\njobs:\n  test:\n    name: Test\n    runs-on: ubuntu-24.04\n"
    )
}

#[test]
fn ci_and_devcontainer_push_triggers_are_filtered_to_main_and_develop() {
    let root = repo_root();
    for workflow in TRUNK_PUSH_WORKFLOWS {
        if let Err(why) = recognise_trunk_push_filter(&read(&root.join(workflow))) {
            panic!("{workflow}: {why}");
        }
    }
}

#[test]
fn push_filter_recogniser_rejects_a_bare_push() {
    let why = recognise_trunk_push_filter(&ci_parity_fixture("unfiltered-push.yml"))
        .expect_err("a bare `push:` must be rejected");
    assert!(
        why.contains("no `branches:` filter"),
        "wrong rejection: {why}"
    );
}

#[test]
fn push_filter_recogniser_rejects_an_empty_branch_list() {
    let why = recognise_trunk_push_filter(&workflow_with_push_branches("[]"))
        .expect_err("an empty `push:` branch list must be rejected");
    assert!(why.contains("names no branch"), "wrong rejection: {why}");
}

#[test]
fn push_filter_recogniser_rejects_a_branch_besides_main_and_develop() {
    let why = recognise_trunk_push_filter(&workflow_with_push_branches("[main, develop, release]"))
        .expect_err("a third `push:` branch must be rejected");
    assert!(why.contains("release"), "wrong rejection: {why}");
}

#[test]
fn push_filter_recogniser_accepts_the_two_branches_in_either_order() {
    let verdict = recognise_trunk_push_filter(&workflow_with_push_branches("[develop, main]"));
    assert_eq!(
        verdict,
        Ok(()),
        "`[develop, main]` must pass like `[main, develop]`"
    );
}

/// Every job's `name:` value in `workflow`: the first indent-4 `name:` line
/// of each body [`split_jobs`] returns, trimmed of quotes. Step names sit
/// deeper (`      - name:`) and never match.
fn job_names(workflow: &str) -> Vec<String> {
    split_jobs(workflow)
        .into_iter()
        .filter_map(|(_, body)| {
            body.lines()
                .find_map(|l| l.strip_prefix("    name:"))
                .map(|v| v.trim().trim_matches(['"', '\'']).to_string())
        })
        .collect()
}

/// A required context that names no job never reports, so every merge to
/// that branch wedges; one that names two jobs is ambiguous (T-54.5-01).
#[test]
fn every_required_status_context_names_exactly_one_live_job() {
    let planted = "jobs:\n  a:\n    name: Twin\n  b:\n    name: \"Twin\"\n";
    let twins = job_names(planted).iter().filter(|n| *n == "Twin").count();
    assert_eq!(
        twins, 2,
        "planted control: two jobs sharing a name must count twice"
    );

    let root = repo_root();
    let mut names = job_names(&read(&root.join(".github/workflows/ci.yml")));
    names.extend(job_names(&read(
        &root.join(".github/workflows/devcontainer.yml"),
    )));
    for context in REQUIRED_STATUS_CONTEXTS {
        let found = names.iter().filter(|n| *n == context).count();
        assert_eq!(
            found, 1,
            "required status context `{context}` must name exactly one job across ci.yml and \
             devcontainer.yml; found {found} in {names:?}"
        );
    }
}

/// The single pin site for cargo-nextest (54.5 D-09).
const NEXTEST_INSTALLER: &str = "scripts/install-nextest.sh";

/// Code lines of `source` that re-pin cargo-nextest outside the installer:
/// any line holding the pinned version, or a `cargo install` of cargo-nextest.
fn retyped_nextest_pins<'a>(source: &'a str, version: &str) -> Vec<&'a str> {
    code_lines(source)
        .into_iter()
        .filter(|l| {
            l.contains(version) || (l.contains("cargo install") && l.contains("cargo-nextest"))
        })
        .collect()
}

/// cargo-nextest's version and release digest must have exactly ONE definition
/// site, `scripts/install-nextest.sh` (54.5 D-09), and every gate path must run
/// it: CI's `test`, `sequential` and `service` jobs, the devcontainer runCmd
/// and the local container gate. Modelled on
/// `cpu_pin_has_exactly_one_definition_site`: a second pin lets the gate paths
/// run different runners while each reports green, and a `cargo install` of
/// the same version skips the checksum the installer checks.
///
/// The version is read from the installer's assignment, never re-typed here,
/// so bumping it does not need this test to change.
#[test]
fn nextest_pin_has_exactly_one_definition_site() {
    let root = repo_root();

    // Planted control first: an inline install of the pinned version must be
    // reported, or an empty result below proves nothing.
    let planted = "      - run: cargo install --locked cargo-nextest --version 0.9.152\n";
    assert_eq!(
        retyped_nextest_pins(planted, "0.9.152"),
        vec!["- run: cargo install --locked cargo-nextest --version 0.9.152"],
        "planted control: an inline `cargo install` of cargo-nextest was not \
         reported as a retyped pin"
    );

    // (a) The installer pins the version and the digest exactly once each.
    let installer_path = root.join(NEXTEST_INSTALLER);
    let installer = read(&installer_path);
    let assignments = |key: &str| -> Vec<&str> {
        code_lines(&installer)
            .into_iter()
            .filter(|l| l.starts_with(key))
            .collect()
    };
    let versions = assignments("NEXTEST_VERSION=");
    assert_eq!(
        versions.len(),
        1,
        "{} must contain exactly one `NEXTEST_VERSION=` line, the single pin \
         site for cargo-nextest (54.5 D-09). Found: {versions:?}",
        installer_path.display()
    );
    let digests = assignments("NEXTEST_SHA256=");
    assert_eq!(
        digests.len(),
        1,
        "{} must contain exactly one `NEXTEST_SHA256=` line: the release digest \
         checked before extraction. Found: {digests:?}",
        installer_path.display()
    );
    let version = versions[0].trim_start_matches("NEXTEST_VERSION=");
    assert!(
        !version.is_empty(),
        "{}: `NEXTEST_VERSION=` has no value",
        installer_path.display()
    );

    // (b) No other gate file re-types the version or installs nextest itself.
    for rel in [
        ".github/workflows/ci.yml",
        ".github/workflows/devcontainer.yml",
        "scripts/check-in-container.sh",
        "scripts/check.sh",
    ] {
        let source = read(&root.join(rel));
        let retyped = retyped_nextest_pins(&source, version);
        assert!(
            retyped.is_empty(),
            "{rel} re-pins cargo-nextest (version {version} or a `cargo install` \
             of it) outside {NEXTEST_INSTALLER}, the single pin site (54.5 D-09). \
             Found: {retyped:?}"
        );
    }

    // (c) Every gate path runs the installer.
    let ci = read(&root.join(".github/workflows/ci.yml"));
    let jobs = split_jobs(&ci);
    for key in ["test", "sequential", "service"] {
        let body = &jobs
            .iter()
            .find(|(k, _)| k == key)
            .unwrap_or_else(|| panic!("ci.yml has no `{key}` job"))
            .1;
        assert!(
            code_lines(body)
                .iter()
                .any(|l| l.contains(NEXTEST_INSTALLER)),
            "ci.yml job `{key}` runs the gate but never runs {NEXTEST_INSTALLER}, \
             so its cargo-nextest is unpinned or missing"
        );
    }
    let devcontainer = read(&root.join(".github/workflows/devcontainer.yml"));
    assert!(
        runcmd_code_lines(&devcontainer)
            .iter()
            .any(|l| l.contains(NEXTEST_INSTALLER)),
        "devcontainer.yml's runCmd never runs {NEXTEST_INSTALLER} before \
         scripts/check.sh all"
    );
    let gate = read(&root.join("scripts/check-in-container.sh"));
    assert!(
        code_lines(&gate)
            .iter()
            .any(|l| l.contains(NEXTEST_INSTALLER)),
        "scripts/check-in-container.sh never runs {NEXTEST_INSTALLER} in the container"
    );
}
