#!/usr/bin/env bash
# The flake campaign (54.5 D-16): a queue of scripts/flake-loop.sh rows, run
# detached from any session, one at a time, each capped from its first second.
#
#   scripts/flake-campaign.sh start <queue>    start the queue detached; prints
#                                              the run directory and the totals
#   scripts/flake-campaign.sh status <queue>   done (exit 0), running (3),
#                                              aborted or dead (4)
#   scripts/flake-campaign.sh stop <queue>     stop the running campaign
#   scripts/flake-campaign.sh measured <queue>        every row measured
#   scripts/flake-campaign.sh zero-failures <queue>   measured, no named failure
#   scripts/flake-campaign.sh rerun-of <before-queue> <after-queue> [<name>...]
#
# The three result gates read every row's result, never the done marker alone.
# `measured` exits 0 only when the queue's latest campaign reads done, ran this
# exact queue, and every row has a `passed X of N; named failures F; sibling
# failures S; runner errors 0` result with N its count (no capped, interrupted
# or harness-failed row). `zero-failures` also needs `named failures 0` on every
# row. `rerun-of` exits 0 only when every after row equals exactly one before
# row on every column except estimate_s and cap_s, and every before row of each
# named test has its after row. They exit 1 listing each offending row, 2 when
# a queue or the campaign record is missing.
#
# The queue is a tab-separated file with the header
#   where package mode target runner_args name count filterset estimate_s cap_s
# `where` is host or image; `package` is the load package; `runner_args` and
# `filterset` may be `-`, and `runner_args` must be `-` outside nextest mode
# (runner flags such as `--test-threads 16` live there, never in `target`).
#
# One campaign at a time: `start` takes $FLAKE_SCRATCH/campaign.lock and the
# runner holds it for its lifetime, because CPUs 0-1 are the loops' exclusive
# resource. Each row's deadline is taken before anything of the row starts:
# the row runs in its own process group under `timeout <cap_s>`, so a container
# lock wait, the nextest install and the prebuild count against the cap. An
# image row runs through `scripts/check-in-container.sh exec` as the container
# devflow-flake-<campaign id>-row<n>; it is checked and stopped by that name,
# never by a pid recorded inside the container. `done` is written only after
# the last row ended and no row container is listed.
#
# Run directory ($FLAKE_SCRATCH/<queue>-<UTC time>-<pid>; its basename is the
# campaign id): queue.tsv, campaign.pid, campaign.log, state (running, done,
# aborted), current, status.log (`row <n> exit <code> <seconds>s <result>`),
# row-<n>.pid and row-<n>.log (the row's process group and output), and
# row-<n>/ (the row's FLAKE_RUN_DIR, with its `result`). The runner makes
# row-<n>/ itself, so it can replace a `result` a rootful Docker container
# left owned by root; a result it still cannot write is reported on stderr and
# the queue goes on.
#
# `stop` signals a recorded leader's session or group only when the live
# process at that pid is the campaign's (see `ours`), so a recorded pid that
# was reused by another process is left alone; `status` reads such a runner
# pid as dead.
#
# Environment: FLAKE_SCRATCH (required, absolute, existing).
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd "$script_dir/.." && pwd)
header=$'where\tpackage\tmode\ttarget\trunner_args\tname\tcount\tfilterset\testimate_s\tcap_s'

usage() {
    sed -n 's/^#   \(scripts\/flake-campaign.sh .*\)/\1/p' "${BASH_SOURCE[0]}" >&2
    exit 2
}

die() {
    local code=$1
    shift
    echo "flake-campaign: $*" >&2
    exit "$code"
}

