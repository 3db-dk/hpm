#!/usr/bin/env bash
# Fast repo verification script for hpm.
# Usage:
#   ./scripts/check.sh              # normal run (exit 0 pass, exit 1 fail)
#   ./scripts/check.sh --stop-hook  # Claude Stop hook mode (exit 2 + stderr on fail, max 3 retries)

set -u

STOP_HOOK=0
if [ "${1:-}" = "--stop-hook" ]; then
  STOP_HOOK=1
fi

MAX_RETRIES=3
COUNTER_FILE="${TMPDIR:-/tmp}/hpm-stop-check-${CLAUDE_SESSION_ID:-default}.count"

fail_or_cap() {
  local msg="$1"
  if [ "$STOP_HOOK" -eq 0 ]; then
    printf '%s\n' "$msg" >&2
    exit 1
  fi
  local count=0
  if [ -f "$COUNTER_FILE" ]; then
    count="$(cat "$COUNTER_FILE" 2>/dev/null || echo 0)"
  fi
  count=$((count + 1))
  printf '%s' "$count" > "$COUNTER_FILE"
  if [ "$count" -ge "$MAX_RETRIES" ]; then
    rm -f "$COUNTER_FILE"
    printf 'check.sh: failed %d times; stopping retries so session can surface the failure:\n%s\n' "$count" "$msg" >&2
    exit 0
  fi
  printf 'check.sh failed (attempt %d/%d). Fix before stopping:\n%s\n' "$count" "$MAX_RETRIES" "$msg" >&2
  exit 2
}

run_step() {
  local label="$1"
  shift
  local out
  if ! out="$("$@" 2>&1)"; then
    fail_or_cap "[$label failed]\n$out"
  fi
}

run_step "cargo clippy" cargo clippy --workspace --all-targets -- -D warnings
run_step "cargo test" cargo test --workspace

rm -f "$COUNTER_FILE"
exit 0
