# Worker guide

This guide covers the loop a worker runs against a dibs backlog, what happens when a lease runs out, and how to read the exit codes. Every command block runs as written from the root of a clone after `cargo build`, with `target/debug` on `PATH` or with `dibs` installed. The blocks leave `late.json` and its lock file behind, and both can be deleted afterwards.

## The worker loop

A worker asks for the next ready task with `claim-next`, does the work, and finishes with `complete`. `claim-next` grants the highest priority ready task, breaking ties by offer order, so a dependency graph drains in order without the worker knowing the graph. When nothing is ready it refuses at exit `1` with the stderr line `error: no ready item stands in the backlog`, which is the signal to stop or wait. Exit `1` also covers a corrupt registry and I/O failures, so a worker reads that line before treating the backlog as drained, as the example script does.

[examples/worker_loop.sh](../examples/worker_loop.sh) runs that loop over four tasks. `deploy-api` waits on `run-tests`, which waits on `build-core`, and `write-notes` stands alone at the lowest priority.

```sh
sh examples/worker_loop.sh
```

```
offered 4
build-core open epoch=0
write-notes open epoch=0
worker-1 claimed build-core at epoch 1
completed build-core
worker-1 claimed run-tests at epoch 1
completed run-tests
worker-1 claimed deploy-api at epoch 1
completed deploy-api
worker-1 claimed write-notes at epoch 1
completed write-notes
error: no ready item stands in the backlog
```

Before the loop starts, `ready` lists only the two tasks with no open prerequisite. `run-tests` becomes ready the moment `build-core` completes, and it outranks `write-notes` on priority. The script reads the item, token, and epoch from the `--json` form of `claim-next` and hands the token to `complete` through `DIBS_TOKEN`, so the token never appears on a command line.

Several workers can run the same loop against one registry. Each `claim-next` runs under one exclusive lock, so two workers never receive the same standing lease. The lock does not stop work from overlapping, though. A worker that keeps running after its lease expires can still be working when another worker takes the task over, so renew in time and guard side effects with the epoch, as the takeover section below describes.

## Renew before the lease runs out

A lease is live strictly before its `expires_at` instant. A holder with a long task renews while the lease still stands, and each renew extends the lease from its current expiry, not from the moment of the renew. Once the lease has expired, renew, release, and complete all refuse, and the item is open for anyone to claim.

```sh
dibs --registry late.json offer nightly-build
token=$(dibs --registry late.json claim --holder alice --ttl 1 nightly-build | sed -n 's/^token //p')
sleep 2
dibs --registry late.json renew --holder alice --token "$token" --epoch 1 --ttl 600 nightly-build
dibs --registry late.json board
```

```
offered nightly-build
error: the lease on item 'nightly-build' has expired and no longer stands
nightly-build open epoch=1
```

Nothing ran when the lease expired. The board evaluated the lease at the moment it was read and found it gone. That is the lazy expiry the scope table in the README describes.

## Takeovers and fencing

When a new holder claims an item whose lease has lapsed, dibs records `taken_over`, names the `previous_holder` in the history, and raises the item's `epoch` by one. The old holder still has its token, but every later renew, release, or complete it sends is refused, because the standing lease belongs to someone else. [examples/first_claim.rs](../examples/first_claim.rs) shows this from the Rust library.

```sh
cargo run --example first_claim
```

```
offered build-core, write-docs
two workers claimed two distinct items: build-core, write-docs
carol holds water-plants at epoch 1 until 2026-01-15T09:01:00+00:00
dave took water-plants over at epoch 2 after carol's lease lapsed
carol's late complete is refused, exit 1, item 'water-plants' is held by 'dave', not by 'carol'
5 offered holder=- epoch=0
6 claimed holder=carol epoch=1
7 taken_over holder=dave epoch=2
8 completed holder=dave epoch=2
```

Pass the epoch along with any side effect the task produces. A downstream system that remembers the highest epoch it has seen for an item can then reject writes from a holder that was taken over.

To stop a task that keeps getting abandoned from cycling forever, offer it with `--max-takeovers`. Once it reaches the cap it reads as `exhausted` and workers skip it until an operator runs `reset`. The README shows that flow under its swarm section.

## Exit codes

| Exit | Meaning |
| --- | --- |
| `0` | The operation succeeded |
| `1` | A refusal, such as an item that does not stand, a lease held by someone else, an expired lease, no ready item, or a corrupt registry |
| `2` | An invalid name, time to live, or request, or a command line parse error |

Every error prints as one line on stderr.

```sh
dibs --registry codes.json claim --holder alice --ttl 0 anything; echo "exit $?"
dibs --registry codes.json show missing; echo "exit $?"
```

```
error: invalid time to live 0, use a positive integer number of seconds, at most 31536000
exit 2
error: item 'missing' does not stand in the backlog
exit 1
```

The Python package raises a subclass of `dibs.DibsError` for each refusal and invalid input, carrying the same message text.
