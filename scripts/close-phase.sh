#!/usr/bin/env bash
# Run the mechanical close-out steps of a DevFlow phase from the main checkout
# of a workspace/* branch. Safe to re-run: every step skips what is already
# done, and stops with a message wherever judgment is needed.
#
# Usage:
#   scripts/close-phase.sh pr <N>       cut, require a recorded external review,
#                                       push, open the PR, wait for checks (required
#                                       and org-ruleset workflows such as merge-guard),
#                                       print any Graphify review (optional) and the merge command
#   scripts/close-phase.sh finish <N>   after the operator merged the PR: merge the
#                                       phase back, sync develop, push, reinstall devflow
#
# It never merges a PR, never runs devflow discard, never deletes a branch, and
# removes only its own .worktrees/_close-out-push. Those steps are printed.
# State and logs live outside the repository, under
# ${XDG_STATE_HOME:-$HOME/.local/state}/devflow-close-out/<repo-hash>/<N>/.
# The only override is CLOSE_PHASE_CUTTER (the cut script, a test seam).
set -euo pipefail

readonly REMOTE=origin
readonly BASE_BRANCH=develop
readonly PUSH_TIMEOUT=45m
readonly CHECKS_TIMEOUT=90m
readonly CHECKS_SETTLE_SECONDS=30
readonly CHECKS_INTERVAL_SECONDS=30
# merge-guard's job times out at 10 minutes; 24 reads 30 s apart cover it.
readonly RULESET_CHECK_ATTEMPTS=24
readonly GRAPHIFY_BOT='graphify-labs[bot]'
readonly PUSH_WORKTREE_REL=.worktrees/_close-out-push
readonly REVIEW_NOTES_REF=refs/notes/external-review
readonly REMOTE_REVIEW_NOTES_REF=refs/notes/external-review-origin
readonly PHASE_PATTERN='^[0-9]+(\.[0-9]+)*$'
readonly ATTRIBUTION='🤖 Generated with [Claude Code](https://claude.com/claude-code)'

die() {
    echo "close-phase: error: $*" >&2
    exit 1
}

say() {
    echo "==> $*"
}

usage() {
    die "usage: scripts/close-phase.sh pr <N> | finish <N>   (N like 54 or 54.2)"
}

require_prerequisites() {
    local tool
    for tool in git gh cargo devflow timeout sha256sum awk base64; do
        command -v "$tool" >/dev/null 2>&1 || die "expected '$tool' on PATH, but it was not found"
    done
}

