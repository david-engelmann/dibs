//! Deterministic 10,000-task multi-agent swarm benchmark for dibs.
//!
//! Benchmarks a single shared `dibs-registry/2` file holding 10,000 synthetic
//! tasks with priorities (`0` to `3`), capability tags, 10,000 directed acyclic
//! dependency edges arranged as 2,500 four-stage diamond pipelines, and
//! takeover caps. All task identifiers, holder names, and logical timestamps
//! are synthetic and deterministic, with zero real traces or machine-specific
//! paths.
//!
//! Run from a clone with `cargo run --release --example benchmark_10k`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant as WallInstant, SystemTime, UNIX_EPOCH};

use dibs::{Error, Event, Instant, OfferSpec, Registry, Value};

const TASK_COUNT: usize = 10_000;
const PIPELINE_LEN: usize = 4;
const WORKER_COUNT: usize = 4;
const CYCLES_PER_WORKER: usize = 15;
const TAKEOVER_COUNT: usize = 16;
const READ_ITERATIONS: usize = 5;
const POST_COMPACT_CYCLES: usize = 20;
const EXPECTED_TOTAL_CLAIMS: usize =
    WORKER_COUNT * CYCLES_PER_WORKER + TAKEOVER_COUNT * 2 + POST_COMPACT_CYCLES;

/// Removes the benchmark's throwaway directory on drop so nothing is left behind.
struct RemoveDirOnDrop(PathBuf);

impl Drop for RemoveDirOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn base_instant() -> Instant {
    Instant::from_civil(2026, 1, 15, 9, 0, 0, 0, Some(0)).expect("fixed instant stands")
}

fn task_id(index: usize) -> String {
    format!("task-{index:05}")
}

fn task_index(id: &str) -> usize {
    let digits = id
        .strip_prefix("task-")
        .expect("synthetic task id has task- prefix");
    digits.parse().expect("synthetic task index parses")
}

fn task_stage(id: &str) -> usize {
    task_index(id) % PIPELINE_LEN
}

/// Returns the DAG prerequisites for `index` in a four-stage diamond pipeline.
///
/// Stage 0 is the root, stages 1 and 2 fan out in parallel from stage 0, and
/// stage 3 joins stages 1 and 2.
fn prerequisites(index: usize) -> Vec<String> {
    match index % PIPELINE_LEN {
        0 => Vec::new(),
        1 => vec![task_id(index - 1)],
        2 => vec![task_id(index - 2)],
        _ => vec![task_id(index - 2), task_id(index - 1)],
    }
}

fn build_synthetic_backlog() -> (Vec<OfferSpec>, usize) {
    let mut specs = Vec::with_capacity(TASK_COUNT);
    let mut edge_count = 0usize;

    for i in 0..TASK_COUNT {
        let pipeline = i / PIPELINE_LEN;
        let stage = i % PIPELINE_LEN;
        let priority = (pipeline % 4) as u8;

        let mut tags = vec!["linux".to_string()];
        if pipeline.is_multiple_of(2) {
            tags.push("gpu".to_string());
        } else {
            tags.push("cpu".to_string());
        }
        if pipeline.is_multiple_of(5) {
            tags.push("arm64".to_string());
        }

        let depends_on = prerequisites(i);
        edge_count += depends_on.len();

        let max_takeovers = if i.is_multiple_of(10) { Some(2) } else { None };
        let spec = OfferSpec::new(
            task_id(i),
            format!("synthetic pipeline {pipeline:04} stage {stage}"),
        )
        .with_priority(priority)
        .with_tags(tags)
        .with_depends_on(depends_on)
        .with_max_takeovers(max_takeovers);
        specs.push(spec);
    }

    (specs, edge_count)
}

struct PhaseStats {
    name: &'static str,
    ops: usize,
    wall: Duration,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
}

fn percentile_ms(sorted: &[Duration], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    let clamped = idx.min(sorted.len() - 1);
    sorted[clamped].as_secs_f64() * 1000.0
}

fn sum_durations(samples: &[Duration]) -> Duration {
    samples.iter().copied().sum()
}

fn summarize(name: &'static str, wall: Duration, mut samples: Vec<Duration>) -> PhaseStats {
    samples.sort_unstable();
    let ops = samples.len();
    PhaseStats {
        name,
        ops,
        wall,
        p50_ms: percentile_ms(&samples, 0.50),
        p95_ms: percentile_ms(&samples, 0.95),
        p99_ms: percentile_ms(&samples, 0.99),
    }
}

