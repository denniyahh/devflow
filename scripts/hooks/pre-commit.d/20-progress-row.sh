#!/usr/bin/env bash
# Workspace-only pre-commit drop-in (.planning/ exists only on the workspace
# branch): refuses the commit that completes a phase while that phase's
# `## Progress` row in .planning/ROADMAP.md is not Complete and its
# VERIFICATION.md says `status: passed` (#363, #381, D-17). A commit completes
# phase N when its staged STATE.md newly records `Phase N complete` in the
# frontmatter `last_activity_desc` or `stopped_at` (GSD's wording, written by
# gsd-core lib/state-transition.cjs), or its staged ROADMAP.md holds a row for
# N reading Complete that HEAD's ROADMAP.md does not. "Newly" is relative to
# HEAD, so a refused completion is judged again on its recommit, while later
# commits that carry the same STATE text are not. Only the completing phase's
# row is judged, changed or not (commit 07a031f completed 54.1 without
# touching its stale row); every other row is left alone.
#
# Any other commit is not judged. GSD's verifier commits its passed
# VERIFICATION.md before the completion step flips the row, so judging that
# commit would refuse correct work.
#
# It was ported from the host rule ~/.config/agents/bin/gsd_progress_check.py
# so that every committer gets it, DevFlow's runner and gsd-tools included,
# not only an agent's Bash tool. The host rule still uses the old trigger (a
# changed row, or a staged VERIFICATION.md); this drop-in no longer does.
#
# It reads only the index the commit records: `git diff --cached`, `git show
# :<path>` and `git ls-files`, never the working tree. For a pathspec or `-a`
# commit git exports its temporary index as GIT_INDEX_FILE and plain git
# plumbing honours it, so this script never sets or reads that variable.
# Both path listings are read NUL-delimited (`-z`), so a path git would quote
# (non-ASCII, a quote, a backslash, a control character) is still checked.
#
# It runs no external program other than git and awk; everything else is a
# bash builtin. ROADMAP, STATE and VERIFICATION text is data: it is fed to awk on
# stdin and printed with printf '%s', never evaluated.
set -euo pipefail
# The last element of a pipeline runs in this shell, so the loops below that
# read a NUL-delimited git listing keep what they set. Job control is off in a
# hook, as lastpipe requires; under pipefail a failing git still fails the
# pipeline, and set -e then refuses the commit.
shopt -s lastpipe

readonly ROADMAP=".planning/ROADMAP.md"
readonly STATE=".planning/STATE.md"
readonly PHASES_DIR=".planning/phases"
readonly PREFIX="pre-commit: progress-row:"
readonly FIELD_SEPARATOR=$'\037'

# Prints `phase<US>status<US>raw line` for each row of the `## Progress` table
# of the ROADMAP text on stdin, exactly as the host rule's progress_rows reads
# it: only lines under the `## Progress` heading until the next `## ` line,
# lines starting `|`, outer pipes stripped, cells trimmed, at least 3 cells,
# the phase the leading digits(.digits)* of cell 1 followed by an optional `.`
# and then whitespace or the cell's end, the status cell 3.
# shellcheck disable=SC2016 # awk program text, not a shell expansion
readonly PROGRESS_ROWS='
function trim(text) {
    sub(/^[ \t\r\n\f\v]+/, "", text)
    sub(/[ \t\r\n\f\v]+$/, "", text)
    return text
}
/^## / { in_progress = (trim($0) == "## Progress"); next }
in_progress && /^\|/ {
    line = trim($0)
    sub(/^\|+/, "", line)
    sub(/\|+$/, "", line)
    if (split(line, cells, "|") < 3) next
    first = trim(cells[1])
    if (!match(first, /^[0-9]+(\.[0-9]+)*/)) next
    if (substr(first, RLENGTH + 1) !~ /^\.?([ \t\r\n\f\v]|$)/) next
    printf "%s\037%s\037%s\n", substr(first, 1, RLENGTH), trim(cells[3]), $0
}'