# Sets REPO_ROOT, WORKSPACE_BRANCH, STATE_DIR, PHASE_BRANCH, PR_BRANCH, CUTTER.
init_context() {
    local git_dir common_dir repo_hash
    REPO_ROOT="$(git rev-parse --show-toplevel)" || die "not inside a git repository"
    cd "$REPO_ROOT"
    git_dir="$(git rev-parse --path-format=absolute --git-dir)"
    common_dir="$(git rev-parse --path-format=absolute --git-common-dir)"
    [ "$git_dir" = "$common_dir" ] || die "run this from the main checkout ($common_dir), not from a linked worktree"
    WORKSPACE_BRANCH="$(git symbolic-ref --short HEAD 2>/dev/null || true)"
    [[ "$WORKSPACE_BRANCH" == workspace/* ]] || die "expected a workspace/* branch checked out, found '${WORKSPACE_BRANCH:-detached HEAD}'"
    if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
        die "expected a clean working tree on $WORKSPACE_BRANCH; commit or stash first"
    fi
    repo_hash="$(printf '%s' "$REPO_ROOT" | sha256sum | cut -c1-12)"
    STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/devflow-close-out/$repo_hash/$PHASE"
    mkdir -p "$STATE_DIR"
    PHASE_BRANCH="feature/phase-$PHASE"
    PR_BRANCH="$PHASE_BRANCH-pr"
    CUTTER="${CLOSE_PHASE_CUTTER:-$REPO_ROOT/scripts/cut-pr-branch.sh}"
}

state_get() {
    sed -n "/^$2=/{s/^$2=//p;q;}" "$STATE_DIR/$1"
}

# Runs a command with output shown and appended to the step log; returns its exit code.
# PIPESTATUS is read in the `||` branch, the first command after the pipeline: anything
# later (even `true`) replaces it, and the step would read as success. The log must be
# writable: cut_step reads the cutter's warnings back from it, so a lost log fails the step.
run_logged() {
    local log="$1" st=(0 0)
    shift
    : >"$STATE_DIR/$log" || { echo "close-phase: error: could not write $STATE_DIR/$log" >&2; return 1; }
    "$@" 2>&1 | tee -a "$STATE_DIR/$log" || st=("${PIPESTATUS[@]}")
    [ "${st[0]}" -eq 0 ] || return "${st[0]}"
    if [ "${st[1]}" -ne 0 ]; then
        echo "close-phase: error: could not write $STATE_DIR/$log" >&2
        return 1
    fi
}

# in_dir <dir> <command...>: runs the command with <dir> as its working directory.
in_dir() {
    local dir="$1"
    shift
    (cd "$dir" && "$@")
}

branch_tip() {
    git rev-parse --verify -q "refs/heads/$1" || true
}

remote_tip() {
    local out
    out="$(git ls-remote "$REMOTE" "refs/heads/$1")" || die "cannot reach $REMOTE to read refs/heads/$1"
    printf '%s\n' "$out" | cut -f1
}

# ---- pr: preflight ----------------------------------------------------------

verification_path() {
    local escaped="${PHASE//./\\.}" matches
    mapfile -t matches < <(git ls-tree -r --name-only "$PHASE_BRANCH" |
        grep -E "^\.planning/phases/0*${escaped}-[^/]+/0*${escaped}-VERIFICATION\.md$" || true)
    [ "${#matches[@]}" -eq 1 ] ||
        die "expected exactly one 0*$PHASE-VERIFICATION.md on $PHASE_BRANCH, found ${#matches[@]}"
    printf '%s\n' "${matches[0]}"
}

verification_status() {
    git show "$PHASE_BRANCH:$1" | awk '
        /^---[[:space:]]*$/ { fences++; next }
        fences == 1 && !done && /^status:/ { sub(/^status:[[:space:]]*/, ""); gsub(/["'"'"' \r]/, ""); print; done = 1 }'
}

preflight_pr() {
    local path status
    git rev-parse --verify -q "refs/heads/$PHASE_BRANCH" >/dev/null || die "expected branch $PHASE_BRANCH, but it does not exist"
    path="$(verification_path)"
    status="$(verification_status "$path")"
    [ "$status" = passed ] || die "$path on $PHASE_BRANCH has status '${status:-<none>}', expected 'passed'"
    say "Verification on $PHASE_BRANCH: passed"
    if [ -z "$(git config core.hooksPath || true)" ]; then
        die "core.hooksPath is unset, so a push would skip the pre-push hook; set it to scripts/hooks first"
    fi
}

# ---- pr: cut ----------------------------------------------------------------

cut_approved() {
    [ -f "$STATE_DIR/cut.ok" ] || return 1
    [ "$(state_get cut.ok source)" = "$1" ] && [ "$(state_get cut.ok pr_branch)" = "$(branch_tip "$PR_BRANCH")" ]
}

phase_worktree() {
    local path="$REPO_ROOT/.worktrees/phase-$PHASE" registered
    registered="$(git worktree list --porcelain | awk -v p="$path" '
        index($0, "worktree ") == 1 { current = substr($0, 10) }
        index($0, "branch ") == 1 && current == p { print substr($0, 8) }')"
    [ "$registered" = "refs/heads/$PHASE_BRANCH" ] ||
        die "expected $path registered as a worktree of $PHASE_BRANCH; create it with scripts/phase-worktree.sh $PHASE"
    printf '%s\n' "$path"
}

reject_unapproved_pr_branch() {
    if [ -n "$(branch_tip "$PR_BRANCH")" ] || [ -n "$(remote_tip "$PR_BRANCH")" ]; then
        die "a PR branch $PR_BRANCH exists that this script did not approve; inspect it, delete it yourself, and re-run"
    fi
}

# Drops skipped-commit lines for commits made before the phase forked from the
# workspace: they never reach develop under their own ids and are not the
# phase's to replay. Keeps every other line, and any id git cannot resolve.
phase_problems() {
    local fork line sha
    fork="$(git merge-base "$WORKSPACE_BRANCH" "$PHASE_BRANCH")"
    while IFS= read -r line; do
        sha="$(sed -nE 's/^ *skipped ([0-9a-f]+) .*/\1/p' <<<"$line")"
        if [ -n "$sha" ] && git merge-base --is-ancestor "$sha" "$fork" 2>/dev/null; then
            continue
        fi
        printf '%s\n' "$line"
    done
}

