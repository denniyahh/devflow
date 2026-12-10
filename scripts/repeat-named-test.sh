#!/bin/sh
# Repeat one named test N times under the runner that failed (52.1 D-08), and
# count each run by the named test's own result (54.5 D-15, R1-C5).
#
#   nextest    cargo nextest run TARGET --no-fail-fast -E 'test(=NAME)', or
#              -E FILTERSET when one is given (several tests, as in #333's
#              recipe). Result lines are nextest's reporter lines, which it
#              writes to stderr: `PASS [time] <binary-id> NAME` for a pass, and
#              FAIL, TIMEOUT, LEAK-FAIL, ABORT or a SIG... word as the first
#              field for a failure. `--no-fail-fast` keeps a sibling that fails
#              first from stopping nextest before the named test starts.
#   inprocess  cargo test TARGET, unfiltered, so the test shares its process
#              with its siblings (the races of 999.221, 999.222 and 999.232
#              need them). Result lines are libtest's `test NAME ... ok` and
#              `test NAME ... FAILED`.
#   direct     TARGET is a built test binary, run as `TARGET --exact NAME`;
#              libtest result lines as in inprocess.
#
# Each run is classified from its log, not from the runner's exit code: a
# sibling's failure fails the runner but is not the named test's failure.
#   pass          exactly one pass line for NAME and no failure line for it,
#                 whatever the exit code; a failure line for another test is a
#                 sibling failure, tallied apart.
#   named-fail    any failure line for NAME.
#   runner-error  anything else: no result line for NAME (build error, runner
#                 crash, renamed test) or two pass lines.
# It prints one `run <i>: <ms> ms <class>` line per run, with
# ` (+S sibling failures: <name>, ...)` when siblings failed, then
# `passed X of N` and `named failures F; sibling failures S; runner errors E`,
# and exits 0 only when F and E are both 0.
#
# NAME is the full path as the runner prints it. FILTERSET and RUNNER-ARGS are
# optional (`-` for none); RUNNER-ARGS (e.g. `--test-threads 16`) go to
# `cargo nextest run` only. REPEAT_KEEP_DIR, when set, receives a copy of each
# named-fail and runner-error log, and of each run with a sibling failure.
# Per-run times come from the monotonic clock in /proc/uptime, so a clock
# adjustment cannot make a time negative; its 10 ms steps make each time a
# multiple of 10 ms. Linux only: without a readable /proc/uptime it refuses. The work dir honours TMPDIR. N passes bound
# nothing about a rate: report them as N runs.
set -eu

usage() {
    echo "usage: scripts/repeat-named-test.sh nextest|inprocess|direct '<target>' <test name> <count> ['<filterset>'|-] ['<runner args>'|-]" >&2
    exit 2
}

[ "$#" -ge 4 ] && [ "$#" -le 6 ] || usage
mode=$1
target=$2
name=$3
count=$4
filterset=${5:--}
runner_args=${6:--}
case "$mode" in
    nextest | inprocess | direct) ;;
    *) usage ;;
esac
case "$count" in
    '' | *[!0-9]*) usage ;;
esac
[ "$count" -ge 1 ] || usage
if [ "$mode" != nextest ]; then
    if [ "$filterset" != - ]; then
        echo "a filterset ('$filterset') applies to nextest mode only, not $mode" >&2
        exit 2
    fi
    if [ "$runner_args" != - ]; then
        echo "runner arguments ('$runner_args') apply to nextest mode only, not $mode" >&2
        exit 2
    fi
fi
[ "$filterset" != - ] || filterset="test(=$name)"
[ "$runner_args" != - ] || runner_args=
[ -r /proc/uptime ] || {
    echo "per-run times need the monotonic clock in /proc/uptime, which is not readable" >&2
    exit 2
}

workdir=$(mktemp -d)
trap 'rm -rf "$workdir"' EXIT
trap 'exit 130' INT TERM

