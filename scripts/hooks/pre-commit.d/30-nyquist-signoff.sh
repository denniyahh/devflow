#!/usr/bin/env bash
# Workspace-only pre-commit drop-in (.planning/ exists only on the workspace
# branch): refuses a staged GSD phase VALIDATION.md that ticks the
# `nyquist_compliant: true` sign-off box while its frontmatter field is not
# `true`. Commit 4e19ac9 staged 54.1-VALIDATION.md with the box ticked and the
# field false; 99afcd5 is the hand-fixed version.
#
# It reads only the index the commit records: `git diff --cached` and `git show
# :<path>`, never the working tree. For a pathspec or `-a` commit git exports
# its temporary index as GIT_INDEX_FILE and plain git plumbing honours it, so
# this script never sets or reads that variable. The staged listing is read
# NUL-delimited (`-z`), so a path git would quote is still checked.
#
# It runs no external program other than git and awk; everything else is a
# bash builtin. VALIDATION text is data: it is fed to awk on stdin and printed
# with printf '%s', never evaluated.
set -euo pipefail
# The last element of a pipeline runs in this shell, so the loop below that
# reads a NUL-delimited git listing keeps what it sets.
shopt -s lastpipe

readonly PHASES_DIR=".planning/phases"
readonly PREFIX="pre-commit: nyquist-signoff:"

# For the VALIDATION.md text on stdin, prints `<ticked> <value>`: ticked is 1
# when a body line is a ticked box (`- [x]` or `- [X]`) holding
# `nyquist_compliant: true` in backticks, else 0; value is the trimmed
# `nyquist_compliant:` field of the frontmatter (the lines after a first-line
# `---` up to the next `---`), or `absent`.
# shellcheck disable=SC2016 # awk program text, not a shell expansion
readonly SIGNOFF='
function trim(text) {
    sub(/^[ \t\r\n\f\v]+/, "", text)
    sub(/[ \t\r\n\f\v]+$/, "", text)
    return text
}
BEGIN { value = "absent"; ticked = 0; in_front = 0; front_done = 0 }
NR == 1 { if (trim($0) == "---") { in_front = 1; next } front_done = 1 }
in_front {
    if (trim($0) == "---") { in_front = 0; front_done = 1; next }
    if ($0 ~ /^nyquist_compliant:/) {
        field = $0
        sub(/^nyquist_compliant:/, "", field)
        value = trim(field)
    }
    next
}
/^[ \t]*- \[[xX]\]/ && index($0, "`nyquist_compliant: true`") { ticked = 1 }
END { printf "%d %s\n", ticked, value }'

staged=()
git diff --cached -z --name-only --diff-filter=ACMR | while IFS= read -r -d '' path; do
    case "$path" in
        "$PHASES_DIR"/*/*-VALIDATION.md)
            rest="${path#"$PHASES_DIR"/}"
            [[ "${rest%/*}" != */* ]] || continue
            staged+=("$path")
            ;;
    esac
done
if [[ "${#staged[@]}" -eq 0 ]]; then
    exit 0
fi

# A missing awk refuses the commit; it never skips the check.
if ! command -v awk >/dev/null 2>&1; then
    printf '%s awk is required to read a staged VALIDATION.md and is not on PATH; the commit was refused\n' \
        "$PREFIX" >&2
    exit 1
fi

contradicted=0
for path in "${staged[@]}"; do
    text="$(git show ":$path")"
    read -r ticked value <<< "$(awk "$SIGNOFF" <<< "$text")"
    if [[ "$ticked" == 1 && "$value" != "true" ]]; then
        # shellcheck disable=SC2016 # the backticks are literal message text
        printf '%s %s ticks the `nyquist_compliant: true` sign-off but its frontmatter reads `nyquist_compliant: %s`\n' \
            "$PREFIX" "$path" "$value" >&2
        contradicted=1
    fi
done

if [[ "$contradicted" -ne 0 ]]; then
    printf '%s set the frontmatter field to true, or untick the box, stage it, and commit again\n' "$PREFIX" >&2
    exit 1
fi