cut_step() {
    local source worktree rc=0 problems="" lines grc=0
    source="$(git rev-parse "$PHASE_BRANCH")"
    if cut_approved "$source"; then
        say "Cut: skipped, $PR_BRANCH already cut from $source"
        return
    fi
    reject_unapproved_pr_branch
    worktree="$(phase_worktree)"
    say "Cut: running $CUTTER --phase $PHASE in $worktree"
    run_logged cut.log in_dir "$worktree" "$CUTTER" --phase "$PHASE" || rc=$?
    [ "$rc" -eq 0 ] || die "the cut exited $rc; log: $STATE_DIR/cut.log"
    lines="$(grep -E '^ *skipped [0-9a-f]+ |warning: these paths do not match' "$STATE_DIR/cut.log")" || grc=$?
    # grep exits 1 on no match (a clean cut); anything above 1 means the log was not read.
    [ "$grc" -le 1 ] || die "could not read the cut log $STATE_DIR/cut.log (grep exited $grc); the cut is unchecked, re-run close-phase.sh pr"
    [ -z "$lines" ] || problems="$(phase_problems <<<"$lines" || true)"
    if [ -n "$problems" ]; then
        printf '%s\n' "$problems" >&2
        die "the cut left out commits or reported paths that differ; resolve them (cut --include) and re-run. Log: $STATE_DIR/cut.log"
    fi
    [ -n "$(branch_tip "$PR_BRANCH")" ] || die "the cut reported success but $PR_BRANCH does not exist"
    printf 'source=%s\npr_branch=%s\n' "$source" "$(branch_tip "$PR_BRANCH")" >"$STATE_DIR/cut.ok"
}

# ---- pr: push ---------------------------------------------------------------

remove_push_worktree() {
    local path="$REPO_ROOT/$PUSH_WORKTREE_REL"
    if git worktree list --porcelain | grep -xF "worktree $path" >/dev/null; then
        git worktree remove --force "$path"
    fi
}

# push_branch <checkout dir> <branch> <log name>
push_branch() {
    local rc=0
    run_logged "$3" timeout "$PUSH_TIMEOUT" git -C "$1" push -u "$REMOTE" "$2" || rc=$?
    [ "$rc" -eq 0 ] || die "pushing $2 exited $rc; log: $STATE_DIR/$3; record it in .planning/user/CI-FAILURES.md"
}

# The org merge-guard refuses a PR in which no commit carries a recorded external
# review, so refuse before pushing one rather than after its checks have run. The
# guard reads the notes on $REMOTE, so this reads them there too, not the local ref.
# The cut replays commits under new ids, so a note on the phase branch never counts.
require_review_note() {
    local rc=0 commits commit
    local hint="review $PR_BRANCH, then run record-external-review <commit on $PR_BRANCH> --lanes <lanes> --report <path> (it publishes the note) and re-run"
    git fetch --quiet --no-tags "$REMOTE" "$BASE_BRANCH" || die "could not fetch $REMOTE/$BASE_BRANCH to find the PR's commits"
    git ls-remote --exit-code "$REMOTE" "$REVIEW_NOTES_REF" >/dev/null || rc=$?
    case "$rc" in
    0) git fetch --quiet --no-tags "$REMOTE" "+$REVIEW_NOTES_REF:$REMOTE_REVIEW_NOTES_REF" ||
        die "could not fetch $REVIEW_NOTES_REF from $REMOTE" ;;
    2) die "$REMOTE has no $REVIEW_NOTES_REF, so merge-guard would refuse the PR; $hint" ;;
    *) die "could not read $REVIEW_NOTES_REF on $REMOTE (git ls-remote exit $rc)" ;;
    esac
    commits="$(git rev-list "refs/remotes/$REMOTE/$BASE_BRANCH..$PR_BRANCH")" ||
        die "could not list the commits in $REMOTE/$BASE_BRANCH..$PR_BRANCH"
    for commit in $commits; do
        if git notes --ref="$REMOTE_REVIEW_NOTES_REF" show "$commit" >/dev/null 2>&1; then
            say "External review: recorded on $REMOTE for $commit"
            return
        fi
    done
    die "no commit in $REMOTE/$BASE_BRANCH..$PR_BRANCH carries an external-review note on $REMOTE, so merge-guard would refuse the PR; $hint"
}

