#!/bin/sh
# Offer one task, claim it, renew the lease, complete it, and read the
# history, using the dibs command line against a throwaway registry.
#
# Run it from a clone after `cargo build` with
#   DIBS=target/debug/dibs sh examples/quickstart.sh
# or with an installed dibs on PATH as
#   sh examples/quickstart.sh
set -eu

DIBS="${DIBS:-dibs}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
registry="$work/backlog.json"

"$DIBS" --registry "$registry" offer write-docs --note "draft the user guide"

granted=$("$DIBS" --registry "$registry" claim --holder alice --ttl 3600 write-docs)
printf '%s\n' "$granted"
token=$(printf '%s\n' "$granted" | sed -n 's/^token //p')

"$DIBS" --registry "$registry" board

printf '%s\n' "$token" |
  "$DIBS" --registry "$registry" renew --holder alice --token - --epoch 1 --ttl 1800 write-docs

DIBS_TOKEN="$token" "$DIBS" --registry "$registry" complete --holder alice --epoch 1 write-docs

"$DIBS" --registry "$registry" history