# Prints the phase id of each frontmatter `last_activity_desc:` or
# `stopped_at:` value of the STATE.md text on stdin that starts `Phase
# <digits(.digits)*> complete` followed by the value's end, a comma or a
# blank. The frontmatter is line 1 `---` up to the next `---`; the key,
# surrounding blanks and one pair of matching quotes are stripped first.
# shellcheck disable=SC2016 # awk program text, not a shell expansion
readonly COMPLETED_PHASES='
function trim(text) {
    sub(/^[ \t\r\n\f\v]+/, "", text)
    sub(/[ \t\r\n\f\v]+$/, "", text)
    return text
}
NR == 1 { if (trim($0) != "---") exit; next }
trim($0) == "---" { exit }
/^(last_activity_desc|stopped_at):/ {
    value = $0
    sub(/^[a-z_]+:/, "", value)
    value = trim(value)
    quote = substr(value, 1, 1)
    if (length(value) >= 2 && (quote == "\"" || quote == "\047") && substr(value, length(value)) == quote) {
        value = substr(value, 2, length(value) - 2)
    }
    if (!match(value, /^Phase [0-9]+(\.[0-9]+)* complete/)) next
    if (substr(value, RLENGTH + 1) !~ /^([, \t]|$)/) next
    print substr(value, 7, RLENGTH - 15)
}'

# Prints `phase<US>raw line` for each `|` row anywhere in the ROADMAP text on
# stdin whose first cell has a phase id (the PROGRESS_ROWS first-cell rule)
# and any trimmed cell equal to `Complete`.
# shellcheck disable=SC2016 # awk program text, not a shell expansion
readonly COMPLETE_ROWS='
function trim(text) {
    sub(/^[ \t\r\n\f\v]+/, "", text)
    sub(/[ \t\r\n\f\v]+$/, "", text)
    return text
}
/^\|/ {
    line = trim($0)
    sub(/^\|+/, "", line)
    sub(/\|+$/, "", line)
    count = split(line, cells, "|")
    first = trim(cells[1])
    if (!match(first, /^[0-9]+(\.[0-9]+)*/)) next
    if (substr(first, RLENGTH + 1) !~ /^\.?([ \t\r\n\f\v]|$)/) next
    for (i = 2; i <= count; i++) {
        if (trim(cells[i]) == "Complete") {
            printf "%s\037%s\n", substr(first, 1, RLENGTH), $0
            next
        }
    }
}'

# Exits 0 when the VERIFICATION.md text on stdin starts with a `---` line and
# has a `status: passed` line before the closing `---`.
# shellcheck disable=SC2016 # awk program text, not a shell expansion
readonly STATUS_PASSED='
function trim(text) {
    sub(/^[ \t\r\n\f\v]+/, "", text)
    sub(/[ \t\r\n\f\v]+$/, "", text)
    return text
}
NR == 1 { if (trim($0) != "---") exit; next }
trim($0) == "---" { exit }
/^status:[ \t\r\f\v]*passed[ \t\r\f\v]*$/ { found = 1; exit }
END { exit !found }'

# 1. Does the commit stage ROADMAP.md or STATE.md? Only those can record a
# completion; a staged VERIFICATION.md alone never triggers the check.
touches=0
git diff --cached --name-only -z | while IFS= read -r -d '' path; do
    case "$path" in
        "$ROADMAP" | "$STATE") touches=1 ;;
    esac
done
if [[ "$touches" -eq 0 ]]; then
    exit 0
fi

# A missing awk refuses the commit; it never skips the check.
if ! command -v awk >/dev/null 2>&1; then
    printf '%s awk is required to read %s'"'"'s Progress table and is not on PATH; the commit was refused\n' \
        "$PREFIX" "$ROADMAP" >&2
    exit 1
fi

# 2. The ROADMAP the commit records, and HEAD's. With none indexed there is
# no Progress row to judge.
if ! git cat-file -e ":$ROADMAP" 2>/dev/null; then
    exit 0
