#!/usr/bin/env bash
# One counted, loaded, pinned, wall-time-capped flake loop (54.5 D-15, D-16).
#
#   scripts/flake-loop.sh <load-package> <nextest|inprocess|direct> '<target>' <name> <count> ['<filterset>'|- ['<runner-args>'|-]]
#
# It runs scripts/repeat-named-test.sh (which counts each run by the named
# test's own result) under the CPU pin of scripts/lib/ci-cpus.sh, while a load,
# `cargo nextest run -p <load-package> --no-fail-fast --retries 0` repeated
# under the same pin, keeps the CPUs busy.
#
# The wall-time cap, FLAKE_MAX_SECONDS, starts at this script's first step and
# covers the prebuilds and the load start as well as the loop, so a stalled
# setup cannot outrun it (R1-C8). Prebuilds get the build target only; runner
# arguments such as `--test-threads 16` go to `cargo nextest run` only, since
# `cargo test --no-run` refuses them (R1-C6).
#
# Setup, load and loop each run in their own session. On every exit path each
# session gets TERM, then KILL after 10 s, and a survivor fails the run.
#
# Environment:
#   FLAKE_SCRATCH          required: an absolute existing directory
#   FLAKE_MAX_SECONDS      required: the wall-time cap, a positive integer
#   FLAKE_RUN_DIR          the run directory (absolute; created; must be empty);
#                          default: a new directory under FLAKE_SCRATCH
#   FLAKE_LOAD_TARGET_DIR  the load's CARGO_TARGET_DIR (default
#                          $FLAKE_SCRATCH/load-target), apart from the loop's
#   DEVFLOW_CI_CPUS        the CPU pin, read by scripts/lib/ci-cpus.sh
#
# The run directory's `result` file holds one line:
#   passed X of N; named failures F; sibling failures S; runner errors E
#   capped during setup
#   capped after I of N; passed X; named failures F; sibling failures S; runner errors E
#   interrupted during setup
#   interrupted after I of N; passed X; named failures F; sibling failures S; runner errors E
#   harness failure <code>
# Exit codes: 0 the named test passed every run; 1 a named failure or runner
# error; 2 refused (usage or environment); 3 harness failure (dead load,
# setup failure, a survivor); 4 wall-time cap; 130 interrupted.
set -euo pipefail

start_epoch=$(date +%s)

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

usage() {
    echo "usage: scripts/flake-loop.sh <load-package> <nextest|inprocess|direct> '<target>' <name> <count> ['<filterset>'|- ['<runner-args>'|-]]" >&2
    exit 2
}

refuse() {
    echo "flake-loop: $*" >&2
    exit 2
}

[ "$#" -ge 5 ] && [ "$#" -le 7 ] || usage
load_package=$1
mode=$2
target=$3
name=$4
count=$5
filterset=${6:--}
runner_args=${7:--}
case "$mode" in
    nextest | inprocess | direct) ;;
    *) usage ;;
