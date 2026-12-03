#!/bin/sh
# Drain a small dependency graph with one worker that calls claim-next
# until no ready item stands, completing each task it is granted.
#
# The batch holds four tasks. deploy-api waits on run-tests, which
# waits on build-core, and write-notes stands alone at the lowest
# priority. claim-next always grants the highest priority ready task,
# so the worker drains the graph in dependency order and reaches the
# low priority note last. The script exits 0 only when the loop ends on
# the no ready item refusal.
#
# Run it from a clone after `cargo build` with
#   DIBS=target/debug/dibs sh examples/worker_loop.sh
# or with an installed dibs on PATH as
#   sh examples/worker_loop.sh
set -eu

DIBS="${DIBS:-dibs}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
registry="$work/swarm.json"

"$DIBS" --registry "$registry" offer-batch <<'JSONL'
{"id": "deploy-api", "priority": 0, "depends_on": ["run-tests"]}
{"id": "run-tests", "priority": 1, "depends_on": ["build-core"]}
{"id": "build-core", "priority": 0}
{"id": "write-notes", "priority": 3}
JSONL

"$DIBS" --registry "$registry" ready

while granted=$("$DIBS" --registry "$registry" claim-next --holder worker-1 --ttl 300 --json 2>"$work/refusal"); do
  item=$(printf '%s\n' "$granted" | sed -n 's/.*"item": "\([^"]*\)".*/\1/p')
  token=$(printf '%s\n' "$granted" | sed -n 's/.*"token": "\([^"]*\)".*/\1/p')
  epoch=$(printf '%s\n' "$granted" | sed -n 's/.*"epoch": \([0-9]*\).*/\1/p')
  echo "worker-1 claimed $item at epoch $epoch"
  DIBS_TOKEN="$token" "$DIBS" --registry "$registry" complete --holder worker-1 --epoch "$epoch" "$item"
done
cat "$work/refusal"
# Exit 1 also covers a corrupt registry or an I/O failure, so only the
# no ready item refusal counts as a finished drain.
grep -q '^error: no ready item stands in the backlog$' "$work/refusal"