push_pr_branch() {
    local path="$REPO_ROOT/$PUSH_WORKTREE_REL"
    if [ "$(branch_tip "$PR_BRANCH")" = "$(remote_tip "$PR_BRANCH")" ]; then
        say "Push: skipped, $REMOTE already has $PR_BRANCH at its tip"
        return
    fi
    remove_push_worktree
    trap remove_push_worktree EXIT
    git worktree add --quiet "$path" "$PR_BRANCH"
    say "Push: $PR_BRANCH from $path (pre-push hook runs here)"
    push_branch "$path" "$PR_BRANCH" push.log
    remove_push_worktree
    trap - EXIT
}

# ---- pr: pull request -------------------------------------------------------

roadmap_field() {
    git show "$PHASE_BRANCH:.planning/ROADMAP.md" | awk -v heading="### Phase $PHASE:" -v want="$1" '
        stop { next }
        index($0, heading) == 1 {
            found = 1
            if (want == "name") { sub(/^[^:]*:[[:space:]]*/, ""); print; stop = 1 }
            next
        }
        found && /^### / { stop = 1; next }
        found && want == "goal" && /^\*\*Goal(\*\*:|:\*\*)/ {
            sub(/^\*\*Goal(\*\*:|:\*\*)[[:space:]]*/, ""); print; stop = 1
        }'
}

find_open_pr() {
    gh pr list --head "$PR_BRANCH" --state open --json number --jq '.[0].number // empty'
}

create_pr() {
    local name goal
    name="$(roadmap_field name)"
    goal="$(roadmap_field goal)"
    [ -n "$name" ] || die "no '### Phase $PHASE:' heading in .planning/ROADMAP.md on $PHASE_BRANCH, so the PR has no title"
    gh pr create --base "$BASE_BRANCH" --head "$PR_BRANCH" --title "Phase $PHASE: $name" \
        --body "$(printf '%s\n\nVerification: passed\n\n%s\n' "$goal" "$ATTRIBUTION")"
}

ensure_pr() {
    local head tip
    PR_NUMBER="$(find_open_pr)"
    if [ -z "$PR_NUMBER" ]; then
        create_pr
        PR_NUMBER="$(find_open_pr)"
        [ -n "$PR_NUMBER" ] || die "created a PR for $PR_BRANCH but gh lists no open PR for it"
    fi
    head="$(gh pr view "$PR_NUMBER" --json headRefOid --jq .headRefOid)"
    tip="$(branch_tip "$PR_BRANCH")"
    [ "$head" = "$tip" ] || die "PR #$PR_NUMBER head $head does not match local $PR_BRANCH tip $tip; push or reset first"
    PR_HEAD="$head"
    say "PR #$PR_NUMBER at $PR_HEAD"
}

# ---- pr: checks, Graphify ---------------------------------------------------

wait_for_required_checks() {
    local rc=0 lines count failing head
    sleep "$CHECKS_SETTLE_SECONDS"
    run_logged checks.log timeout "$CHECKS_TIMEOUT" gh pr checks "$PR_NUMBER" --required --watch \
        --interval "$CHECKS_INTERVAL_SECONDS" || rc=$?
    lines="$(gh pr checks "$PR_NUMBER" --required --json name,bucket --jq '.[] | .name + "\t" + .bucket' || true)"
    count="$(printf '%s\n' "$lines" | grep -c . || true)"
    [ "$count" -ge 1 ] || die "gh reports no required checks for PR #$PR_NUMBER (watch exited $rc); a pass over zero checks proves nothing"
    failing="$(printf '%s\n' "$lines" | awk -F'\t' 'NF && $2 != "pass"')"
    [ -z "$failing" ] || die "required checks not passing on PR #$PR_NUMBER (watch exited $rc): $(printf '%s' "$failing" | tr '\t\n' ' ;')"
    head="$(gh pr view "$PR_NUMBER" --json headRefOid --jq .headRefOid)"
    [ "$head" = "$PR_HEAD" ] || die "PR #$PR_NUMBER head moved from $PR_HEAD to $head while checks ran; re-run"
    say "Checks: $count required check(s) passed at $PR_HEAD"
}

