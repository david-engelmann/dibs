//! A first run of the dibs library against a fresh registry file.
//!
//! Two worker threads race `claim_next` on one backlog and each wins a
//! different task. A third task is claimed under a short lease that
//! lapses, a second holder takes it over at the next fencing epoch, and
//! the first holder's late `complete` is refused because the standing
//! lease now belongs to the second holder. Every instant is fixed, so
//! the printed output is the same on every run. The bearer tokens are
//! random and are never printed.
//!
//! Run it from a clone with `cargo run --example first_claim`.

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;

use dibs::{Instant, OfferSpec, Registry, Value};

fn at(hour: i64, minute: i64, second: i64) -> Instant {
    Instant::from_civil(2026, 1, 15, hour, minute, second, 0, Some(0))
        .expect("the fixed instant stands")
}

/// Removes the example's temporary directory when `main` returns,
/// whether it succeeds, fails early, or unwinds.
struct RemoveDirOnDrop(PathBuf);

impl Drop for RemoveDirOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("dibs-first-claim-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let _cleanup = RemoveDirOnDrop(dir.clone());
    let path: PathBuf = dir.join("backlog.json");
    let registry = Arc::new(Registry::new(path));

    let t0 = at(9, 0, 0);
    let offered = registry.offer_many(
        &[
            OfferSpec::new("build-core", "compile the core crate"),
            OfferSpec::new("write-docs", "draft the user guide"),
        ],
        &t0,
    )?;
    println!("offered {}", offered.join(", "));

    let workers: Vec<_> = ["worker-a", "worker-b"]
        .into_iter()
        .map(|holder| {
            let registry = Arc::clone(&registry);
            thread::spawn(move || registry.claim_next(holder, 600, &t0))
        })
        .collect();
    let mut won = Vec::new();
    for worker in workers {
        let granted = worker.join().expect("the worker thread ran")?;
        won.push(granted.item);
    }
    won.sort();
    println!("two workers claimed two distinct items: {}", won.join(", "));

    registry.offer("water-plants", "twice a week", &t0)?;
    let first = registry.claim("water-plants", "carol", 60, &t0)?;
    println!(
        "carol holds water-plants at epoch {} until {}",
        first.epoch,
        dibs::format_instant(&first.expires_at)
    );

    let later = at(9, 5, 0);
    let second = registry.claim("water-plants", "dave", 600, &later)?;
    println!(
        "dave took water-plants over at epoch {} after carol's lease lapsed",
        second.epoch
    );

    match registry.complete(
        "water-plants",
        "carol",
        &first.token,
        &Value::Int(first.epoch),
        &later,
    ) {
        Ok(()) => println!("unexpected, carol's stale lease completed"),
        Err(refusal) => println!(
            "carol's late complete is refused, exit {}, {}",
            refusal.exit_code(),
            refusal.message()
        ),
    }

    registry.complete(
        "water-plants",
        "dave",
        &second.token,
        &Value::Int(second.epoch),
        &later,
    )?;
    for event in registry.history(Some("water-plants"))? {
        println!(
            "{} {} holder={} epoch={}",
            event.seq,
            event.kind,
            event.holder.as_deref().unwrap_or("-"),
            event.epoch
        );
    }

    Ok(())
}