fn print_row(stats: &PhaseStats) {
    let total_ms = stats.wall.as_secs_f64() * 1000.0;
    let ops_per_sec = if stats.wall.as_secs_f64() > 0.0 {
        stats.ops as f64 / stats.wall.as_secs_f64()
    } else {
        0.0
    };
    println!(
        "{:<28} {:>7} {:>10.2} {:>11.2} {:>9.2} {:>9.2} {:>9.2}",
        stats.name, stats.ops, total_ms, ops_per_sec, stats.p50_ms, stats.p95_ms, stats.p99_ms
    );
}

#[derive(Default)]
struct ClaimLedger {
    seen_epochs: HashMap<String, Vec<i128>>,
    active_claims: HashSet<String>,
    completed_items: HashSet<String>,
    dependent_tasks_claimed: HashSet<String>,
    double_claims: usize,
    total_claims: usize,
}

impl ClaimLedger {
    fn record_claim(&mut self, item: &str, epoch: i128) {
        assert!(
            !self.completed_items.contains(item),
            "completed item {item} was claimed again"
        );
        self.total_claims += 1;
        if task_stage(item) > 0 {
            self.dependent_tasks_claimed.insert(item.to_string());
        }
        if !self.active_claims.insert(item.to_string()) {
            self.double_claims += 1;
        }
        self.seen_epochs
            .entry(item.to_string())
            .or_default()
            .push(epoch);
    }

    fn record_complete(&mut self, item: &str) {
        self.active_claims.remove(item);
        self.completed_items.insert(item.to_string());
    }

    fn record_expiry(&mut self, item: &str) {
        self.active_claims.remove(item);
    }

    fn epochs_strictly_monotonic(&self) -> bool {
        self.seen_epochs.values().all(|epochs| {
            !epochs.is_empty() && epochs[0] >= 1 && epochs.windows(2).all(|pair| pair[1] > pair[0])
        })
    }
}