# Names the workflows an org ruleset requires on $BASE_BRANCH (merge-guard today),
# one per line. gh pr checks --required does not list these.
ruleset_workflow_names() {
    local rules id path ref repo name
    rules="$(gh api "repos/{owner}/{repo}/rules/branches/$BASE_BRANCH" \
        --jq '.[] | select(.type == "workflows") | .parameters.workflows[] | [.repository_id, .path, .ref] | @tsv')" ||
        die "could not read the rules on $BASE_BRANCH"
    while IFS=$'\t' read -r id path ref; do
        [ -n "$id" ] || continue
        repo="$(gh api "repositories/$id" --jq .full_name)" || die "could not resolve repository $id for $path"
        name="$(gh api "repos/$repo/contents/$path?ref=$ref" --jq .content | base64 -d |
            awk '!found && /^name:/ { sub(/^name:[[:space:]]*/, ""); print; found = 1 }')" ||
            die "could not read the name of $repo/$path"
        [ -n "$name" ] || die "$repo/$path has no top-level name:"
        printf '%s\n' "$name"
    done <<<"$rules"
}

# Waits for the checks of every ruleset-required workflow; each must report and pass.
wait_for_ruleset_workflows() {
    local names name attempt bucket
    names="$(ruleset_workflow_names)"
    if [ -z "$names" ]; then
        say "Ruleset workflows: none required on $BASE_BRANCH"
        return
    fi
    while IFS= read -r name; do
        for ((attempt = 1; ; attempt++)); do
            bucket="$(gh pr checks "$PR_NUMBER" --json workflow,bucket \
                --jq ".[] | select(.workflow == \"$name\") | .bucket" | awk 'NF' | sort -u | tr '\n' ' ')"
            case "$bucket" in
            *pending* | "") ;;
            "pass ") break ;;
            *) die "ruleset workflow '$name' is not passing on PR #$PR_NUMBER ($bucket), so the merge would be refused" ;;
            esac
            [ "$attempt" -lt "$RULESET_CHECK_ATTEMPTS" ] ||
                die "ruleset workflow '$name' reported ${bucket:-no check} on PR #$PR_NUMBER after $attempt reads"
            sleep "$CHECKS_INTERVAL_SECONDS"
        done
        say "Ruleset workflow '$name' passed at $PR_HEAD"
    done <<<"$names"
}

# Optional (operator, 2026-12-09): print a Graphify review if one is already
# posted; never wait for one. The free plan allows 10 reviews a month.
report_graphify_review() {
    local reviews
    reviews="$(gh api "repos/{owner}/{repo}/pulls/$PR_NUMBER/reviews" --paginate \
        --jq ".[] | select(.user.login == \"$GRAPHIFY_BOT\" and .commit_id == \"$PR_HEAD\") | .body" || true)"
    if [ -n "$reviews" ]; then
        echo "Graphify review of $PR_HEAD:"
        printf '%s\n' "$reviews"
    else
        echo "Graphify: no $GRAPHIFY_BOT review of $PR_HEAD (optional; not waited for)"
    fi
}

run_pr() {
    local source
    preflight_pr
    cut_step
    require_review_note
    push_pr_branch
    ensure_pr
    wait_for_required_checks
    wait_for_ruleset_workflows
    report_graphify_review
    source="$(state_get cut.ok source)"
    printf 'number=%s\nhead=%s\nphase_tip=%s\n' "$PR_NUMBER" "$PR_HEAD" "$source" >"$STATE_DIR/pr"
    echo
    echo "Next: merge the PR yourself (read any Graphify review above first; it is optional):"
    echo "  gh pr merge $PR_NUMBER --merge --match-head-commit $PR_HEAD"
    echo "  scripts/close-phase.sh finish $PHASE"
}

# ---- finish -----------------------------------------------------------------

require_merged_pr() {
    local number head state recorded merge_commit
    [ -f "$STATE_DIR/pr" ] || die "no recorded PR in $STATE_DIR/pr; run 'scripts/close-phase.sh pr $PHASE' first"
    number="$(state_get pr number)"
    recorded="$(state_get pr head)"
    state="$(gh pr view "$number" --json state --jq .state)"
    [ "$state" = MERGED ] || die "PR #$number is $state, expected MERGED; merge it first"
    head="$(gh pr view "$number" --json headRefOid --jq .headRefOid)"
    [ "$head" = "$recorded" ] || die "PR #$number merged at head $head, but this script verified $recorded; review what changed"
    merge_commit="$(gh pr view "$number" --json mergeCommit --jq .mergeCommit.oid)"
    git fetch --quiet "$REMOTE" "$BASE_BRANCH"
    git merge-base --is-ancestor "$merge_commit" "refs/remotes/$REMOTE/$BASE_BRANCH" ||
        die "PR #$number merge commit '$merge_commit' is not in $REMOTE/$BASE_BRANCH"
    say "PR #$number merged as $merge_commit"
}

