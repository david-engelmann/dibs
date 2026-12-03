# Examples

Each example runs from a clone and uses a throwaway registry, so it leaves nothing behind.

| Example | What it shows | Run it |
| --- | --- | --- |
| [first_claim.rs](first_claim.rs) | Two threads racing `claim_next`, a lapsed lease taken over at a higher epoch, and the old holder's late `complete` refused, using the Rust library with fixed instants | `cargo run --example first_claim` |
| [benchmark_10k.rs](benchmark_10k.rs) | Deterministic ten thousand task multi-worker swarm benchmark covering batch offer, DAG unblocking, concurrent claims, takeovers, `board`, and `compact` | `cargo run --release --example benchmark_10k` |
| [quickstart.sh](quickstart.sh) | Offer, claim, board, renew, complete, and history with the command line | `cargo build && DIBS=target/debug/dibs sh examples/quickstart.sh` |
| [worker_loop.sh](worker_loop.sh) | One worker draining a dependency graph with `claim-next` and `complete` | `cargo build && DIBS=target/debug/dibs sh examples/worker_loop.sh` |

With `dibs` installed on `PATH`, the two shell examples run without the `DIBS` variable.

The output of `first_claim` and `worker_loop.sh` is the same on every run. The fixed workload counts, deterministic byte counts, and safety invariants of `benchmark_10k` repeat on every run while timings and the exact count of distinct `dag_dependents_claimed` vary with host speed and Phase 3 thread scheduling, as documented in [docs/BENCHMARKS.md](../docs/BENCHMARKS.md). The output of `quickstart.sh` carries a fresh token and the current time on every run, in the shape below.

```
offered write-docs
token baOx3I5eiAiTnu4hF-7jrWzn4cSvcixb55lD3wYaJz4
epoch 1
expires_at 2026-12-01T18:31:45.895780+00:00
write-docs claimed holder=alice expires_at=2026-12-01T18:31:45.895780+00:00 epoch=1
expires_at 2026-12-01T19:01:45.895780+00:00
completed write-docs
1 offered item=write-docs holder=- at=2026-12-01T17:31:45.868794+00:00 epoch=0
2 claimed item=write-docs holder=alice at=2026-12-01T17:31:45.895780+00:00 epoch=1
3 renewed item=write-docs holder=alice at=2026-12-01T17:31:45.948852+00:00 epoch=1
4 completed item=write-docs holder=alice at=2026-12-01T17:31:45.982482+00:00 epoch=1
```

The [worker guide](../docs/GUIDE.md) walks through what each step means.