/// Replay committed, sequence-ordered history events to verify that no task is
/// ever claimed after completion and no dependent is claimed before every DAG
/// prerequisite has completed.
fn verify_history_dag_order(events: &[Event], completed: &mut HashSet<String>) -> usize {
    let mut violations = 0usize;
    for event in events {
        match event.kind.as_str() {
            "claimed" | "taken_over" => {
                if completed.contains(&event.item) {
                    violations += 1;
                }
                let idx = task_index(&event.item);
                for prereq in prerequisites(idx) {
                    if !completed.contains(&prereq) {
                        violations += 1;
                    }
                }
            }
            "completed" => {
                completed.insert(event.item.clone());
            }
            _ => {}
        }
    }
    violations
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let unique_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "dibs-bench-10k-{}-{unique_nanos}",
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    let _cleanup = RemoveDirOnDrop(dir.clone());

    let registry_path = dir.join("swarm-10k.json");
    let archive_path = dir.join("swarm-10k-archive.jsonl");
    let registry = Arc::new(Registry::new(registry_path.clone()));

    let t0 = base_instant();
    let (specs, dag_edges) = build_synthetic_backlog();
    assert_eq!(specs.len(), TASK_COUNT);

    // Phase 1, atomic batch offer of 10,000 tasks.
    let offer_start = WallInstant::now();
    let offered = registry.offer_many(&specs, &t0)?;
    let offer_elapsed = offer_start.elapsed();
    assert_eq!(offered.len(), TASK_COUNT);
    let initial_bytes = std::fs::metadata(&registry_path)?.len();

    // Phase 2, full-backlog board and filtered ready reads before compaction.
    let mut board_samples = Vec::with_capacity(READ_ITERATIONS);
    for _ in 0..READ_ITERATIONS {
        let s = WallInstant::now();
        let rows = registry.board(&t0)?;
        board_samples.push(s.elapsed());
        assert_eq!(rows.len(), TASK_COUNT);
    }
    let board_pre_stats = summarize(
        "board (pre-compact)",
        sum_durations(&board_samples),
        board_samples,
    );

    let gpu_tags = vec!["linux".to_string(), "gpu".to_string()];
    let mut ready_samples = Vec::with_capacity(READ_ITERATIONS);
    for _ in 0..READ_ITERATIONS {
        let s = WallInstant::now();
        let ready = registry.ready(&gpu_tags, &t0)?;
        ready_samples.push(s.elapsed());
        assert_eq!(ready.len(), TASK_COUNT / PIPELINE_LEN / 2);
    }
    let ready_pre_stats = summarize(
        "ready (pre-compact)",
        sum_durations(&ready_samples),
        ready_samples,
    );

    // Phase 3, multi-worker concurrent claim_next_with_tags, renew, and complete cycles.
    let ledger = Arc::new(Mutex::new(ClaimLedger::default()));
    let claim_samples = Arc::new(Mutex::new(Vec::new()));
    let renew_samples = Arc::new(Mutex::new(Vec::new()));
    let complete_samples = Arc::new(Mutex::new(Vec::new()));
    let t_work = t0.plus_seconds(10);

    let swarm_start = WallInstant::now();
    let mut handles = Vec::with_capacity(WORKER_COUNT);
    for worker_idx in 0..WORKER_COUNT {
        let registry = Arc::clone(&registry);
        let ledger = Arc::clone(&ledger);
        let claim_samples = Arc::clone(&claim_samples);
        let renew_samples = Arc::clone(&renew_samples);
        let complete_samples = Arc::clone(&complete_samples);

        handles.push(thread::spawn(move || -> dibs::Result<()> {
            let holder = format!("worker-{worker_idx}");
            let tags = if worker_idx.is_multiple_of(2) {
                vec!["linux".to_string(), "gpu".to_string()]
            } else {
                vec!["linux".to_string(), "cpu".to_string()]
            };

            for step in 0..CYCLES_PER_WORKER {
                let now = t_work.plus_seconds((step as i64) * 5);

                let c0 = WallInstant::now();
                let granted = registry.claim_next_with_tags(&holder, 300, &tags, &now)?;
                let c_dt = c0.elapsed();
                {
                    let mut guard = ledger.lock().expect("ledger lock");
                    guard.record_claim(&granted.item, granted.epoch);
                }
                claim_samples.lock().expect("claim samples").push(c_dt);

                let r0 = WallInstant::now();
                let _ = registry.renew(
                    &granted.item,
                    &holder,
                    &granted.token,
                    &Value::Int(granted.epoch),
                    300,
                    &now.plus_seconds(1),
                )?;
                renew_samples
                    .lock()
                    .expect("renew samples")
                    .push(r0.elapsed());

                let d0 = WallInstant::now();
                registry.complete(
                    &granted.item,
                    &holder,
                    &granted.token,
                    &Value::Int(granted.epoch),
                    &now.plus_seconds(2),
                )?;
                let d_dt = d0.elapsed();
                {
                    let mut guard = ledger.lock().expect("ledger lock");
                    guard.record_complete(&granted.item);
                }
                complete_samples
                    .lock()
                    .expect("complete samples")
                    .push(d_dt);
            }
            Ok(())
        }));
    }
    for handle in handles {
        handle.join().expect("worker thread joined")?;
    }
    let swarm_elapsed = swarm_start.elapsed();

    let mut c_vec = std::mem::take(&mut *claim_samples.lock().expect("claim samples"));
    let mut r_vec = std::mem::take(&mut *renew_samples.lock().expect("renew samples"));
    let mut d_vec = std::mem::take(&mut *complete_samples.lock().expect("complete samples"));

    let mut swarm_all_samples = Vec::with_capacity(c_vec.len() + r_vec.len() + d_vec.len());
    swarm_all_samples.extend_from_slice(&c_vec);
    swarm_all_samples.extend_from_slice(&r_vec);
    swarm_all_samples.extend_from_slice(&d_vec);
    let swarm_all_stats = summarize("swarm_4w (all mutations)", swarm_elapsed, swarm_all_samples);

    c_vec.sort_unstable();
    r_vec.sort_unstable();
    d_vec.sort_unstable();

    // Phase 4, lazy expiry, takeover at epoch 2, and stale-token fencing.
    let t_expire_claim = t0.plus_seconds(1_000);
    let mut abandoned = Vec::with_capacity(TAKEOVER_COUNT);
    for idx in 0..TAKEOVER_COUNT {
        let holder = format!("stale-worker-{idx}");
        let granted = registry.claim_next(&holder, 60, &t_expire_claim)?;
        ledger
            .lock()
            .expect("ledger lock")
            .record_claim(&granted.item, granted.epoch);
        abandoned.push(granted);
    }

    // Advance the logical instant past every 60-second lease without sleeping.
    let t_takeover = t_expire_claim.plus_seconds(120);
    for grant in &abandoned {
        ledger
            .lock()
            .expect("ledger lock")
            .record_expiry(&grant.item);
    }

    let mut takeover_samples = Vec::with_capacity(TAKEOVER_COUNT);
    let mut stale_refusal_samples = Vec::with_capacity(TAKEOVER_COUNT);
    let mut takeover_complete_samples = Vec::with_capacity(TAKEOVER_COUNT);
    let mut stale_refusals = 0usize;

    for (idx, old_grant) in abandoned.iter().enumerate() {
        let new_holder = format!("rescue-worker-{}", idx % WORKER_COUNT);
        let s = WallInstant::now();
        let taken = registry.claim(&old_grant.item, &new_holder, 300, &t_takeover)?;
        takeover_samples.push(s.elapsed());
        assert_eq!(taken.epoch, old_grant.epoch + 1);
        ledger
            .lock()
            .expect("ledger lock")
            .record_claim(&taken.item, taken.epoch);

        let f0 = WallInstant::now();
        let stale_res = registry.complete(
            &old_grant.item,
            &old_grant.holder,
            &old_grant.token,
            &Value::Int(old_grant.epoch),
            &t_takeover,
        );
        stale_refusal_samples.push(f0.elapsed());
        assert!(
            matches!(stale_res, Err(Error::Refusal(_))),
            "stale completion on {} must be refused with Error::Refusal, got {:?}",
            old_grant.item,
            stale_res
        );
        stale_refusals += 1;

        let c0 = WallInstant::now();
        registry.complete(
            &taken.item,
            &new_holder,
            &taken.token,
            &Value::Int(taken.epoch),
            &t_takeover.plus_seconds(1),
        )?;
        takeover_complete_samples.push(c0.elapsed());
        ledger
            .lock()
            .expect("ledger lock")
            .record_complete(&taken.item);
    }
    let takeover_stats = summarize(
        "takeover claim (e1->e2)",
        sum_durations(&takeover_samples),
        takeover_samples,
    );
    let stale_refusal_stats = summarize(
        "stale complete refusal",
        sum_durations(&stale_refusal_samples),
        stale_refusal_samples,
    );
    let takeover_complete_stats = summarize(
        "complete (post-takeover)",
        sum_durations(&takeover_complete_samples),
        takeover_complete_samples,
    );

    // Phase 5, history compaction and post-compaction performance.
    let pre_compact_bytes = std::fs::metadata(&registry_path)?.len();
    let history_before = registry.history(None)?;
    let mut hist_completed = HashSet::new();
    let mut dag_order_violations = verify_history_dag_order(&history_before, &mut hist_completed);

    let last_seq = history_before
        .last()
        .map(|ev| ev.seq as u64)
        .expect("history is non-empty");
    let t_compact = t_takeover.plus_seconds(10);

    let compact_start = WallInstant::now();
    let compact_summary = registry.compact(last_seq, &archive_path, &t_compact)?;
    let compact_elapsed = compact_start.elapsed();
    let post_compact_bytes = std::fs::metadata(&registry_path)?.len();
    let archive_bytes = std::fs::metadata(&archive_path)?.len();

    let mut board_post_samples = Vec::with_capacity(READ_ITERATIONS);
    for _ in 0..READ_ITERATIONS {
        let s = WallInstant::now();
        let rows = registry.board(&t_compact)?;
        board_post_samples.push(s.elapsed());
        assert_eq!(
            rows.len(),
            TASK_COUNT - (WORKER_COUNT * CYCLES_PER_WORKER) - TAKEOVER_COUNT
        );
    }
    let board_post_stats = summarize(
        "board (post-compact)",
        sum_durations(&board_post_samples),
        board_post_samples,
    );

    let mut post_claim_samples = Vec::with_capacity(POST_COMPACT_CYCLES);
    let mut post_complete_samples = Vec::with_capacity(POST_COMPACT_CYCLES);
    for step in 0..POST_COMPACT_CYCLES {
        let now = t_compact.plus_seconds(1 + step as i64);
        let s = WallInstant::now();
        let granted = registry.claim_next("post-worker-0", 300, &now)?;
        post_claim_samples.push(s.elapsed());
        ledger
            .lock()
            .expect("ledger lock")
            .record_claim(&granted.item, granted.epoch);

        let d0 = WallInstant::now();
        registry.complete(
            &granted.item,
            "post-worker-0",
            &granted.token,
            &Value::Int(granted.epoch),
            &now.plus_seconds(1),
        )?;
        post_complete_samples.push(d0.elapsed());
        ledger
            .lock()
            .expect("ledger lock")
            .record_complete(&granted.item);
    }
    let post_claim_stats = summarize(
        "claim_next (post-compact)",
        sum_durations(&post_claim_samples),
        post_claim_samples,
    );
    let post_complete_stats = summarize(
        "complete (post-compact)",
        sum_durations(&post_complete_samples),
        post_complete_samples,
    );

    let history_after = registry.history(None)?;
    dag_order_violations += verify_history_dag_order(&history_after, &mut hist_completed);

    let ledger = ledger.lock().expect("ledger lock");
    assert_eq!(ledger.total_claims, EXPECTED_TOTAL_CLAIMS);
    assert_eq!(ledger.double_claims, 0, "double claim detected");
    assert_eq!(
        dag_order_violations, 0,
        "DAG prerequisite ordering violation detected"
    );
    assert!(
        ledger.epochs_strictly_monotonic(),
        "fencing epochs must start at >= 1 and remain strictly monotonic"
    );
    assert_eq!(stale_refusals, TAKEOVER_COUNT);
    assert!(
        !ledger.dependent_tasks_claimed.is_empty(),
        "at least one distinct DAG dependent must unblock and be claimed"
    );

    let offer_ops_per_sec = if offer_elapsed.as_secs_f64() > 0.0 {
        TASK_COUNT as f64 / offer_elapsed.as_secs_f64()
    } else {
        0.0
    };
    let compact_events_per_sec = if compact_elapsed.as_secs_f64() > 0.0 {
        compact_summary.archived_count as f64 / compact_elapsed.as_secs_f64()
    } else {
        0.0
    };

    println!("dibs 10,000-task swarm benchmark");
    println!("tasks_offered={TASK_COUNT} dag_edges={dag_edges} workers={WORKER_COUNT}");
    println!(
        "batch_offer_ms={:.2} batch_offer_tasks_per_sec={:.2}",
        offer_elapsed.as_secs_f64() * 1000.0,
        offer_ops_per_sec
    );
    println!(
        "compact_ms={:.2} archived_events={} remaining_events={} compact_events_per_sec={:.2}",
        compact_elapsed.as_secs_f64() * 1000.0,
        compact_summary.archived_count,
        compact_summary.remaining_count,
        compact_events_per_sec
    );
    println!(
        "registry_bytes_initial={} registry_bytes_pre_compact={} registry_bytes_post_compact={} archive_bytes={}",
        initial_bytes, pre_compact_bytes, post_compact_bytes, archive_bytes
    );
    println!();
    println!(
        "{:<28} {:>7} {:>10} {:>11} {:>9} {:>9} {:>9}",
        "operation", "ops", "total_ms", "ops_per_sec", "p50_ms", "p95_ms", "p99_ms"
    );
    println!("{}", "-".repeat(90));
    print_row(&board_pre_stats);
    print_row(&ready_pre_stats);
    print_row(&swarm_all_stats);
    print_row(&takeover_stats);
    print_row(&stale_refusal_stats);
    print_row(&takeover_complete_stats);
    print_row(&board_post_stats);
    print_row(&post_claim_stats);
    print_row(&post_complete_stats);
    println!();
    println!(
        "swarm_4w_latency_ms claim_next=(p50={:.2} p95={:.2} p99={:.2}) renew=(p50={:.2} p95={:.2} p99={:.2}) complete=(p50={:.2} p95={:.2} p99={:.2})",
        percentile_ms(&c_vec, 0.50),
        percentile_ms(&c_vec, 0.95),
        percentile_ms(&c_vec, 0.99),
        percentile_ms(&r_vec, 0.50),
        percentile_ms(&r_vec, 0.95),
        percentile_ms(&r_vec, 0.99),
        percentile_ms(&d_vec, 0.50),
        percentile_ms(&d_vec, 0.95),
        percentile_ms(&d_vec, 0.99),
    );
    println!(
        "invariants claims_accounted={} dag_dependents_claimed={} dag_order_violations={} double_claims={} monotonic_epochs={} stale_completions_refused={}",
        ledger.total_claims,
        ledger.dependent_tasks_claimed.len(),
        dag_order_violations,
        ledger.double_claims,
        ledger.epochs_strictly_monotonic(),
        stale_refusals
    );

    Ok(())
}