# require_clean_merge <commit> <what>: refuses, leaving HEAD alone, when merging would conflict.
require_clean_merge() {
    local out rc=0
    out="$(git merge-tree --write-tree --name-only HEAD "$1")" || rc=$?
    [ "$rc" -eq 0 ] && return
    echo "close-phase: error: merging $2 into $WORKSPACE_BRANCH conflicts in:" >&2
    printf '%s\n' "$out" | awk 'stop { next } NR > 1 && NF == 0 { stop = 1; next } NR > 1 { print "  " $0 }' >&2
    die "resolve the conflict yourself; HEAD is unchanged"
}

merge_phase_back() {
    local tip
    tip="$(state_get pr phase_tip)"
    if git merge-base --is-ancestor "$tip" HEAD; then
        say "Merge back: skipped, $tip is already in $WORKSPACE_BRANCH"
        return
    fi
    [ "$(branch_tip "$PHASE_BRANCH")" = "$tip" ] ||
        die "$PHASE_BRANCH moved since the PR was verified (expected $tip); review it before merging back"
    require_clean_merge "$tip" "$PHASE_BRANCH"
    git merge --no-ff "$tip" -m "chore: merge phase $PHASE into $WORKSPACE_BRANCH"
}

sync_develop() {
    local ref="refs/remotes/$REMOTE/$BASE_BRANCH"
    git fetch --quiet "$REMOTE" "$BASE_BRANCH"
    if git merge-base --is-ancestor "$ref" HEAD; then
        say "Sync: skipped, $REMOTE/$BASE_BRANCH is already in $WORKSPACE_BRANCH"
        return
    fi
    require_clean_merge "$ref" "$REMOTE/$BASE_BRANCH"
    "$REPO_ROOT/scripts/sync-workspace.sh"
}

push_workspace() {
    if [ "$(git rev-parse HEAD)" = "$(remote_tip "$WORKSPACE_BRANCH")" ]; then
        say "Push: skipped, $REMOTE already has $WORKSPACE_BRANCH at HEAD"
        return
    fi
    push_branch "$REPO_ROOT" "$WORKSPACE_BRANCH" workspace-push.log
}

version_names_head() {
    local version
    version="$(devflow --version)"
    [[ "$version" == *"$(git rev-parse HEAD)"* && "$version" == *clean* ]]
}

install_devflow() {
    local rc=0
    if version_names_head; then
        say "Install: skipped, devflow --version already names HEAD and clean"
        return
    fi
    say "Install: cargo install --path crates/devflow-cli --locked --force"
    run_logged install.log cargo install --path crates/devflow-cli --locked --force || rc=$?
    [ "$rc" -eq 0 ] || die "cargo install exited $rc; log: $STATE_DIR/install.log"
    version_names_head ||
        die "installed devflow reports '$(devflow --version)', expected HEAD $(git rev-parse HEAD) and clean"
}

run_finish() {
    require_merged_pr
    merge_phase_back
    sync_develop
    push_workspace
    install_devflow
    echo
    echo "Remaining steps, none run by this script:"
    echo "  devflow discard --phase $PHASE   (removes run state, the phase worktree with --force, and $PHASE_BRANCH; check the worktree for untracked work first)"
    echo "  git branch -d $PR_BRANCH"
    echo "  /gsd-extract-learnings $PHASE"
    echo "  harness retro: retro_metrics.py measure, report, record"
    echo "  /gsd-mempalace-capture $PHASE"
}

main() {
    [ $# -eq 2 ] || usage
    local mode="$1"
    PHASE="$2"
    [[ "$PHASE" =~ $PHASE_PATTERN ]] || die "phase '$PHASE' is not a phase number (e.g. 54 or 54.2)"
    require_prerequisites
    case "$mode" in
        pr) init_context; run_pr ;;
        finish) init_context; run_finish ;;
        *) usage ;;
    esac
}

main "$@"
