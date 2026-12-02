#!/usr/bin/env bash
# Create an isolated, develop-clean worktree for a standalone backlog issue.
#
# Secondary agents working on backlog items run Workflow A (clean branches off
# origin/develop) so they never touch workspace/*, .planning/, or an active
# phase worktree. This script enforces the safety checks deterministically:
#
#   1. Fetches origin/develop (unless --no-fetch)
#   2. Refuses if #<issue> is referenced in any incomplete phase in ROADMAP.md
#      on a local workspace/* branch (override with --ignore-roadmap)
#   3. Refuses if another .worktrees/issue-* worktree is already in flight
#      (override with --allow-parallel)
#   4. Optionally claims the GitHub issue (--claim <agent>): refuses if another
#      agent:* label already owns it, applies agent:<agent>, and self-assigns
#   5. Creates .worktrees/issue-<N>-<slug> on <type>/<N>-<slug> off origin/develop
#   6. Symlinks the main checkout's AGENTS.md (if present) and adds AGENTS.md to
#      .git/info/exclude so agents opened in the worktree see repo rules without
#      ever staging or leaking AGENTS.md onto develop
#   7. Prints files currently modified in active .worktrees/phase-* worktrees so
#      module overlap is visible before coding starts
set -euo pipefail

usage() {
    cat >&2 <<'EOF'
usage: scripts/backlog-worktree.sh <issue-number> <slug> [options]

Options:
  --type <fix|feat|chore>   Branch prefix (default: fix)
  --claim <agent>           Claim issue on GitHub with label agent:<agent> and @me
  --no-fetch                Skip `git fetch origin develop`
  --allow-parallel          Allow creating even if another issue-* worktree exists
  --ignore-roadmap          Bypass ROADMAP.md incomplete-phase collision check
EOF
    exit 2
}

ISSUE="${1:-}"
SLUG="${2:-}"
[ -n "$ISSUE" ] && [ -n "$SLUG" ] || usage
shift 2

case "$ISSUE" in
    *[!0-9]*|'') echo "error: '$ISSUE' is not a numeric issue id" >&2; exit 2 ;;
esac
case "$SLUG" in
    *[!a-z0-9-]*|''|-*|*-) echo "error: slug '$SLUG' must be lowercase [a-z0-9-]" >&2; exit 2 ;;
esac

BRANCH_TYPE="fix"
CLAIM_AGENT=""
NO_FETCH=0
ALLOW_PARALLEL=0
IGNORE_ROADMAP=0

while [ $# -gt 0 ]; do
    case "$1" in
        --type)
            [ $# -ge 2 ] || usage
            BRANCH_TYPE="$2"
            shift 2
            ;;
        --claim)
            [ $# -ge 2 ] || usage
            CLAIM_AGENT="$2"
            shift 2
            ;;
        --no-fetch)
            NO_FETCH=1
            shift
            ;;
        --allow-parallel)
            ALLOW_PARALLEL=1
            shift
            ;;
        --ignore-roadmap)
            IGNORE_ROADMAP=1
            shift
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            usage
            ;;
    esac
done

case "$BRANCH_TYPE" in
    fix|feat|chore) ;;
    *) echo "error: --type must be fix, feat, or chore (got '$BRANCH_TYPE')" >&2; exit 2 ;;
esac

if [ -n "$CLAIM_AGENT" ]; then
    case "$CLAIM_AGENT" in
        *[!a-z0-9_-]*|'') echo "error: --claim agent '$CLAIM_AGENT' must be [a-z0-9_-]" >&2; exit 2 ;;
    esac
fi

COMMON_DIR="$(git rev-parse --path-format=absolute --git-common-dir)"
MAIN_ROOT="$(dirname "$COMMON_DIR")"
BRANCH="${BRANCH_TYPE}/${ISSUE}-${SLUG}"
WT_PATH="${MAIN_ROOT}/.worktrees/issue-${ISSUE}-${SLUG}"

if [ "$NO_FETCH" -eq 0 ]; then
    echo "==> fetching origin develop"
    git -C "$MAIN_ROOT" fetch origin develop
fi

# 1. Check ROADMAP.md on local workspace/* branches for incomplete phases naming #<ISSUE>.
if [ "$IGNORE_ROADMAP" -eq 0 ]; then
    while IFS= read -r ws_branch; do
        [ -n "$ws_branch" ] || continue
        roadmap="$(git -C "$MAIN_ROOT" show "${ws_branch}:.planning/ROADMAP.md" 2>/dev/null || true)"
        [ -n "$roadmap" ] || continue
        hit="$(printf '%s\n' "$roadmap" | awk -v issue="#${ISSUE}" '
            /^### Phase / {
                if (heading != "" && has_unchecked && has_issue) { print heading; exit }
                heading = $0; has_unchecked = 0; has_issue = 0; next
            }
            /^- \[ \]/ { has_unchecked = 1 }
            {
                if ($0 ~ ("(^|[^0-9])" issue "([^0-9]|$)")) has_issue = 1
            }
            END {
                if (heading != "" && has_unchecked && has_issue) print heading
            }
        ')"
        if [ -n "$hit" ]; then
            echo "error: issue #${ISSUE} is referenced by an incomplete phase on '${ws_branch}':" >&2
            echo "  ${hit}" >&2
            echo "  Pick another backlog issue, or pass --ignore-roadmap if it was explicitly moved to a fix branch." >&2
            exit 1
        fi
    done < <(git -C "$MAIN_ROOT" for-each-ref --format='%(refname:short)' 'refs/heads/workspace/*')
