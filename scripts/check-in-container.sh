#!/usr/bin/env bash
# Run scripts/check.sh inside the pinned devcontainer image — the same image
# CI uses — so a green local run and a green CI run mean the same thing.
#
# WHY THIS EXISTS: the host toolchain, libc, and OS are not CI's. Phase 23
# shipped a commit that passed `cargo test` on a Fedora host and went red on
# a Debian runner minutes later, and the resulting hunt cost hours (999.47).
# Verification belongs in the pinned image; editing, git, and agent tooling
# stay on the host where your credentials are.
#
# Image is read from .devcontainer/devcontainer.json so there is exactly one
# place to bump it. Requires Docker (a real daemon). Rootless podman is NOT
# supported here: it does not delegate the cpuset controller by default, so
# --cpuset-cpus fails outright.
#
# DEVFLOW_E2E_POLL_BUDGET_SECS (phase7_cli's polling budget, #301) is passed
# in: a host value is forwarded, otherwise 30, the CI length. CI itself is
# not passed, because insta changes its snapshot-update default under CI.
set -euo pipefail

# Flatpak sandboxes (e.g. GitHub Desktop) bundle git under resources or rely on host tools
if ! command -v git >/dev/null 2>&1; then
    for git_candidate in \
        /app/github-desktop/resources/app/git/bin/git \
        /app/lib/desktop/resources/app/git/bin/git; do
        if [ -x "$git_candidate" ]; then
            git_bin_dir="$(dirname "$git_candidate")"
            export PATH="$git_bin_dir:$PATH"
            break
        fi
    done
fi

REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

TARGET="${1:-all}"