esac
if ! [[ "$count" =~ ^[0-9]+$ ]] || ((10#$count == 0)); then usage; fi

[[ "${FLAKE_SCRATCH:-}" == /* && -d "${FLAKE_SCRATCH:-}" ]] ||
    refuse "FLAKE_SCRATCH must name an absolute existing directory (got '${FLAKE_SCRATCH:-}')"
if ! [[ "${FLAKE_MAX_SECONDS:-}" =~ ^[0-9]+$ ]] || ((10#$FLAKE_MAX_SECONDS == 0)); then
    refuse "FLAKE_MAX_SECONDS must be a positive integer number of seconds (got '${FLAKE_MAX_SECONDS:-}')"
fi
max_seconds=$((10#$FLAKE_MAX_SECONDS))
deadline=$((start_epoch + max_seconds))
if [ "$mode" = direct ] && [ ! -x "$target" ]; then
    refuse "direct mode needs an existing test binary (got '$target')"
fi
for tool in setsid date awk; do
    command -v "$tool" >/dev/null || refuse "$tool is not on PATH"
done

# A harness failure before the run directory exists: no result file to write.
setup_failure() {
    echo "flake-loop: $*" >&2
    exit 3
}

if [ -n "${FLAKE_RUN_DIR:-}" ]; then
    [[ "$FLAKE_RUN_DIR" == /* ]] || refuse "FLAKE_RUN_DIR must be absolute (got '$FLAKE_RUN_DIR')"
    mkdir -p "$FLAKE_RUN_DIR" || setup_failure "cannot create FLAKE_RUN_DIR $FLAKE_RUN_DIR"
    run_dir_files=$(ls -A "$FLAKE_RUN_DIR") || setup_failure "cannot list FLAKE_RUN_DIR $FLAKE_RUN_DIR"
    [ -z "$run_dir_files" ] || refuse "FLAKE_RUN_DIR $FLAKE_RUN_DIR already holds files"
    run_dir=$FLAKE_RUN_DIR
else
    run_dir="$FLAKE_SCRATCH/${name//[^A-Za-z0-9_.-]/_}-$(date -u +%Y%m%dT%H%M%SZ)-$$"
    mkdir "$run_dir" || setup_failure "cannot create the run directory $run_dir"
fi
load_target=${FLAKE_LOAD_TARGET_DIR:-$FLAKE_SCRATCH/load-target}
mkdir -p "$run_dir/kept" "$run_dir/tmp" || setup_failure "cannot create $run_dir/kept and $run_dir/tmp"

# shellcheck source=scripts/lib/ci-cpus.sh
source "$script_dir/lib/ci-cpus.sh"
cpu_pin_prefix

labels=()
stage=setup

# start_group <label> <stdout> <stderr> <command...>: runs the command in a new
# session; its leader pid lands in $run_dir/<label>.pid.
start_group() {
    local label=$1 out=$2 err=$3
    shift 3
    labels+=("$label")
    # shellcheck disable=SC2016  # $$ and $@ expand in the new session's shell
    setsid -w bash -c 'echo "$$" > "$0"; exec "$@"' "$run_dir/$label.pid" "$@" \
        </dev/null >"$out" 2>"$err" &
    printf -v "wrapper_$label" '%s' "$!"
    while [ ! -s "$run_dir/$label.pid" ] && kill -0 "$!" 2>/dev/null; do sleep 0.05; done
}

group_pid() {
    cat "$run_dir/$1.pid"
}

# Prints `pid comm` for every non-zombie process in session or group $1. cat
# reads every /proc/<pid>/stat and skips one that ends mid-scan (an awk reading
# the files itself stops at the first such read error and would report a live
# session as empty).
live_members() {
    cat /proc/[0-9]*/stat 2>/dev/null | awk -v id="$1" '
        {
            n = split($0, part, "[)] ")
            split(part[n], field, " ")
            if (field[1] != "Z" && (field[3] == id || field[4] == id)) {
                print $1, substr(part[1], index(part[1], "(") + 1)
            }
        }' || true
}

# Sends signal $1 to every live member of every started session.
signal_groups() {
    local label pid member
    for label in "${labels[@]}"; do
        [ -s "$run_dir/$label.pid" ] || continue
        pid=$(group_pid "$label")
        while read -r member _; do
            [ -n "$member" ] && kill "-$1" "$member" 2>/dev/null || true
        done < <(live_members "$pid")
    done
}

any_member_left() {
    local label
    for label in "${labels[@]}"; do
        [ -s "$run_dir/$label.pid" ] || continue
        [ -z "$(live_members "$(group_pid "$label")")" ] || return 0
    done
    return 1
}

# Stops every started session: TERM, up to 10 s, then KILL. Fails naming any
# survivor.
stop_groups() {
    local waited=0 label pid survivors=
    [ "${#labels[@]}" -gt 0 ] || return 0
    signal_groups TERM
    while any_member_left && [ "$waited" -lt 100 ]; do
        sleep 0.1
        waited=$((waited + 1))
    done
    if any_member_left; then
        signal_groups KILL
        sleep 0.5
    fi
    for label in "${labels[@]}"; do
        [ -s "$run_dir/$label.pid" ] || continue
        pid=$(group_pid "$label")
        survivors+=$(live_members "$pid" | sed "s/^/$label survivor: /")
    done
    wait 2>/dev/null || true
    if [ -n "$survivors" ]; then
        echo "flake-loop: processes survived TERM and KILL:" >&2
        echo "$survivors" >&2
        return 1
    fi
}

# Prints `I; passed X; named failures F; sibling failures S; runner errors E`
# from the counter's run lines so far.
tallies_so_far() {
    awk '
        /^run [0-9]+: / {
            i++
            if ($5 == "pass") p++; else if ($5 == "named-fail") f++; else if ($5 == "runner-error") e++
            if ($6 ~ /^\(\+[0-9]+$/) s += substr($6, 3)
        }
        END { printf "%d; passed %d; named failures %d; sibling failures %d; runner errors %d\n", i, p, f, s, e }
    ' "$run_dir/loop.out" 2>/dev/null || echo "0; passed 0; named failures 0; sibling failures 0; runner errors 0"
}

# Prints min/median/max per-run time and the load's iteration count.
print_stats() {
    touch "$run_dir/loop.out"
    awk '/^run [0-9]+: / { print $3 }' "$run_dir/loop.out" | sort -n | awk '
        { t[NR] = $1 }
        END {
            if (NR == 0) { print "per-run time: no runs"; exit }
            m = (NR % 2) ? t[(NR + 1) / 2] : (t[NR / 2] + t[NR / 2 + 1]) / 2
            printf "per-run time: min %d ms, median %d ms, max %d ms\n", t[1], m, t[NR]
        }'
    echo "load iterations: $(grep -c '^load iteration ' "$run_dir/load.log" 2>/dev/null || true)"
}

# finish <exit code> <result line> [message]: stops every session, writes
# `result`, prints the summary and exits.
finish() {
    local code=$1 result=$2
    # A second TERM (timeout(1) signals its child and then the child's group)
    # must not cut the cleanup short, so INT and TERM are ignored from here.
    trap - EXIT
    trap '' INT TERM
    # The exit code is chosen above; a failing step below must not replace it.
    set +e
    [ -z "${3:-}" ] || echo "flake-loop: $3" >&2
    if ! stop_groups; then
        code=3
        result="harness failure 3"
    fi
    echo "$result" >"$run_dir/result"
    echo "run directory: $run_dir"
    echo "result: $result"
    print_stats
    exit "$code"
}

# shellcheck disable=SC2329  # invoked by the INT/TERM trap
on_signal() {
    trap '' INT TERM
    if [ "$stage" = setup ]; then
        finish 130 "interrupted during setup" "interrupted during setup"
    fi
    local tallies
    tallies=$(tallies_so_far)
    finish 130 "interrupted after ${tallies%%;*} of $count;${tallies#*;}" "interrupted"
}

on_cap() {
    if [ "$stage" = setup ]; then
        finish 4 "capped during setup" "wall-time cap of $max_seconds s reached during setup"
    fi
    local tallies
    tallies=$(tallies_so_far)
    finish 4 "capped after ${tallies%%;*} of $count;${tallies#*;}" \
        "wall-time cap of $max_seconds s reached after ${tallies%%;*} of $count runs"
}

# shellcheck disable=SC2329  # invoked by the EXIT trap
on_unexpected_exit() {
    finish 3 "harness failure $1" "stopped by an unexpected error (exit $1)"
}

trap 'on_unexpected_exit "$?"' EXIT
trap on_signal INT TERM

# wait_group <label>: waits for the session's command until the deadline;
# leaves its exit code in $group_rc. Calls on_cap at the deadline and fails the
# run if the load dies first.
wait_group() {
    local wrapper_var="wrapper_$1"
    local wrapper=${!wrapper_var}
    while kill -0 "$wrapper" 2>/dev/null; do
        [ "$(date +%s)" -lt "$deadline" ] || on_cap
        if [ "$1" = loop ] && [ -z "$(live_members "$(group_pid load)")" ]; then
            finish 3 "harness failure 3" \
                "the load died before the loop ended; see $run_dir/load.log: $(tail -n 3 "$run_dir/load.log" | tr '\n' ' ')"
        fi
        sleep 0.2
    done
    if wait "$wrapper"; then group_rc=0; else group_rc=$?; fi
}

# Setup: the loop target's prebuild (target only), then the load's prebuild in
# its own target dir. Direct mode runs an existing binary and needs none.
# shellcheck disable=SC2016  # expands in the setup session's shell
setup_script='
set -eu
if [ "$1" != direct ]; then
    # shellcheck disable=SC2086
    cargo test $2 --no-run
fi
CARGO_TARGET_DIR="$3" cargo test -p "$4" --no-run'
start_group setup "$run_dir/setup.log" "$run_dir/setup.log" \
    bash -c "$setup_script" setup "$mode" "$target" "$load_target" "$load_package"
wait_group setup
if [ "$group_rc" -ne 0 ]; then
    finish 3 "harness failure 3" "setup failed (exit $group_rc); see $run_dir/setup.log"
fi

# The load: a repeated whole-package nextest run under the pin. It stops itself
# after three consecutive iterations shorter than 5 s, so a broken load cannot
# pass for a loaded run.
# shellcheck disable=SC2016  # expands in the load session's shell
load_script='
n=0
short=0
while :; do
    n=$((n + 1))
    began=$(date +%s)
    if cargo nextest run -p "$1" --no-fail-fast --retries 0 >"$2/load-last.log" 2>&1; then rc=0; else rc=$?; fi
    secs=$(($(date +%s) - began))
    echo "load iteration $n exit $rc ${secs}s" >>"$2/load.log"
    if [ "$secs" -lt 5 ]; then short=$((short + 1)); else short=0; fi
    if [ "$short" -ge 3 ]; then
        echo "load broken: three consecutive iterations shorter than 5 s" >>"$2/load.log"
        exit 1
    fi
done'
: >"$run_dir/load.log"
start_group load /dev/null "$run_dir/load-stderr.log" \
    env CARGO_TARGET_DIR="$load_target" "${CPU_PIN[@]}" bash -c "$load_script" load "$load_package" "$run_dir"

stage=loop
start_group loop "$run_dir/loop.out" "$run_dir/loop.err" \
    env REPEAT_KEEP_DIR="$run_dir/kept" TMPDIR="$run_dir/tmp" "${CPU_PIN[@]}" \
    "$script_dir/repeat-named-test.sh" "$mode" "$target" "$name" "$count" "$filterset" "$runner_args"
wait_group loop
loop_rc=$group_rc
if [ -z "$(live_members "$(group_pid load)")" ]; then
    finish 3 "harness failure 3" "the load died before the loop ended; see $run_dir/load.log"
fi

passed_line=$(grep '^passed [0-9]* of [0-9]*$' "$run_dir/loop.out" || true)
tally_line=$(grep '^named failures ' "$run_dir/loop.out" || true)
if [ "$loop_rc" -gt 1 ] || [ -z "$passed_line" ] || [ -z "$tally_line" ]; then
    finish 3 "harness failure 3" "the counter exited $loop_rc without its summary; see $run_dir/loop.err"
fi
finish "$loop_rc" "$passed_line; $tally_line"
