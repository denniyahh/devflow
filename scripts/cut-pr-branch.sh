#!/usr/bin/env bash
# Extract a clean, review-ready feature branch from a personal workspace branch
# by filtering out all personal/agent planning artifacts (.planning, .agents, etc.).
#
# Usage:
#   ./scripts/cut-pr-branch.sh [--phase N] [--include SHA]... [TARGET_PR_BRANCH] [BASE_BRANCH] [WORKSPACE_BASE]
#
# Phase mode (--phase N, or automatic on a feature/phase-N branch) replays only
# the commits in BASE_BRANCH..HEAD whose conventional-commit scope names phase N
# (`(48)`, `(48-07)`, `(phase-48)`, the scope GSD's execute-phase commits use,
# and `(48-review)`, `(48-fix)`, the scopes its review fixes use).
# Phase work committed on the workspace branch before the phase branch split
# off is included, and unrelated workspace commits are left out, whatever the
# fork point. The default PR branch is feature/phase-N-pr.
#
# Before replaying, phase mode lists on stderr every commit the scope filter
# skips that touches a file which would reach develop. `--include <sha>` (or
# `--include=<sha>`, repeatable) replays such a commit in its place in the
# range's order. A SHA outside BASE_BRANCH..HEAD, or a merge commit, is refused.
#
# Without a phase, the branch's commits since its fork from WORKSPACE_BASE are
# replayed. WORKSPACE_BASE is the third argument, the WORKSPACE_BASE environment
# variable, or the only local workspace/* branch.
#
# Paths that must never reach develop: a built-in list of agent-tool and
# per-checkout files, plus every `only <path>` line of the source branch's
# committed .workspace-divergence manifest (a workspace-only file).
#
# Examples:
#   On branch feature/phase-48:
#     ./scripts/cut-pr-branch.sh                # Creates feature/phase-48-pr off origin/develop
#   On branch workspace/phase-45:
#     ./scripts/cut-pr-branch.sh                # Creates feature/phase-45 off origin/develop
#     ./scripts/cut-pr-branch.sh feature/fix-ui # Explicit PR branch name
set -euo pipefail

PHASE="${PHASE:-}"
INCLUDES=()
POSITIONAL=()
while [ $# -gt 0 ]; do
    case "$1" in
        --phase)
            [ $# -ge 2 ] || { echo "error: --phase needs a phase number" >&2; exit 1; }
            PHASE="$2"
            shift 2
            ;;
        --phase=*)
            PHASE="${1#--phase=}"
            shift
            ;;
        --include)
            [ $# -ge 2 ] || { echo "error: --include needs a commit SHA" >&2; exit 1; }
            INCLUDES+=("$2")
            shift 2
            ;;
        --include=*)
            INCLUDES+=("${1#--include=}")
            shift
            ;;
        *)
            POSITIONAL+=("$1")
            shift
            ;;
    esac
done
set -- "${POSITIONAL[@]+"${POSITIONAL[@]}"}"

REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

CURRENT_BRANCH="$(git symbolic-ref --short HEAD 2>/dev/null || true)"
if [ -z "$CURRENT_BRANCH" ]; then
    echo "error: detached HEAD detected. Switch to your feature worktree/branch first." >&2
    exit 1
fi

BASE_REMOTE="${BASE_REMOTE:-origin}"
BASE_BRANCH="${2:-develop}"
BASE_REF="$BASE_REMOTE/$BASE_BRANCH"

if [ -z "$PHASE" ] && [[ "$CURRENT_BRANCH" =~ ^feature/phase-([0-9]+(\.[0-9]+)*)$ ]]; then
    PHASE="${BASH_REMATCH[1]}"
fi
if [ -n "$PHASE" ]; then
    if ! [[ "$PHASE" =~ ^[0-9]+(\.[0-9]+)*$ ]]; then
        echo "error: phase '$PHASE' is not a phase number (e.g. 48 or 23.1)." >&2
        exit 1
    fi
    PHASE_INT="${PHASE%%.*}"
    PHASE="$((10#$PHASE_INT))${PHASE#"$PHASE_INT"}"
elif [ "${#INCLUDES[@]}" -gt 0 ]; then
    echo "error: --include needs a phase (--phase N, or a feature/phase-N branch); without one every commit since the fork point is replayed." >&2
    exit 1
fi