fi
staged_roadmap="$(git show ":$ROADMAP")"
head_roadmap=""
if git cat-file -e "HEAD:$ROADMAP" 2>/dev/null; then
    head_roadmap="$(git show "HEAD:$ROADMAP")"
fi

# 3. The phases this commit completes: those whose completion the staged
# STATE.md records and HEAD's does not, and those with a staged Complete row
# whose raw line HEAD's ROADMAP.md does not hold.
declare -A completing=()
staged_state=""
if git cat-file -e ":$STATE" 2>/dev/null; then
    staged_state="$(git show ":$STATE")"
fi
head_state=""
if git cat-file -e "HEAD:$STATE" 2>/dev/null; then
    head_state="$(git show "HEAD:$STATE")"
fi
declare -A head_completed=()
head_completed_listing="$(awk "$COMPLETED_PHASES" <<< "$head_state")"
while IFS= read -r phase; do
    if [[ -n "$phase" ]]; then
        head_completed["$phase"]=1
    fi
done <<< "$head_completed_listing"
staged_completed_listing="$(awk "$COMPLETED_PHASES" <<< "$staged_state")"
while IFS= read -r phase; do
    if [[ -n "$phase" && -z "${head_completed["$phase"]:-}" ]]; then
        completing["$phase"]=1
    fi
done <<< "$staged_completed_listing"

declare -A head_complete_rows=()
head_complete_listing="$(awk "$COMPLETE_ROWS" <<< "$head_roadmap")"
while IFS="$FIELD_SEPARATOR" read -r phase raw; do
    if [[ -n "$phase" ]]; then
        head_complete_rows["$raw"]=1
    fi
done <<< "$head_complete_listing"
staged_complete_listing="$(awk "$COMPLETE_ROWS" <<< "$staged_roadmap")"
while IFS="$FIELD_SEPARATOR" read -r phase raw; do
    if [[ -n "$phase" && -z "${head_complete_rows["$raw"]:-}" ]]; then
        completing["$phase"]=1
    fi
done <<< "$staged_complete_listing"

if [[ "${#completing[@]}" -eq 0 ]]; then
    exit 0
fi

# True when the index holds .planning/phases/<phase>-<dir>/<phase>-VERIFICATION.md
# (one directory level, compared as strings) whose frontmatter says passed.
indexed_phase_files=()
git ls-files -z -- "$PHASES_DIR" | mapfile -d '' -t indexed_phase_files
verification_passed() {
    local phase="$1" candidate rest dir text
    local prefix="$PHASES_DIR/$phase-"
    local suffix="/$phase-VERIFICATION.md"
    for candidate in "${indexed_phase_files[@]}"; do
        [[ "$candidate" == "$prefix"* ]] || continue
        rest="${candidate#"$prefix"}"
        [[ "$rest" == *"$suffix" ]] || continue
        dir="${rest%"$suffix"}"
        [[ "$dir" != */* ]] || continue
        text="$(git show ":$candidate")"
        if awk "$STATUS_PASSED" <<< "$text"; then
            return 0
        fi
    done
    return 1
}

# 4-5. Judge the staged Progress row of each phase this commit completes.
stale=0
staged_listing="$(awk "$PROGRESS_ROWS" <<< "$staged_roadmap")"
while IFS="$FIELD_SEPARATOR" read -r phase status _raw; do
    [[ -n "$phase" && -n "${completing["$phase"]:-}" ]] || continue
    [[ "$status" != "Complete" ]] || continue
    if verification_passed "$phase"; then
        # shellcheck disable=SC2016 # the backticks are literal message text (the host wording)
        printf '%s %s Progress row for phase %s reads `%s` but its VERIFICATION.md is `status: passed`\n' \
            "$PREFIX" "$ROADMAP" "$phase" "$status" >&2
        stale=1
    fi
done <<< "$staged_listing"

# 6. Refuse, naming the fix once.
if [[ "$stale" -ne 0 ]]; then
    printf '%s set the row'"'"'s status to Complete with its date in %s, stage it, and commit again\n' \
        "$PREFIX" "$ROADMAP" >&2
    exit 1
fi
