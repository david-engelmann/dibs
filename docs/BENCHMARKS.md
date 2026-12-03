# Benchmarks

This page documents the reproducible ten thousand task swarm benchmark in [examples/benchmark_10k.rs](../examples/benchmark_10k.rs). The benchmark exercises one shared `dibs-registry/2` file across batch ingestion, full-backlog reads, concurrent multi-worker claim and renew and complete loops, lazy lease expiry and takeover fencing, and history compaction.

## Reproduce

Run the benchmark in release mode from a clone of this repository.

```sh
cargo run --release --example benchmark_10k
```

Every run writes into a fresh throwaway directory inside the system temporary folder and deletes that directory before exiting, so the repository working tree stays clean.

## Methodology

The workload is entirely synthetic and deterministic. Every task identifier (`task-00000` through `task-09999`), holder name (`worker-0` through `worker-3`, `stale-worker-*`, `rescue-worker-*`, and `post-worker-0`), capability tag (`linux`, `gpu`, `cpu`, and `arm64`), and logical timestamp (`2026-01-15T09:00:00+00:00` and fixed offsets from it) is generated in code, with no real traces, session data, or machine-specific paths.

The synthetic backlog holds 10,000 tasks arranged as 2,500 independent four-stage diamond dependency pipelines with 10,000 directed acyclic `depends_on` edges, where stage `0` is the root, stages `1` and `2` fan out in parallel from stage `0`, and stage `3` joins stages `1` and `2`. Priorities distribute evenly across `0` through `3`, every task carries `linux` plus either `gpu` or `cpu` (with `arm64` added on every fifth pipeline), and `max_takeovers` is set to `2` on every tenth task.

The benchmark runs five stages in sequence against the same registry file.

1. Batch offer. One atomic `offer_many` call validates all 10,000 tasks, runs iterative depth-first cycle detection across all 10,000 dependency edges, and publishes the initial `dibs-registry/2` file with 10,000 `offered` events.
2. Pre-compaction reads. Five sequential `board` scans over all 10,000 tasks and five sequential `ready` scans filtered to `linux` and `gpu` tasks measure read-only shared-lock throughput before compaction.
3. Concurrent four-worker swarm. Four OS threads filtering on `["linux", "gpu"]` and `["linux", "cpu"]` race `claim_next_with_tags`, `renew`, and `complete` for 15 cycles each (60 tasks and 180 serialized exclusive-lock mutations in total), recording every granted item and fencing epoch in a thread-safe ledger to assert zero double claims, no re-claim of completed items, and strictly monotonic epochs starting at `1`.
4. Lazy expiry and takeover fencing. Sixteen tasks are claimed under a 60 second lease at epoch `1`, then the logical instant advances by 120 seconds without sleeping. Each expired task is taken over at epoch `2`, the stale holder's epoch `1` completion is asserted to fail with `Error::Refusal`, and the rescuing holder completes the task at epoch `2`.
5. History compaction and post-compaction operations. Before compaction and again after post-compaction work, the benchmark replays the committed sequence-ordered history to assert zero DAG prerequisite ordering violations (`dag_order_violations=0`). One `compact` call archives the full 10,228 event prefix into canonical JSON Lines, then five `board` reads and 20 sequential `claim_next` and `complete` pairs measure post-compaction latency on the trimmed registry.

## Reference results

Wall-clock timings and throughput numbers depend on host CPU speed, filesystem metadata `fsync` latency, and operating system lock scheduling, so exact millisecond measurements will vary across machines. Fixed workload counts (`10,000` tasks, `10,000` edges, `10,228` archived events, `112` claims, and `16` stale refusals), deterministic byte counts, and all safety invariants (`double_claims=0`, `monotonic_epochs=true`, and `dag_order_violations=0`) repeat identically on every run, while the exact count of distinct `dag_dependents_claimed` depends on Phase 3 thread scheduling (`65` distinct dependent tasks in the reference run below).

Reference release run captured on a local workstation SSD with `cargo run --release --example benchmark_10k`.

```
dibs 10,000-task swarm benchmark
tasks_offered=10000 dag_edges=10000 workers=4
batch_offer_ms=117.25 batch_offer_tasks_per_sec=85289.54
compact_ms=161.27 archived_events=10228 remaining_events=0 compact_events_per_sec=63421.67
registry_bytes_initial=5854986 registry_bytes_pre_compact=5902374 registry_bytes_post_compact=5327047 archive_bytes=1463818

operation                        ops   total_ms ops_per_sec    p50_ms    p95_ms    p99_ms
------------------------------------------------------------------------------------------
board (pre-compact)                5     294.06       17.00     57.11     64.63     64.63
ready (pre-compact)                5     344.68       14.51     64.29     80.64     80.64
swarm_4w (all mutations)         180   20353.35        8.84    394.97   1035.87   1713.62
takeover claim (e1->e2)           16    1663.09        9.62    101.78    120.68    147.56
stale complete refusal            16     958.87       16.69     60.88     64.20     67.90
complete (post-takeover)          16    1660.66        9.63    100.69    118.55    124.22
board (post-compact)               5     255.03       19.61     51.49     57.09     57.09
claim_next (post-compact)         20    1876.42       10.66     91.11    119.31    125.78
complete (post-compact)           20    1959.85       10.20     98.22    124.95    138.53

swarm_4w_latency_ms claim_next=(p50=402.77 p95=1235.30 p99=1880.03) renew=(p50=207.12 p95=827.89 p99=1410.88) complete=(p50=404.14 p95=1035.87 p99=1428.15)
invariants claims_accounted=112 dag_dependents_claimed=65 dag_order_violations=0 double_claims=0 monotonic_epochs=true stale_completions_refused=16
```

## Reading the numbers

Every mutating call in dibs reads and validates the full JSON registry under an exclusive file lock, writes a complete temporary file, calls `sync_all`, and atomically renames the temporary file over the registry. On a 5.9 MB registry holding 10,000 items and over 10,000 history events, single-writer mutations take around 91 to 102 ms at the median, while four concurrent threads contending on the single exclusive lock sustain 8.84 mutations per second overall (394.97 ms median across all 180 mutations) with zero double claims.

Batching initial ingestion with `offer_many` amortizes the single `fsync` and rename across all 10,000 tasks, sustaining over 85,000 offered tasks per second in the reference run. Compacting the 10,228 event history prefix into canonical JSON Lines takes 161.27 ms (63,421 events per second), reduces the live registry file from 5,902,374 bytes to 5,327,047 bytes, and lowers post-compaction `board` median latency from 57.11 ms to 51.49 ms and single-worker `claim_next` median latency to 91.11 ms.

Every safety invariant holds across all 112 granted claims in the run. Zero items are ever double-claimed, zero DAG prerequisite ordering violations occur across the committed history, `65` distinct downstream DAG dependents unblock and get claimed in the reference run (with exact dependent count varying slightly by Phase 3 thread scheduling), all fencing epochs start at `1` or higher and remain strictly monotonic, and all 16 stale epoch `1` completions after takeover are refused.
