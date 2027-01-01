//! Fixed-input microbenchmarks shared with the initial release via scripts/measure.sh.
use super::queue::Queue;
use crate::Mode;
use purr_top::{
    model::{Column, GpuRole, JobRecord, JobState},
    monitor::{Feed, Snapshot},
    panel,
    templates::Settings,
};
use std::{hint::black_box, sync::Arc, time::Instant};

fn dataset(n: usize, tick: u64, turnover: usize) -> Arc<Snapshot> {
    let jobs = (0..n)
        .map(|i| {
            let key = ((i * 7919) % n) + turnover;
            JobRecord {
                id: format!("{}_{}", 44000 + key / 32, key % 32),
                name: format!("image-feature-{key}"),
                user: format!("user-{}", key % 7),
                partition: if key.is_multiple_of(6) {
                    "sweep"
                } else {
                    "main"
                }
                .into(),
                state: if key.is_multiple_of(11) {
                    JobState::Pending
                } else {
                    JobState::Running
                },
                priority: (key % 43) as u32,
                nodes: vec![format!("gpu-{:03}", key % 32)],
                cpus: 4,
                gpus: 1,
                gpu_type: Some("H100".into()),
                gpu_role: key.is_multiple_of(6).then_some(GpuRole::SpareGuest),
                memory_gb: 16,
                elapsed_secs: (key % 21600) as u64 + tick,
                time_limit_secs: 28800,
                reclaim_reason: None,
                submitted_at: 1234,
                started_at: Some(1235),
            }
        })
        .collect();
    Arc::new(Snapshot {
        jobs,
        synced: Some(Instant::now()),
        ..Snapshot::default()
    })
}

fn time(label: &str, size: usize, repetitions: usize, mut f: impl FnMut(usize)) {
    for i in 0..4 {
        f(i);
    }
    let mut samples = [0_u128; 15];
    for sample in &mut samples {
        let start = Instant::now();
        for i in 0..repetitions {
            f(black_box(i));
        }
        *sample = start.elapsed().as_nanos() / repetitions as u128;
    }
    samples.sort();
    println!(
        "measurement,{label},{size},{},{},{}",
        samples[7], samples[1], samples[13]
    );
}

#[test]
#[ignore = "owner=performance use the release profile and a quiet worker"]
fn measure_queue_paths() {
    println!();
    let settings = Settings::default();
    for n in [24, 1000, 25000] {
        let a = dataset(n, 0, 0);
        let b = dataset(n, 1, 0);
        let c = dataset(n, 1, 1);
        let feed = Feed {
            snapshot: a.clone(),
            offline: None,
        };
        let runs = match n {
            24 => 512,
            1000 => 48,
            _ => 4,
        };
        time("panel", n, runs, |_| {
            black_box(panel::frame(
                Mode::Cli,
                black_box(&settings),
                black_box(&feed),
            ));
        });
        let mut q = Queue::new(Mode::Cli);
        q.replace(a.clone());
        q.selected = Some(a.jobs[n / 2].id.clone());
        time("tick", n, runs, |i| {
            q.replace(if i % 2 == 0 { b.clone() } else { a.clone() });
            black_box(&q);
        });
        time("navigation", n, runs * 4, |i| {
            black_box(q.navigate(i % 2 == 0));
        });
        time("turnover", n, runs, |i| {
            q.replace(if i % 2 == 0 { c.clone() } else { a.clone() });
            black_box(&q);
        });
        time("search", n, runs, |i| {
            q.filter.search = if i % 2 == 0 { "Feature-1" } else { "gpu-012" }.into();
            q.reindex(true);
            black_box(&q);
        });
        q.filter.search.clear();
        q.sort = Column::Priority;
        q.reindex(true);
        time("priority", n, runs, |i| {
            q.replace(if i % 2 == 0 { b.clone() } else { a.clone() });
            black_box(&q);
        });
        let ctx = egui::Context::default();
        super::theme::fonts(&ctx);
        let palette = super::theme::Palette::current(&ctx, &settings);
        palette.apply(&ctx);
        let mut options = settings.clone();
        time("frame", n, 12, |_| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1240., 780.),
                )),
                ..Default::default()
            };
            // The same harness runs against both the initial and current egui.
            ctx.begin_pass(input);
            {
                let mut ui = egui::Ui::new(ctx.clone(), egui::Id::NULL, egui::UiBuilder::new());
                black_box(q.show(&mut ui, palette, &mut options));
            }
            black_box(ctx.end_pass()).textures_delta.clear();
        });
    }
}