# `exec <command> [args...]` runs that command instead of scripts/check.sh, for
# the flake loops (54.5 D-16; scripts/flake-loop.sh, scripts/flake-campaign.sh).
# Same image, mounts, CPU pin, lock and nextest install as the gate; the only
# differences: `--init` so a reaper is PID 1; no `-t`, because a detached
# campaign has no terminal and docker proxies a TERM to the container only
# without one; `--name "$FLAKE_CONTAINER_NAME"` so a campaign can find, check
# and stop the row's container by name; every exported FLAKE_* variable
# forwarded, and DEVFLOW_CI_CPUS when set, so the loop inside pins the same
# CPUs as a host row; and an absolute existing FLAKE_SCRATCH bind-mounted at
# its own path (and at its symlink-resolved path, when that differs).
RUN_TTY=(-t)
RUN_EXTRA=()
RUN_CMD=(scripts/check.sh "$TARGET")
case "$TARGET" in
    exec)
        shift
        if [ "$#" -eq 0 ]; then
            echo "error: exec needs a command: scripts/check-in-container.sh exec <command> [args...]" >&2
            exit 2
        fi
        if ! [[ "${FLAKE_CONTAINER_NAME:-}" =~ ^devflow-flake-[A-Za-z0-9._-]+$ ]]; then
            echo "error: exec needs FLAKE_CONTAINER_NAME matching ^devflow-flake-[A-Za-z0-9._-]+\$ (got '${FLAKE_CONTAINER_NAME:-}')" >&2
            exit 2
        fi
        RUN_TTY=()
        RUN_EXTRA=(--init --name "$FLAKE_CONTAINER_NAME")
        for flake_var in $(compgen -e); do
            case "$flake_var" in FLAKE_*) RUN_EXTRA+=(-e "$flake_var") ;; esac
        done
        [ -z "${DEVFLOW_CI_CPUS:-}" ] || RUN_EXTRA+=(-e DEVFLOW_CI_CPUS)
        if [[ "${FLAKE_SCRATCH:-}" = /* ]] && [ -d "$FLAKE_SCRATCH" ]; then
            scratch_real="$(cd "$FLAKE_SCRATCH" && pwd -P)"
            RUN_EXTRA+=(-v "$scratch_real:$scratch_real")
            if [ "$scratch_real" != "$FLAKE_SCRATCH" ]; then
                RUN_EXTRA+=(-v "$scratch_real:$FLAKE_SCRATCH")
            fi
        fi
        RUN_CMD=("$@")
        ;;
esac

# Single source of truth for the image tag: the devcontainer definition.
# Tolerates the // comments devcontainer.json is allowed to contain.
IMAGE="$(sed 's|//.*||' .devcontainer/devcontainer.json \
    | grep -o '"image"[[:space:]]*:[[:space:]]*"[^"]*"' \
    | head -1 | sed 's|.*"image"[[:space:]]*:[[:space:]]*"||; s|"$||')"

if [ -z "$IMAGE" ]; then
    echo "error: could not read \"image\" from .devcontainer/devcontainer.json" >&2
    exit 1
fi

# Support running inside Flatpak sandboxes (e.g. GitHub Desktop) by routing to host docker
DOCKER=(docker)
if [ -n "${FLATPAK_ID:-}" ] || [ -f /.flatpak-info ]; then
    if command -v flatpak-spawn >/dev/null 2>&1; then
        DOCKER=(flatpak-spawn --host docker)
    fi
fi

if ! "${DOCKER[@]}" info >/dev/null 2>&1; then
    cat >&2 <<'EOF'
error: Docker daemon is not reachable.

Verification runs in the pinned devcontainer image so that local results
match CI. Start Docker and retry.

To deliberately verify on the host instead — accepting that a green result
does NOT imply CI will be green — run scripts/check.sh directly.
EOF
    exit 1
fi

# Persist the container's target/ and cargo registry across runs so repeat
# invocations are incremental. Named volumes, not bind mounts: the container
# toolchain's artifacts must never collide with the host's target/, which is
# built by a different libc.
#
# HYG-02 (41-02 review, reproduced): the volume names are derived PER CHECKOUT.
# A single shared volume, mounted at the same container path `/workspace` for
# the main checkout and every worktree, makes cargo's path-keyed fingerprints
# alias across checkouts — the worktree run then reuses a pre-Antigravity
# `devflow-core` rmeta and dies with `E0599: no variant named Antigravity`
# (false RED), and the same aliasing yields a false GREEN in the other
# direction. Suffix the volume with a hash of REPO_ROOT so each checkout gets
# its own cache.
CACHE_SUFFIX="$(printf '%s' "$REPO_ROOT" | sha256sum | cut -c1-12)"
TARGET_VOLUME="devflow-ci-target-${CACHE_SUFFIX}"
REGISTRY_VOLUME="devflow-ci-registry-${CACHE_SUFFIX}"
"${DOCKER[@]}" volume create --label "devflow.repo_root=${REPO_ROOT}" "$TARGET_VOLUME" >/dev/null
"${DOCKER[@]}" volume create --label "devflow.repo_root=${REPO_ROOT}" "$REGISTRY_VOLUME" >/dev/null

# Best-effort cleanup of devflow-ci-* volumes whose worktree/checkout directory
# no longer exists on disk. Scoped strictly to volumes carrying our own
# `devflow.repo_root` label, so other clones' live volumes and unrelated Docker
# volumes are never touched.
prune_orphaned_volumes() {
    local pruned=0 vol_name vol_repo
    while IFS=$'\t' read -r vol_name vol_repo; do
        case "$vol_name" in
            devflow-ci-target-*|devflow-ci-registry-*) ;;
            *) continue ;;
        esac
        if [ -n "$vol_repo" ] && [ ! -d "$vol_repo" ]; then
            if "${DOCKER[@]}" volume rm "$vol_name" >/dev/null 2>&1; then
                pruned=$((pruned + 1))
            fi
        fi
    done < <("${DOCKER[@]}" volume ls --filter "label=devflow.repo_root" \
        --format '{{.Name}}\t{{.Label "devflow.repo_root"}}' 2>/dev/null || true)
    if [ "$pruned" -gt 0 ]; then
        echo "==> pruned ${pruned} orphaned devflow-ci-* Docker volume(s)"
    fi
}

# CPU pinning: match the pin CI applies so test-thread interleaving is
# comparable. This is NOT the runner's core count — denniyahh/devflow is
# public, and public-repo ubuntu-24.04 runners are 4 vCPU, not the 2 this
# comment used to claim. The value is still right; the reason is that
# ci.yml's `Sequential 2-CPU check` job pins the suite to the same list, so
# a 4-core host here would hide races that the pinned CI job sees.
#
# The value itself lives in scripts/lib/ci-cpus.sh — one definition site,
# read by this gate and by that CI job. Re-typing it here re-opens the drift
# that file exists to close. Sourced relative to REPO_ROOT (cd'd to above);
# `set -euo pipefail` makes a missing fragment fail loudly rather than run
# the suite unpinned. Override with DEVFLOW_CI_CPUS=all to use every core
# (faster, less faithful).
# cpu_pin_prefix() lives in that fragment too, and is the ONLY place the
# `all` case is decided. This gate used to carry its own copy of the
# conditional while CI carried none, so DEVFLOW_CI_CPUS=all worked here and
# killed CI with `taskset: failed to parse CPU list: all` (46-REVIEWS.md
# C-06). The helper sets an argv PREFIX rather than running the command,
# because the value is needed inside the `docker run` below where a host-shell
# function does not exist.
# shellcheck source=scripts/lib/ci-cpus.sh disable=SC1091
. scripts/lib/ci-cpus.sh
cpu_pin_prefix

# HYG-02 (41-02, re-derived from real container runs 2026-08-20): a git
# WORKTREE's `.git` is a FILE — `gitdir: <main>/.git/worktrees/<N>` — pointing
# at the main repo's gitdir, which lives OUTSIDE the worktree and therefore
# outside the single `-v "$REPO_ROOT":/workspace` mount below. Inside the
# container git resolves that absolute gitdir path to nothing and every
# git-dependent check dies with `fatal: not a git repository`. Two paths must
# come through: the worktree gitdir itself AND the COMMON gitdir it shares
# (`commondir` — the main repo's `.git`, where refs/objects live). The MAIN
# checkout is unaffected (its gitdir is inside REPO_ROOT) — verified both
# ways in the pinned image: worktree FAILS, main checkout as uid 0 PASSES.
# The fix is the mount, not the tests and not a uid-0 skip: gitignore /
# ci-parity / pre-commit-branch guards stay active under CI's root-over-
# normal-checkout runs.
GITDIR="$(git rev-parse --absolute-git-dir)"
COMMONDIR="$(git rev-parse --path-format=absolute --git-common-dir)"
GITDIR_MOUNT=()
_mounted=""
for dir in "$GITDIR" "$COMMONDIR"; do
    if [ "${dir#"$REPO_ROOT"/}" = "$dir" ]; then
        # Dedup against the PATHS already mounted (not the `-v dir:dir` array
        # entries) — a --separate-git-dir clone has gitdir == commondir, and a
        # naive grep for the bare path inside the `-v` array can never match.
        case " $_mounted " in
            *" $dir "*) ;;
            *)
                echo "==> worktree detected: gitdir component $dir is outside the mount; binding it through"
                GITDIR_MOUNT+=(-v "$dir:$dir")
                _mounted="$_mounted $dir"
                ;;
        esac
    fi
done

echo "==> image:  $IMAGE"
echo "==> target: $TARGET"
echo "==> cpus:   $CPUS"

# Serialize concurrent container runs across worktrees on this host: both runs
# pin to the same CPU list (scripts/lib/ci-cpus.sh), so overlapping runs contend
# on those cores and cause timing-sensitive E2E flakes. Open append-only before
# acquiring so a waiting process never truncates the holder metadata; the lock
# fd stays open across `exec` and is released by the kernel when `docker run` exits.
if command -v flock >/dev/null 2>&1; then
    LOCK_FILE="${XDG_RUNTIME_DIR:-/tmp}/devflow-check-in-container.lock"
    LOCK_TIMEOUT_SECS="${DEVFLOW_CONTAINER_LOCK_TIMEOUT:-900}"
    exec 9>>"$LOCK_FILE"
    if ! flock -n 9; then
        holder="$(cat "$LOCK_FILE" 2>/dev/null || true)"
        echo "==> waiting up to ${LOCK_TIMEOUT_SECS}s for another check-in-container.sh run (${LOCK_FILE}${holder:+, held by: ${holder}})..." >&2
        if ! flock -w "$LOCK_TIMEOUT_SECS" 9; then
            holder="$(cat "$LOCK_FILE" 2>/dev/null || true)"
            echo "error: timed out after ${LOCK_TIMEOUT_SECS}s waiting for container lock ${LOCK_FILE}${holder:+ (held by: ${holder})}" >&2
            exit 1
        fi
    fi
    printf 'pid=%s repo=%s started=%s\n' "$$" "$REPO_ROOT" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >"$LOCK_FILE"
fi

prune_orphaned_volumes || true

# The gate runs cargo-nextest (54.5 D-07), which the pinned image does not ship.
# scripts/install-nextest.sh (the single pin site, D-09) installs the
# checksum-verified release into /ctarget/tools/bin first; /ctarget is the
# persistent target volume, so later runs find it and skip the download. The
# `bash -c ... exec "$@"` wrapper keeps the CPU pin on scripts/check.sh itself.
exec "${DOCKER[@]}" run --rm "${RUN_TTY[@]}" "${RUN_EXTRA[@]}" \
    "${GITDIR_MOUNT[@]}" \
    -v "$REPO_ROOT":/workspace \
    -v "$TARGET_VOLUME":/ctarget \
    -v "$REGISTRY_VOLUME":/usr/local/cargo/registry \
    -w /workspace \
    -e CARGO_TARGET_DIR=/ctarget \
    -e CARGO_TERM_COLOR=always \
    -e DEVFLOW_E2E_POLL_BUDGET_SECS="${DEVFLOW_E2E_POLL_BUDGET_SECS:-30}" \
    "$IMAGE" \
    bash -c 'scripts/install-nextest.sh /ctarget/tools/bin && PATH="/ctarget/tools/bin:$PATH" exec "$@"' install-nextest \
    "${CPU_PIN[@]}" "${RUN_CMD[@]}"
