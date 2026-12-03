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

The synthetic backlog holds 10,000 tasks arranged as 2,500 independent four-stage diamond dependency pipelines with 10,000 directed acyclic `depends_on` edges, priorities distributed evenly across `0` through `3`, capability tags splitting the backlog across `gpu`, `cpu`, and `arm64` workers, and `max_takeovers` set to `2` on every tenth task.

The benchmark runs five stages in sequence against the same registry file.

1. Batch offer. One atomic `offer_many` call validates all 10,000 tasks, runs iterative depth-first cycle detection across all 10,000 dependency edges, and publishes the initial `dibs-registry/2` file with 10,000 `offered` events.
2. Pre-compaction reads. Five sequential `board` scans over all 10,000 tasks and five sequential `ready` scans filtered to `linux` and `gpu` tasks measure read-only shared-lock throughput before compaction.
3. Concurrent four-worker swarm. Four OS threads race `claim_next_with_tags`, `renew`, and `complete` for 15 cycles each (60 tasks and 180 serialized exclusive-lock mutations in total), recording every granted item and fencing epoch in a thread-safe ledger to assert zero double claims, dynamic DAG unblocking, and strictly monotonic epochs.
4. Lazy expiry and takeover fencing. Sixteen tasks are claimed under a 60 second lease at epoch `1`, then the logical instant advances by 120 seconds without sleeping. Each expired task is taken over at epoch `2`, the stale holder's epoch `1` completion is asserted to refuse, and the rescuing holder completes the task at epoch `2`.
5. History compaction and post-compaction operations. One `compact` call archives the full 10,228 event prefix into canonical JSON Lines, then five `board` reads and 20 sequential `claim_next` and `complete` pairs measure post-compaction latency on the trimmed registry.

## Reference results

Wall-clock timings and throughput numbers depend on host CPU speed, filesystem metadata `fsync` latency, and operating system lock scheduling, so exact millisecond measurements will vary across machines. Workload counts, byte sizes of deterministic structures, and all safety invariants repeat identically on every run.

Reference release run captured on a local workstation SSD with `cargo run --release --example benchmark_10k`.

```
dibs 10,000-task swarm benchmark
tasks_offered=10000 dag_edges=10000 workers=4
batch_offer_ms=69.86 batch_offer_tasks_per_sec=143151.28
compact_ms=188.71 archived_events=10228 remaining_events=0 compact_events_per_sec=54200.40
registry_bytes_initial=5854986 registry_bytes_pre_compact=5902374 registry_bytes_post_compact=5327047 archive_bytes=1463818

operation                        ops   total_ms ops_per_sec    p50_ms    p95_ms    p99_ms
------------------------------------------------------------------------------------------
board (pre-compact)                5     285.84       17.49     55.85     64.62     64.62
ready (pre-compact)                5     301.58       16.58     57.23     76.74     76.74
swarm_4w (all mutations)         180   14733.31       12.22    311.42    592.91    824.02
takeover claim (e1->e2)           16    1928.74        8.30    111.64    183.16    199.90
stale complete refusal            16    1237.42       12.93     70.63    105.10    151.45
complete (post-takeover)          16    2265.56        7.06    115.89    317.92    370.00
board (post-compact)               5     259.43       19.27     50.52     63.85     63.85
claim_next (post-compact)         20    1662.33       12.03     78.59    122.10    127.61
complete (post-compact)           20    1740.46       11.49     79.97    137.46    165.16

swarm_4w_latency_ms claim_next=(p50=326.65 p95=613.69 p99=829.47) renew=(p50=303.85 p95=577.53 p99=625.96) complete=(p50=310.97 p95=547.31 p99=767.85)
invariants claims_accounted=112 dag_dependents_claimed=68 double_claims=0 monotonic_epochs=true stale_completions_refused=16
```

## Reading the numbers

Every mutating call in dibs reads and validates the full JSON registry under an exclusive file lock, writes a complete temporary file, calls `sync_all`, and atomically renames the temporary file over the registry. On a 5.9 MB registry holding 10,000 items and over 10,000 history events, single-writer mutations take around 79 to 116 ms at the median, while four concurrent threads contending on the single exclusive lock sustain 12.22 mutations per second overall with roughly four-fold queueing latency per thread (around 304 to 327 ms median) and zero double claims.

Batching initial ingestion with `offer_many` amortizes the single `fsync` and rename across all 10,000 tasks, sustaining over 143,000 offered tasks per second in the reference run. Compacting the 10,228 event history prefix into canonical JSON Lines takes 188.71 ms (54,200 events per second), reduces the live registry file from 5,902,374 bytes to 5,327,047 bytes, and lowers post-compaction `board` median latency from 55.85 ms to 50.52 ms and single-worker `claim_next` median latency to 78.59 ms.

Every safety invariant holds across all 112 granted claims in the run. Zero items are ever double-claimed, 68 downstream DAG dependents unblock and get claimed dynamically after their prerequisites complete, all fencing epochs remain strictly monotonic, and all 16 stale epoch `1` completions after takeover are refused.
