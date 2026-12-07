//! Real collector + engine under real CPU load. Ignored by default because it saturates the
//! machine for about 20 s. Run: `cargo test --test live_cpu_load -- --ignored --nocapture`
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use system_vitals_lib::collector::Collector;
use system_vitals_lib::engine::{Thresholds, analyze};

/// Stops the burner threads even if the test panics.
struct Burners(Arc<AtomicBool>);

impl Burners {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        Self(stop)
    }
}

impl Drop for Burners {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
#[ignore = "saturates all CPU cores"]
fn sustained_load_produces_a_cpu_finding() {
    let mut collector = Collector::new();
    let _burners = Burners::start();
    let window: Vec<_> = (0..16)
        .map(|_| {
            std::thread::sleep(Duration::from_secs(1));
            collector.sample(8)
        })
        .collect();

    let report = analyze(&window, &Thresholds::default());
    for f in &report.findings {
        println!("{} (confidence {:.2})", f.id, f.confidence);
        f.evidence.iter().for_each(|e| println!("  {e}"));
    }
    println!("overall score: {:?}", report.overall);

    let cpu = report
        .findings
        .iter()
        .find(|f| f.id == "CPU-SUSTAINED-001")
        .expect("no sustained CPU finding under full load");
    assert!(
        cpu.affected_processes
            .iter()
            .any(|p| p.starts_with("live_cpu_load")),
        "load source not identified: {:?}",
        cpu.affected_processes
    );
}