# Determine the base workspace branch the current branch forked from
WORKSPACE_BASE="${3:-${WORKSPACE_BASE:-}}"
if [ -z "$WORKSPACE_BASE" ]; then
    mapfile -t WORKSPACE_BRANCHES < <(git for-each-ref --format='%(refname:short)' 'refs/heads/workspace/*')
    if [ "${#WORKSPACE_BRANCHES[@]}" -eq 1 ]; then
        WORKSPACE_BASE="${WORKSPACE_BRANCHES[0]}"
    fi
fi
if [ -z "$WORKSPACE_BASE" ] || ! git show-ref --verify --quiet "refs/heads/$WORKSPACE_BASE"; then
    WORKSPACE_BASE="$CURRENT_BRANCH"
fi

# Infer PR branch name if not explicitly passed
if [ -n "${1:-}" ]; then
    PR_BRANCH="$1"
elif [ -n "$PHASE" ]; then
    PR_BRANCH="feature/phase-$PHASE-pr"
else
    SLUG="$CURRENT_BRANCH"
    case "$CURRENT_BRANCH" in
        workspace/*|personal/*)
            SLUG="${CURRENT_BRANCH#*/}"
            if [[ "$WORKSPACE_BASE" == workspace/* ]]; then
                SLUG="${SLUG#"${WORKSPACE_BASE#workspace/}"-}"
            fi
            ;;
    esac
    PR_BRANCH="feature/$SLUG"
fi

if [ "$PR_BRANCH" = "$CURRENT_BRANCH" ]; then
    echo "error: PR branch name '$PR_BRANCH' matches current branch. Specify a distinct branch name." >&2
    exit 1
fi

echo "==> Validating working tree..."
if ! git diff-index --quiet HEAD --; then
    echo "error: working tree has uncommitted changes. Commit or stash them before cutting a PR branch." >&2
    exit 1
fi

echo "==> Fetching latest $BASE_BRANCH from $BASE_REMOTE..."
git fetch "$BASE_REMOTE" "$BASE_BRANCH"

# Path prefixes that must NEVER exist on PR/upstream branches: agent tooling,
# per-checkout files, and the source branch's declared workspace-only paths.
FORBIDDEN_PATHS=(.agents .bg-shell .claude .codex .cursor .gemini .omx .opencode AGENTS.md CLAUDE.md .mcp.json skills skills-lock.json .gsd .gsd-backups .gsd-id .gsd-worktrees .planning .devflow .worktrees graphify-out devflow.toml .workspace-divergence)
if MANIFEST="$(git show "$CURRENT_BRANCH:.workspace-divergence" 2>/dev/null)"; then
    while read -r KIND ENTRY _; do
        if [ "$KIND" = "only" ] && [ -n "$ENTRY" ]; then
            FORBIDDEN_PATHS+=("$ENTRY")
        fi
    done <<< "$MANIFEST"
fi
# Each entry matches that exact path or anything under it, nothing else.
# shellcheck disable=SC2016 # The sed program's `$` and `\\&` are literal.
FORBIDDEN_REGEX="^($(printf '%s\n' "${FORBIDDEN_PATHS[@]%/}" | sed 's/[][\.*^$()+?{}|]/\\&/g' | paste -sd '|' -))(/|$)"

# Prints the paths commit $1 touches that may reach the PR branch, one per
# line: every path outside FORBIDDEN_REGEX. A commit that touches only
# forbidden paths prints nothing. When git cannot list the commit's files it
# fails and names the commit, so the commit is never read as forbidden-only.
# The list is read with core.quotePath=false so a non-ASCII name is judged as
# it is (#473). A name git still quotes there (a backslash, a double quote, a
# control character) fails safe: it reads as a code path, so the commit is
# listed as skipped or replayed, and the replay's NUL-delimited removal judges
# the real name.
# Call it only as a standalone assignment, X="$(non_forbidden_paths "$sha")":
# `if`, `[ ... ]` and `local X="$(...)"` each discard its status.
non_forbidden_paths() {
    local touched
    local status=0
    local path
    touched="$(git -c core.quotePath=false diff-tree --no-commit-id --name-only -r "$1")" || status=$?
    if [ "$status" -ne 0 ]; then
        echo "error: cannot list the files commit $1 touches (git diff-tree exited $status)" >&2
        return 1
    fi
    while IFS= read -r path; do
        if [ -n "$path" ] && ! [[ $path =~ $FORBIDDEN_REGEX ]]; then
            printf '%s\n' "$path"
        fi
    done <<< "$touched"
}

if [ -n "$PHASE" ]; then
    # Scope anchored the way GSD's execute-phase matches plan commits: the
    # phase's leading integer may carry zero padding, a plan suffix is -NN.
    # Review fixes use -review and -fix; no other suffix is accepted.
    PHASE_ESC="${PHASE//./\\.}"
    SCOPE_RE="^[a-z]+\((phase-)?0*${PHASE_ESC}(-[0-9]+|-review|-fix)?\)!?: "
    # Every --include must name a non-merge commit in the range; a wrong one
    # is refused here, before anything is created.
    RANGE_HASHES="$(git log --no-merges --format='%H' "$BASE_REF..$CURRENT_BRANCH")"
    INCLUDE_SET=$'\n'
    for INCLUDE in ${INCLUDES[@]+"${INCLUDES[@]}"}; do
        INCLUDE_HASH="$(git rev-parse --verify -q "${INCLUDE}^{commit}" || true)"
        if [ -z "$INCLUDE_HASH" ] || [[ $'\n'"$RANGE_HASHES"$'\n' != *$'\n'"$INCLUDE_HASH"$'\n'* ]]; then
            echo "error: --include $INCLUDE is not in $BASE_REF..$CURRENT_BRANCH (or is a merge commit)" >&2
            exit 1
        fi
        INCLUDE_SET+="$INCLUDE_HASH"$'\n'
    done
    COMMIT_LIST=()
    SKIPPED_CODE=()
    while IFS=$'\t' read -r HASH SHORT_HASH SUBJECT; do
        if [[ "$SUBJECT" =~ $SCOPE_RE ]] || [[ "$INCLUDE_SET" == *$'\n'"$HASH"$'\n'* ]]; then
            COMMIT_LIST+=("$HASH")
            continue
        fi
        NON_FORBIDDEN="$(non_forbidden_paths "$HASH")"
        if [ -n "$NON_FORBIDDEN" ]; then
            SKIPPED_CODE+=("  skipped $SHORT_HASH $SUBJECT")
        fi
    done < <(git log --reverse --no-merges --format='%H%x09%h%x09%s' "$BASE_REF..$CURRENT_BRANCH")
    # A commit the scope filter leaves out is never dropped silently when it
    # touches a file that would reach develop.
    if [ "${#SKIPPED_CODE[@]}" -gt 0 ]; then
        echo "cut-pr-branch: ${#SKIPPED_CODE[@]} commit(s) outside phase $PHASE's scope touch files that would reach develop; replay one with --include <sha>:" >&2
        printf '%s\n' "${SKIPPED_CODE[@]}" >&2
    fi
    if [ "${#COMMIT_LIST[@]}" -eq 0 ]; then
        echo "error: no commits scoped to phase $PHASE in $BASE_REF..$CURRENT_BRANCH." >&2
        exit 1
    fi
    echo "==> Source branch: $CURRENT_BRANCH (${#COMMIT_LIST[@]} commits selected for phase $PHASE, not yet in $BASE_REF)"
else
    # Find fork point from base workspace branch
    FORK_POINT=$(git merge-base "$CURRENT_BRANCH" "$WORKSPACE_BASE" 2>/dev/null || true)
    if [ -z "$FORK_POINT" ] || [ "$FORK_POINT" = "$(git rev-parse "$CURRENT_BRANCH")" ]; then
        # If not diverged from workspace base, look relative to BASE_REF
        FORK_POINT=$(git merge-base "$CURRENT_BRANCH" "$BASE_REF")
    fi

    # Check commits ahead of fork point
    COMMITS_AHEAD=$(git rev-list --count "$FORK_POINT".."$CURRENT_BRANCH" 2>/dev/null || true)
    if [ -z "$COMMITS_AHEAD" ] || [ "$COMMITS_AHEAD" -eq 0 ]; then
        echo "error: no commits found on '$CURRENT_BRANCH' ahead of fork point '$FORK_POINT'." >&2
        exit 1
    fi
    echo "==> Source branch: $CURRENT_BRANCH ($COMMITS_AHEAD commits ahead of fork point)"

    # Build list of commit hashes in chronological order
    mapfile -t COMMIT_LIST < <(git rev-list --reverse "$FORK_POINT".."$CURRENT_BRANCH")
fi

# Read the files of every commit about to be replayed before anything is
# created, so a commit git cannot read stops the cut with the commit named and
# no PR branch. The replay below uses what was read here.
declare -A REPLAY_PATHS
for HASH in "${COMMIT_LIST[@]}"; do
    NON_FORBIDDEN="$(non_forbidden_paths "$HASH")"
    REPLAY_PATHS["$HASH"]="$NON_FORBIDDEN"
done

echo "==> Target clean PR branch: $PR_BRANCH (rooted at $BASE_REF)"

# Create target clean branch off BASE_REF
echo "==> Initializing clean branch '$PR_BRANCH' from $BASE_REF..."
git branch -f "$PR_BRANCH" "$BASE_REF"

ORIG_BRANCH="$CURRENT_BRANCH"
cleanup() {
    local cur
    cur="$(git symbolic-ref --short HEAD 2>/dev/null || true)"
    if [ "$cur" = "$PR_BRANCH" ] && [ "$cur" != "$ORIG_BRANCH" ]; then
        git checkout "$ORIG_BRANCH" --quiet 2>/dev/null || true
    fi
}
trap cleanup EXIT

git checkout "$PR_BRANCH" --quiet

INCLUDED_COUNT=0
EXCLUDED_COUNT=0
INCLUDED_HASHES=()

for HASH in "${COMMIT_LIST[@]}"; do
    NON_FORBIDDEN="${REPLAY_PATHS[$HASH]}"

    if [ -z "$NON_FORBIDDEN" ]; then
        # Commit touches only personal/agent planning files
        EXCLUDED_COUNT=$((EXCLUDED_COUNT + 1))
        continue
    fi

    # Commit contains code changes; cherry-pick without auto-commit
    git cherry-pick "$HASH" --no-commit >/dev/null 2>&1 || true

    # Remove forbidden paths from the index by the same prefix rule the audit
    # below uses. (A pathspec list is not a prefix match, and one pathspec that
    # matched nothing once made git rm remove none of them, leaking
    # mixed-commit .planning files.) Names are read NUL-delimited: a plain list
    # quotes non-ASCII and special names, and a quoted name never matches the
    # prefix rule (#473).
    STAGED_FORBIDDEN=()
    mapfile -d '' -t STAGED_NAMES < <(git diff --cached --name-only -z)
    for path in ${STAGED_NAMES[@]+"${STAGED_NAMES[@]}"}; do
        if [[ $path =~ $FORBIDDEN_REGEX ]]; then
            STAGED_FORBIDDEN+=("$path")
        fi
    done
    if [ "${#STAGED_FORBIDDEN[@]}" -gt 0 ]; then
        git rm -rf --ignore-unmatch -- "${STAGED_FORBIDDEN[@]}" >/dev/null 2>&1 || true
    fi

    # Check for unmerged files left behind
    # Read with core.quotePath=false (#473); a name still quoted there stays
    # in REMAINING_UNMERGED and stops the cut as an unresolved conflict.
    UNMERGED=$(git -c core.quotePath=false diff --name-only --diff-filter=U || true)
    if [ -n "$UNMERGED" ]; then
        # Check if unmerged files are only forbidden paths
        FORBIDDEN_UNMERGED=$(echo "$UNMERGED" | grep -E "$FORBIDDEN_REGEX" || true)
        if [ -n "$FORBIDDEN_UNMERGED" ]; then
            for f in $FORBIDDEN_UNMERGED; do
                git rm -f "$f" >/dev/null 2>&1 || true
            done
        fi
        REMAINING_UNMERGED=$(git -c core.quotePath=false diff --name-only --diff-filter=U || true)
        if [ -n "$REMAINING_UNMERGED" ]; then
            echo "error: unresolved code conflict in commit $HASH on:" >&2
            # shellcheck disable=SC2001 # sed indents every line of the list.
            echo "$REMAINING_UNMERGED" | sed 's/^/  /' >&2
            git cherry-pick --abort >/dev/null 2>&1 || git reset --hard HEAD --quiet
            git checkout "$ORIG_BRANCH" --quiet
            exit 1
        fi
    fi

    # Check if there are staged code changes left to commit
    if git diff --cached --quiet; then
        git reset --hard HEAD --quiet
        EXCLUDED_COUNT=$((EXCLUDED_COUNT + 1))
    else
        git commit -C "$HASH" --no-verify --quiet
        INCLUDED_COUNT=$((INCLUDED_COUNT + 1))
        INCLUDED_HASHES+=("$HASH")
    fi
done

echo "==> Commit classification summary:"
echo "    Included: $INCLUDED_COUNT code commit(s)"
echo "    Excluded: $EXCLUDED_COUNT planning/environment-only commit(s)"

if [ "$INCLUDED_COUNT" -eq 0 ]; then
    echo "error: no code changes remained after filtering personal artifacts. PR branch is empty." >&2
    git checkout "$ORIG_BRANCH" --quiet
    git branch -D "$PR_BRANCH" --quiet
    exit 1
fi

echo "==> Verifying zero forbidden files on $PR_BRANCH (pre-push policy audit)..."
# Names are read NUL-delimited and matched raw, like the removal above (#473).
LEAKED=()
while IFS= read -r LEAK_COMMIT; do
    mapfile -d '' -t LEAK_NAMES < <(git diff-tree -z -r --no-commit-id --name-only "$LEAK_COMMIT")
    for path in ${LEAK_NAMES[@]+"${LEAK_NAMES[@]}"}; do
        if [[ $path =~ $FORBIDDEN_REGEX ]]; then
            LEAKED+=("$path")
        fi
    done
done < <(git rev-list "$BASE_REF..$PR_BRANCH")
if [ "${#LEAKED[@]}" -gt 0 ]; then
    echo "error: forbidden files detected on clean PR branch '$PR_BRANCH':" >&2
    printf '%s\n' "${LEAKED[@]}" | head -10 | sed 's/^/  /' >&2
    git checkout "$ORIG_BRANCH" --quiet
    exit 1
fi

echo "==> Audit passed: '$PR_BRANCH' carries ZERO personal/agent artifacts."

# Fidelity report: every path the cut changes must come from a replayed commit,
# and should read exactly as it does on the source branch. A difference means
# the base diverges there, or a commit that was not replayed also touched it.
#
# A path that differs is judged by its changed lines (D-08): the lines the PR
# changes against its base must equal the lines the phase changed, from the
# parent of the first replayed commit touching the path to the phase head.
# Equal lines mean the difference comes only from the base (1: a declared
# workspace divergence, 2: develop moving after the fork, 3: phase work
# committed on the workspace branch before the fork) and the path is listed as
# benign. A dropped phase hunk (4) or a changed one, whitespace included (6),
# keeps the warning. The phase side starts at the first replayed commit's
# parent, not the fork point: from the fork point, pre-fork phase work (3)
# would read as missing. A mode or binary difference is invisible to the line
# comparison and always warns: a mode that differs between the PR and the
# source branch, or a path that shows as binary on the base-to-PR, PR-to-source
# or phase-side range. Two empty line comparisons are benign only when neither
# side changed content (the blobs at the base and the PR match, and so do the
# blobs at the phase side's start and the source branch). A file changed only
# by an unreplayed commit or a merge resolution (5) is left to wsx. Every
# content diff here passes --no-textconv, so a repository's diff drivers cannot
# change what is compared.

# Prints the changed lines of path $3 between $1 and $2, hunk headers dropped,
# so two diffs of the same change on different bases print the same lines.
hunk_lines() {
    git diff -U0 --no-color --no-ext-diff --no-textconv --no-renames "$1" "$2" -- "$3" \
        | awk '/^@@/{h=1;next} h&&/^[-+\\]/{print}'
}

# Prints the parent of the first replayed commit touching path $1, or nothing
# when that commit has no parent or no replayed commit touches the path.
first_replayed_parent() {
    local hash
    for hash in "${INCLUDED_HASHES[@]}"; do
        if grep -Fxq -- "$1" <<< "$(git -c core.quotePath=false diff-tree --no-commit-id --name-only -r "$hash")"; then
            git rev-parse --verify --quiet "$hash^" || true
            return 0
        fi
    done
}

# Succeeds when path $3 shows as binary between $1 and $2.
binary_between() {
    grep -q $'^-\t-\t' <<< "$(git diff --numstat --no-textconv --no-renames "$1" "$2" -- "$3")"
}

# Prints the blob id of path $2 at revision $1, or nothing when it is absent.
blob_at() {
    git rev-parse -q --verify "$1:$2" || true
}

# Succeeds when path $1 has a different mode on the PR and source branches, or
# shows as binary on the base-to-PR, PR-to-source or, when the phase side's
# start $2 is set, phase-side range.
mode_or_binary_differs() {
    if git diff --raw --no-renames "$PR_BRANCH" "$ORIG_BRANCH" -- "$1" \
        | awk '{ if (substr($1, 2) != $2) found = 1 } END { exit !found }'; then
        return 0
    fi
    binary_between "$BASE_REF" "$PR_BRANCH" "$1" && return 0
    binary_between "$PR_BRANCH" "$ORIG_BRANCH" "$1" && return 0
    [ -n "$2" ] && binary_between "$2" "$ORIG_BRANCH" "$1"
}

# Succeeds when neither side of the line comparison for path $1 changed its
# content: the blobs at the base and the PR match, and so do the blobs at the
# phase side's start $2 and the source branch.
no_content_change() {
    [ "$(blob_at "$BASE_REF" "$1")" = "$(blob_at "$PR_BRANCH" "$1")" ] \
        && [ "$(blob_at "$2" "$1")" = "$(blob_at "$ORIG_BRANCH" "$1")" ]
}

TOUCHED_SET="$(for HASH in "${INCLUDED_HASHES[@]}"; do git -c core.quotePath=false diff-tree --no-commit-id --name-only -r "$HASH"; done | grep -v -E "$FORBIDDEN_REGEX" | sort -u || true)"
CHANGED_SET="$(git -c core.quotePath=false diff --name-only "$BASE_REF" "$PR_BRANCH" | sort -u)"
UNEXPLAINED="$(comm -13 <(echo "$TOUCHED_SET") <(echo "$CHANGED_SET") | grep -v '^$' || true)"
if [ -n "$UNEXPLAINED" ]; then
    echo "error: '$PR_BRANCH' changes paths no replayed commit touched:" >&2
    # shellcheck disable=SC2001 # sed indents every line of the list.
    echo "$UNEXPLAINED" | sed 's/^/  /' >&2
    git checkout "$ORIG_BRANCH" --quiet
    exit 1
fi
DIFFERING=""
BENIGN=""
while IFS= read -r f; do
    [ -n "$f" ] || continue
    # Git still C-quotes a name holding a double quote, a backslash or a
    # control character under core.quotePath=false, and the quoted string
    # matches nothing as a pathspec, so such a path cannot be judged here.
    if [ "${f:0:1}" = '"' ]; then
        DIFFERING+="  $f"$'\n'
        continue
    fi
    if git diff --quiet --no-textconv "$PR_BRANCH" "$ORIG_BRANCH" -- "$f"; then
        continue
    fi
    PARENT="$(first_replayed_parent "$f")"
    if [ -z "$PARENT" ] || mode_or_binary_differs "$f" "$PARENT"; then
        DIFFERING+="  $f"$'\n'
        continue
    fi
    PR_HUNKS="$(hunk_lines "$BASE_REF" "$PR_BRANCH" "$f")"
    if [ "$PR_HUNKS" = "$(hunk_lines "$PARENT" "$ORIG_BRANCH" "$f")" ] \
        && { [ -n "$PR_HUNKS" ] || no_content_change "$f" "$PARENT"; }; then
        BENIGN+="  $f"$'\n'
    else
        DIFFERING+="  $f"$'\n'
    fi
done <<< "$CHANGED_SET"
echo "==> Fidelity: $(echo "$CHANGED_SET" | grep -c . || true) path(s) differ from $BASE_REF, all from replayed commits."
if [ -n "$BENIGN" ]; then
    echo "==> Fidelity: these paths differ from $ORIG_BRANCH only by base drift or a declared divergence:"
    printf '%s' "$BENIGN"
fi
if [ -n "$DIFFERING" ]; then
    echo "warning: these paths do not match $ORIG_BRANCH; review each before pushing:"
    printf '%s' "$DIFFERING"
fi

# Return to original branch
git checkout "$ORIG_BRANCH" --quiet
trap - EXIT

echo ""
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo "  Clean PR Branch Ready: $PR_BRANCH"
echo "━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━"
echo "Next steps:"
echo "  1. Test:      git checkout $PR_BRANCH && ./scripts/check.sh"
echo "  2. Push:      git push -u origin $PR_BRANCH"
echo "  3. Open PR:   gh pr create --base $BASE_BRANCH --head $PR_BRANCH"
echo ""