# Runs the test once into $1, the log path; returns the runner's exit code.
run_runner() {
    # $target and $runner_args are split on purpose: each holds several arguments.
    # shellcheck disable=SC2086
    case "$mode" in
        nextest)
            cargo nextest run $target --no-tests=fail --no-fail-fast --retries 0 \
                --status-level pass --final-status-level none --color never \
                $runner_args -E "$filterset" >"$1" 2>&1
            ;;
        inprocess) cargo test $target >"$1" 2>&1 ;;
        direct) "$target" --exact "$name" >"$1" 2>&1 ;;
    esac
}

# Centiseconds since boot, from the monotonic clock. %.0f, not %d: mawk
# clamps %d at 2^31 - 1.
now_cs() {
    awk '{ printf "%.0f\n", $1 * 100 }' /proc/uptime
}

# Prints `<passes> <named failures> <sibling failures> [<sibling>,...]`
# counted in log $1.
count_results() {
    if [ "$mode" = nextest ]; then
        awk -v n="$name" '
            $1 == "PASS" && $NF == n { p++ }
            $1 ~ /^(FAIL|TIMEOUT|LEAK-FAIL|ABORT|SIG[A-Z]+)$/ {
                if ($NF == n) f++; else { s++; names = names (s > 1 ? "," : "") $NF }
            }
            END { print p + 0, f + 0, s + 0, names }' "$1"
    else
        awk -v n="$name" '
            $0 == "test " n " ... ok" { p++ }
            /^test .* \.\.\. FAILED$/ {
                if ($0 == "test " n " ... FAILED") f++; else { s++; names = names (s > 1 ? "," : "") $2 }
            }
            END { print p + 0, f + 0, s + 0, names }' "$1"
    fi
}

# Shows a failed run's log tail on stderr and keeps the log when asked.
report_log() {
    tail -n 20 "$2" >&2
    keep_log "$1" "$2"
}

# Keeps run $1's log $2 in REPEAT_KEEP_DIR when it is set; a copy that fails
# is reported and the loop goes on.
keep_log() {
    if [ -n "${REPEAT_KEEP_DIR:-}" ]; then
        { mkdir -p "$REPEAT_KEEP_DIR" && cp "$2" "$REPEAT_KEEP_DIR/run-$1.log"; } ||
            echo "run $1: could not keep its log in $REPEAT_KEEP_DIR" >&2
    fi
}

passed=0
named_failures=0
sibling_failures=0
runner_errors=0
run=1
while [ "$run" -le "$count" ]; do
    log="$workdir/run-$run.log"
    start=$(now_cs)
    if run_runner "$log"; then rc=0; else rc=$?; fi
    elapsed_ms=$((($(now_cs) - start) * 10))
    # shellcheck disable=SC2046  # three counts and the sibling names, split on purpose
    set -- $(count_results "$log")
    passes=$1 fails=$2 siblings=$3 sibling_names=${4:-}
    sibling_failures=$((sibling_failures + siblings))
    if [ "$fails" -gt 0 ]; then
        class=named-fail
        named_failures=$((named_failures + 1))
        echo "run $run: named test $name failed; runner exited $rc" >&2
        report_log "$run" "$log"
    elif [ "$passes" -eq 1 ]; then
        class=pass
        passed=$((passed + 1))
    else
        class=runner-error
        runner_errors=$((runner_errors + 1))
        echo "run $run: named test $name matched $passes times; runner exited $rc" >&2
        report_log "$run" "$log"
    fi
    if [ "$siblings" -gt 0 ]; then
        [ "$class" != pass ] || keep_log "$run" "$log"
        echo "run $run: $elapsed_ms ms $class (+$siblings sibling failures: $(echo "$sibling_names" | sed 's/,/, /g'))"
    else
        echo "run $run: $elapsed_ms ms $class"
    fi
    run=$((run + 1))
done
echo "passed $passed of $count"
echo "named failures $named_failures; sibling failures $sibling_failures; runner errors $runner_errors"
[ "$named_failures" -eq 0 ] && [ "$runner_errors" -eq 0 ] || exit 1