need_scratch() {
    [[ "${FLAKE_SCRATCH:-}" == /* && -d "${FLAKE_SCRATCH:-}" ]] ||
        die 2 "FLAKE_SCRATCH must name an absolute existing directory (got '${FLAKE_SCRATCH:-}')"
}

need_tools() {
    local tool
    for tool in "$@"; do
        command -v "$tool" >/dev/null || die 2 "$tool is not on PATH"
    done
}

abs_path() {
    if [[ "$1" == /* ]]; then echo "$1"; else echo "$PWD/$1"; fi
}

# check_queue <queue>: refuses (exit 2) a missing file, a wrong header, an
# empty queue or a malformed row, naming each problem.
check_queue() {
    [ -f "$1" ] || die 2 "no queue file $1"
    [ "$(head -n 1 "$1")" = "$header" ] ||
        die 2 "$1: the first line must be the tab-separated header: ${header//$'\t'/ }"
    local problems
    problems=$(awk -F'\t' '
        NR == 1 { next }
        { rows++; r = NR - 1 }
        NF != 10 { printf "row %d has %d tab-separated fields, not 10\n", r, NF; next }
        {
            for (i = 1; i <= 10; i++) if ($i == "") printf "row %d: field %d is empty (write -)\n", r, i
            if ($1 != "host" && $1 != "image") printf "row %d: where must be host or image (got %s)\n", r, $1
            if ($3 != "nextest" && $3 != "inprocess" && $3 != "direct") printf "row %d: mode must be nextest, inprocess or direct (got %s)\n", r, $3
            if ($5 != "-" && $3 != "nextest") printf "row %d: runner_args must be - outside nextest mode\n", r
            if ($7 !~ /^[1-9][0-9]*$/) printf "row %d: count must be a positive integer (got %s)\n", r, $7
            if ($9 !~ /^[1-9][0-9]*$/) printf "row %d: estimate_s must be a positive integer (got %s)\n", r, $9
            if ($10 !~ /^[1-9][0-9]*$/) printf "row %d: cap_s must be a positive integer (got %s)\n", r, $10
        }
        END { if (rows == 0) print "the queue has no rows" }' "$1")
    [ -z "$problems" ] || die 2 "$1: $problems"
}

queue_key() {
    local base
    base=$(basename "$1")
    base=${base%.tsv}
    echo "${base//[^A-Za-z0-9._-]/_}"
}

# latest_run_dir <queue>: the run directory of the queue's latest campaign.
latest_run_dir() {
    local record
    record="$FLAKE_SCRATCH/$(queue_key "$1").latest"
    [ -f "$record" ] || die 2 "no campaign record for this queue: $record"
    cat "$record"
}

column_sum() {
    awk -F'\t' -v c="$2" 'NR > 1 { s += $c } END { print s + 0 }' "$1"
}

has_image_rows() {
    awk -F'\t' 'NR > 1 && $1 == "image" { found = 1 } END { exit !found }' "$1"
}

# alive <pid>: the process exists and is not a zombie.
alive() {
    local stat
    stat=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
    stat=${stat##*) }
    [ "${stat%% *}" != Z ]
}

# ours <pid>: the process is one this campaign started: the runner (the run
# directory is one of its arguments) or a row leader (FLAKE_RUN_DIR=<run
# directory>/row-<n> is an argument or in its environment). An unreadable
# environment leaves the arguments to decide.
ours() {
    {
        tr '\0' '\n' <"/proc/$1/cmdline" || true
        tr '\0' '\n' <"/proc/$1/environ" || true
    } 2>/dev/null | awk -v d="$run_dir" '
        $0 == d || index($0, "FLAKE_RUN_DIR=" d "/") == 1 { found = 1 }
        END { exit !found }'
}

# write_result <row dir> <result>: replaces the row's result file through a
# rename, so a result the runner cannot replace stays as it was. A failure is
# reported, never fatal: the runner must reach the next row.
write_result() {
    if printf '%s\n' "$2" >"$1/result.new" 2>/dev/null &&
        mv -f "$1/result.new" "$1/result" 2>/dev/null; then
        return 0
    fi
    rm -f "$1/result.new" 2>/dev/null || true
    echo "flake-campaign: cannot write $1/result (row result: $2)" >&2
}

# live_members <id>: `pid comm` of every non-zombie process in session or
# process group <id> (same scan as flake-loop.sh).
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

# row_containers <campaign id>: running row containers of that campaign.
row_containers() {
    command -v docker >/dev/null || return 0
    docker ps --format '{{.Names}}' --filter "name=^devflow-flake-$1-" 2>/dev/null || true
}

kill_row_containers() {
    local container
    for container in $(row_containers "$1"); do
        docker kill "$container" >/dev/null 2>&1 || true
    done
}

# tallies <loop.out>: `I; passed X; named failures F; sibling failures S;
# runner errors E` from the counter's per-run lines (as flake-loop.sh).
tallies() {
    awk '
        /^run [0-9]+: / {
            i++
            if ($5 == "pass") p++; else if ($5 == "named-fail") f++; else if ($5 == "runner-error") e++
            if ($6 ~ /^\(\+[0-9]+$/) s += substr($6, 3)
        }
        END { printf "%d; passed %d; named failures %d; sibling failures %d; runner errors %d\n", i, p, f, s, e }
    ' "$1" 2>/dev/null
}

# capped_result <row dir> <count> <result so far>: the result line of a row the
# campaign's cap stopped.
capped_result() {
    case "$3" in
        "capped "*) echo "$3" ;;
        "interrupted during setup") echo "capped during setup" ;;
        "interrupted after "*) echo "capped after ${3#interrupted after }" ;;
        *)
            if grep -q '^run [0-9]*: ' "$1/loop.out" 2>/dev/null; then
                local t
                t=$(tallies "$1/loop.out")
                echo "capped after ${t%%;*} of $2;${t#*;}"
            else
                echo "capped during setup"
            fi
            ;;
    esac
}

cmd_start() {
    [ "$#" -eq 1 ] || usage
    need_scratch
    need_tools setsid flock timeout
    local queue lock run_dir waited=0
    queue=$(abs_path "$1")
    check_queue "$queue"
    if has_image_rows "$queue"; then need_tools docker; fi
    lock="$FLAKE_SCRATCH/campaign.lock"
    # Append-open, so a refused start never truncates the holder's record.
    exec 8>>"$lock"
    if ! flock -n 8; then
        die 1 "another campaign holds $lock: $(cat "$lock" 2>/dev/null || echo 'its run directory is unrecorded')"
    fi
    run_dir="$FLAKE_SCRATCH/$(queue_key "$queue")-$(date -u +%Y%m%dT%H%M%SZ)-$$"
    mkdir "$run_dir"
    cp "$queue" "$run_dir/queue.tsv"
    echo running >"$run_dir/state"
    echo "$run_dir" >"$lock"
    echo "$run_dir" >"$FLAKE_SCRATCH/$(queue_key "$queue").latest"
    # The runner inherits fd 8 and so holds the lock for its lifetime.
    setsid bash "$script_dir/flake-campaign.sh" runner "$run_dir" \
        </dev/null >"$run_dir/campaign.log" 2>&1 &
    while [ ! -s "$run_dir/campaign.pid" ] && [ "$waited" -lt 100 ]; do
        sleep 0.05
        waited=$((waited + 1))
    done
    [ -s "$run_dir/campaign.pid" ] ||
        die 1 "the runner did not start; see $run_dir/campaign.log"
    echo "run directory: $run_dir"
    echo "estimated total: $(column_sum "$queue" 9) s"
    echo "worst case (sum of caps): $(column_sum "$queue" 10) s"
}

# The detached runner `start` launches; not for direct use.
cmd_runner() {
    [ "$#" -eq 1 ] || usage
    run_dir=$1
    campaign_id=$(basename "$run_dir")
    cd "$repo_root"
    local -a rows
    mapfile -t rows < <(tail -n +2 "$run_dir/queue.tsv")
    row_n=0
    row_pid=
    container=
    trap on_abort INT TERM
    local row where package mode target runner_args name count filterset cap
    for row in "${rows[@]}"; do
        row_n=$((row_n + 1))
        IFS=$'\t' read -r where package mode target runner_args name count filterset _ cap <<<"$row"
        run_row "$where" "$package" "$mode" "$target" "$runner_args" "$name" "$count" "$filterset" "$cap"
    done
    trap '' INT TERM
    rm -f "$run_dir/current"
    local waited=0
    while [ -n "$(row_containers "$campaign_id")" ] && [ "$waited" -lt 30 ]; do
        kill_row_containers "$campaign_id"
        sleep 1
        waited=$((waited + 1))
    done
    if [ -n "$(row_containers "$campaign_id")" ]; then
        echo "row containers still listed: $(row_containers "$campaign_id" | tr '\n' ' ')" >&2
        echo aborted >"$run_dir/state"
        exit 1
    fi
    echo "done" >"$run_dir/state"
}

# run_row <where> <package> <mode> <target> <runner_args> <name> <count>
# <filterset> <cap_s>: one flake-loop.sh row under the row's cap.
run_row() {
    local where=$1 count=$7 cap=$9 row_dir="$run_dir/row-$row_n" began rc=0 result=
    began=$(date +%s)
    printf '%s %s %s\n' "$row_n" "$began" "$6" >"$run_dir/current"
    [ -s "$run_dir/campaign.pid" ] || echo "$$" >"$run_dir/campaign.pid"
    local -a cmd=(env FLAKE_MAX_SECONDS="$cap" FLAKE_RUN_DIR="$row_dir")
    container=
    if [ "$where" = image ]; then
        container="devflow-flake-$campaign_id-row$row_n"
        cmd+=(FLAKE_LOAD_TARGET_DIR=/ctarget/flake-load FLAKE_CONTAINER_NAME="$container"
            "$repo_root/scripts/check-in-container.sh" exec scripts/flake-loop.sh)
    else
        cmd+=("$repo_root/scripts/flake-loop.sh")
    fi
    cmd+=("$2" "$3" "$4" "$6" "$count" "$8" "$5")
    # timeout puts itself and the row in a new process group, recorded in
    # row-<n>.pid; row-<n>/ itself must start empty (flake-loop.sh's rule).
    mkdir "$row_dir" 2>/dev/null || echo "flake-campaign: cannot create $row_dir" >&2
    timeout --signal=TERM --kill-after=30 "$cap" "${cmd[@]}" \
        </dev/null >"$run_dir/row-$row_n.log" 2>&1 8>&- &
    row_pid=$!
    echo "$row_pid" >"$run_dir/row-$row_n.pid"
    wait "$row_pid" || rc=$?
    row_pid=
    [ -z "$container" ] || kill_row_containers "$campaign_id"
    [ ! -f "$row_dir/result" ] || result=$(cat "$row_dir/result" 2>/dev/null) || result=
    # 124: timeout's TERM at the cap; 137: its KILL 30 s later.
    if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
        result=$(capped_result "$row_dir" "$count" "$result")
    fi
    [ -n "$result" ] || result="harness failure $rc"
    write_result "$row_dir" "$result"
    echo "row $row_n exit $rc $(($(date +%s) - began))s $result" >>"$run_dir/status.log"
}

# On INT or TERM: stop the running row (and its container by name), record it,
# write `aborted`.
on_abort() {
    trap '' INT TERM
    local row_dir="$run_dir/row-$row_n" began waited=0 result=
    if [ -n "$row_pid" ]; then
        kill -TERM -- "-$row_pid" 2>/dev/null || true
        while alive "$row_pid" && [ "$waited" -lt 250 ]; do
            sleep 0.1
            waited=$((waited + 1))
        done
        kill -KILL -- "-$row_pid" 2>/dev/null || true
        wait "$row_pid" 2>/dev/null || true
        [ ! -f "$row_dir/result" ] || result=$(cat "$row_dir/result" 2>/dev/null) || result=
        [ -n "$result" ] || result="interrupted during setup"
        write_result "$row_dir" "$result"
        began=$(cut -d' ' -f2 "$run_dir/current" 2>/dev/null || date +%s)
        echo "row $row_n exit 130 $(($(date +%s) - began))s $result" >>"$run_dir/status.log"
    fi
    kill_row_containers "$campaign_id"
    rm -f "$run_dir/current"
    echo aborted >"$run_dir/state"
    exit 130
}

cmd_status() {
    [ "$#" -eq 1 ] || usage
    need_scratch
    local run_dir rows finished state pid n began name
    run_dir=$(latest_run_dir "$1")
    rows=$(awk 'END { print NR - 1 }' "$run_dir/queue.tsv")
    finished=$(grep -c '^row ' "$run_dir/status.log" 2>/dev/null || true)
    echo "run directory: $run_dir"
    echo "rows finished: ${finished:-0} of $rows"
    state=$(cat "$run_dir/state" 2>/dev/null || echo running)
    pid=$(cat "$run_dir/campaign.pid" 2>/dev/null || true)
    if [ "$state" = running ] && { [ -z "$pid" ] || ! alive "$pid" || ! ours "$pid"; }; then
        # Re-read: the runner may have written its final state and exited.
        state=$(cat "$run_dir/state" 2>/dev/null || echo running)
        [ "$state" != running ] || state=dead
    fi
    if [ "$state" = running ] && [ -f "$run_dir/current" ] &&
        read -r n began name <"$run_dir/current"; then
        echo "current: row $n of $rows ($name), $(($(date +%s) - began)) s elapsed"
    fi
    echo "state: $state"
    case "$state" in
        done) exit 0 ;;
        running) exit 3 ;;
        *) exit 4 ;;
    esac
}

cmd_stop() {
    [ "$#" -eq 1 ] || usage
    need_scratch
    local run_dir campaign_id pid waited=0 row_dir label leader survivors=
    run_dir=$(latest_run_dir "$1")
    campaign_id=$(basename "$run_dir")
    pid=$(cat "$run_dir/campaign.pid" 2>/dev/null || true)
    [ -n "$pid" ] || die 1 "no campaign.pid in $run_dir"
    # Process ids the runner and its current row may leave behind: the
    # runner's session, the row's group and, for a host row, flake-loop's
    # setup, load and loop sessions (an image row's are inside its container).
    local -a leaders=("$pid")
    for row_dir in "$run_dir"/row-*.pid; do
        [ ! -s "$row_dir" ] || leaders+=("$(cat "$row_dir")")
    done
    for row_dir in "$run_dir"/row-*/; do
        [ -d "$row_dir" ] || continue
        for label in setup load loop; do
            [ ! -s "$row_dir/$label.pid" ] || leaders+=("$(cat "$row_dir/$label.pid")")
        done
    done
    # Members of leader $1's session or group, unless a live process that is not
    # this campaign's holds that pid. While any member lives, the kernel does
    # not hand the leader's pid to a new process, so the members of a dead
    # leader are the campaign's.
    our_members() {
        if alive "$1" && ! ours "$1"; then return 0; fi
        live_members "$1"
    }
    any_left() {
        local id
        for id in "${leaders[@]}"; do
            [ -z "$(our_members "$id")" ] || return 0
        done
        return 1
    }
    alive "$pid" && ours "$pid" && kill -TERM -- "-$pid" 2>/dev/null || true
    while any_left && [ "$waited" -lt 300 ]; do
        sleep 0.1
        waited=$((waited + 1))
    done
    if any_left; then
        for leader in "${leaders[@]}"; do
            while read -r member _; do
                [ -z "$member" ] || kill -KILL "$member" 2>/dev/null || true
            done < <(our_members "$leader")
        done
        sleep 0.5
    fi
    kill_row_containers "$campaign_id"
    for leader in "${leaders[@]}"; do
        survivors+=$(our_members "$leader")
    done
    survivors+=$(row_containers "$campaign_id")
    if [ "$(cat "$run_dir/state" 2>/dev/null)" != "done" ]; then
        echo aborted >"$run_dir/state"
    fi
    [ -z "$survivors" ] || die 1 "still alive after TERM and KILL: $survivors"
    echo "stopped: $run_dir"
}

# measured_problems <queue>: one line per reason the queue's latest campaign
# did not measure what it claims; nothing when it did.
measured_problems() {
    local queue run_dir state n result
    queue=$(abs_path "$1")
    check_queue "$queue"
    run_dir=$(latest_run_dir "$queue")
    state=$(cat "$run_dir/state" 2>/dev/null || echo missing)
    [ "$state" = "done" ] || echo "campaign $run_dir: state $state, not done"
    cmp -s "$queue" "$run_dir/queue.tsv" || echo "campaign $run_dir ran a different queue than $queue"
    local -a counts
    mapfile -t counts < <(awk -F'\t' 'NR > 1 { print $7 }' "$queue")
    for n in "${!counts[@]}"; do
        result=$(cat "$run_dir/row-$((n + 1))/result" 2>/dev/null || echo "no result")
        if ! [[ "$result" =~ ^passed\ [0-9]+\ of\ ([0-9]+)\;\ named\ failures\ [0-9]+\;\ sibling\ failures\ [0-9]+\;\ runner\ errors\ ([0-9]+)$ ]] ||
            [ "${BASH_REMATCH[1]}" != "${counts[n]}" ] || [ "${BASH_REMATCH[2]}" != 0 ]; then
            echo "row $((n + 1)): $result"
        fi
    done
}

cmd_measured() {
    [ "$#" -eq 1 ] || usage
    need_scratch
    local problems
    problems=$(measured_problems "$1")
    [ -z "$problems" ] || die 1 "not measured:"$'\n'"$problems"
    echo "measured: every row of $1"
}

cmd_zero_failures() {
    [ "$#" -eq 1 ] || usage
    need_scratch
    local problems run_dir result n rows
    problems=$(measured_problems "$1")
    run_dir=$(latest_run_dir "$(abs_path "$1")")
    rows=$(awk 'END { print NR - 1 }' "$1")
    for ((n = 1; n <= rows; n++)); do
        result=$(cat "$run_dir/row-$n/result" 2>/dev/null || true)
        if [[ "$result" =~ named\ failures\ ([0-9]+) ]] && [ "${BASH_REMATCH[1]}" != 0 ]; then
            problems+=$'\n'"row $n: $result"
        fi
    done
    problems=$(sed '/^$/d' <<<"$problems")
    [ -z "$problems" ] || die 1 "not measured with zero named failures:"$'\n'"$problems"
    echo "zero failures: every row of $1"
}

cmd_rerun_of() {
    [ "$#" -ge 2 ] || usage
    local before after problems
    before=$(abs_path "$1")
    after=$(abs_path "$2")
    shift 2
    check_queue "$before"
    check_queue "$after"
    # A row's identity is every column but estimate_s and cap_s.
    problems=$(NAMES=$(printf '%s\n' "$@") awk -F'\t' '
        function key(   k, i) { k = ""; for (i = 1; i <= 8; i++) k = k $i "\t"; return k }
        FNR == 1 { file++; next }
        file == 1 { r = FNR - 1; seen[key()]++; where[r] = $1; name[r] = $6; id[r] = key(); rows = r; next }
        {
            again[key()] = 1
            if (seen[key()] != 1) printf "after row %d (%s %s) matches %d before rows, not exactly 1\n", FNR - 1, $1, $6, seen[key()]
        }
        END {
            n = split(ENVIRON["NAMES"], want, "\n")
            for (i = 1; i <= n; i++) {
                if (want[i] == "") continue
                found = 0
                for (r = 1; r <= rows; r++) {
                    if (name[r] != want[i]) continue
                    found = 1
                    if (!(id[r] in again)) printf "before row %d (%s %s) has no after row\n", r, where[r], want[i]
                }
                if (!found) printf "no before row is named %s\n", want[i]
            }
        }' "$before" "$after")
    [ -z "$problems" ] || die 1 "$after is not a rerun of $before:"$'\n'"$problems"
    echo "rerun of $before: every after row"
}

case "${1:-}" in
    start | status | stop | runner | measured | zero-failures | rerun-of)
        verb=${1//-/_}
        shift
        "cmd_$verb" "$@"
        ;;
    *) usage ;;
esac