fi

# 2. Check existing issue-* worktrees (one issue in flight by default).
existing_issue_wts=()
while IFS= read -r line; do
    case "$line" in
        "worktree "*)
            wt="${line#worktree }"
            case "$wt" in
                "${MAIN_ROOT}/.worktrees/issue-${ISSUE}-"*|"${MAIN_ROOT}/.worktrees/issue-${ISSUE}")
                    echo "error: a worktree for issue #${ISSUE} already exists: ${wt}" >&2
                    exit 1
                    ;;
                "${MAIN_ROOT}/.worktrees/issue-"*)
                    existing_issue_wts+=("$wt")
                    ;;
            esac
            ;;
    esac
done < <(git -C "$MAIN_ROOT" worktree list --porcelain)

if [ "${#existing_issue_wts[@]}" -gt 0 ] && [ "$ALLOW_PARALLEL" -eq 0 ]; then
    echo "error: another backlog worktree is already in flight:" >&2
    printf '  %s\n' "${existing_issue_wts[@]}" >&2
    echo "  Finish/remove it first, or pass --allow-parallel." >&2
    exit 1
fi

# 3. Pre-check GitHub issue claim before mutating local worktrees.
if [ -n "$CLAIM_AGENT" ]; then
    command -v gh >/dev/null 2>&1 || { echo "error: gh CLI required for --claim" >&2; exit 1; }
    target_label="agent:${CLAIM_AGENT}"
    other_owner="$(gh issue view "$ISSUE" --json labels --jq \
        "[.labels[].name | select(startswith(\"agent:\") and . != \"${target_label}\")] | join(\", \")")"
    if [ -n "$other_owner" ]; then
        echo "error: issue #${ISSUE} is already claimed by ${other_owner}" >&2
        exit 1
    fi
fi

# 4. Create the worktree off origin/develop.
echo "==> creating ${WT_PATH} on ${BRANCH} from origin/develop"
if git -C "$MAIN_ROOT" show-ref --verify --quiet "refs/heads/${BRANCH}"; then
    git -C "$MAIN_ROOT" worktree add "$WT_PATH" "$BRANCH"
else
    git -C "$MAIN_ROOT" worktree add "$WT_PATH" -b "$BRANCH" origin/develop
fi

# 5. Apply GitHub claim only after the worktree exists (avoids dangling claims on add failure).
if [ -n "$CLAIM_AGENT" ]; then
    echo "==> claiming issue #${ISSUE} with label '${target_label}'"
    gh label create "$target_label" \
        --description "Claimed by ${CLAIM_AGENT} for parallel backlog development" \
        --color "1d76db" \
        --force >/dev/null
    gh issue edit "$ISSUE" --add-label "$target_label" --add-assignee @me >/dev/null
fi

# 6. Surface repo AGENTS.md inside the develop-based worktree without risking leaks.
if [ -f "${MAIN_ROOT}/AGENTS.md" ] && [ ! -e "${WT_PATH}/AGENTS.md" ]; then
    exclude_file="${COMMON_DIR}/info/exclude"
    mkdir -p "$(dirname "$exclude_file")"
    if ! grep -qx 'AGENTS.md' "$exclude_file" 2>/dev/null; then
        printf '\n# Local symlink for develop-based backlog worktrees (tracked on workspace/*)\nAGENTS.md\n' >> "$exclude_file"
    fi
    ln -s "${MAIN_ROOT}/AGENTS.md" "${WT_PATH}/AGENTS.md"
fi

# 7. Surface crates/ and scripts/ modified in active phase worktrees relative to
# each phase's own base branch (avoids listing workspace-only files like .planning/).
default_phase_base=""
mapfile -t ws_branches < <(git -C "$MAIN_ROOT" for-each-ref --format='%(refname:short)' 'refs/heads/workspace/*')
if [ "${#ws_branches[@]}" -eq 1 ]; then
    default_phase_base="${ws_branches[0]}"
fi

phase_overlap=0
while IFS= read -r line; do
    case "$line" in
        "worktree "*)
            wt="${line#worktree }"
            case "$wt" in
                "${MAIN_ROOT}/.worktrees/phase-"*)
                    phase_base=""
                    if [ -f "${wt}/devflow.toml" ]; then
                        phase_base="$(awk -F'"' '/^[[:space:]]*base_branch[[:space:]]*=/{print $2; exit}' "${wt}/devflow.toml" 2>/dev/null || true)"
                    fi
                    if [ -z "$phase_base" ]; then
                        phase_base="${default_phase_base:-origin/develop}"
                    fi
                    diff_base="$(git -C "$wt" merge-base "$phase_base" HEAD 2>/dev/null || echo origin/develop)"
                    changed="$(git -C "$wt" diff --name-only "$diff_base" -- crates/ scripts/ 2>/dev/null || true)"
                    if [ -n "$changed" ]; then
                        phase_overlap=1
                        echo "==> active phase worktree files (${wt}, vs ${phase_base}):"
                        printf '%s\n' "$changed" | sed 's/^/    /'
                    fi
                    ;;
            esac
            ;;
    esac
done < <(git -C "$MAIN_ROOT" worktree list --porcelain)

if [ "$phase_overlap" -eq 0 ]; then
    echo "==> no modified crates/ or scripts/ files in active phase worktrees"
fi

echo "==> ready: cd ${WT_PATH}"
