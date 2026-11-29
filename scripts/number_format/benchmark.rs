//! Build with rustc --edition=2021 -O scripts/number_format/benchmark.rs -o itn-bench
#[path = "../../src-tauri/src/services/number_format.rs"]
mod number_format;

use number_format::format_numbers;
use std::hint::black_box;
use std::time::Instant;

fn main() {
    let sample =
        "明天上午九点二十五分集合，记得带苹果十三 Pro Max。十二生肖的书也带上，一共十三本。";
    let plain = "等候区设在图书馆正门，沿楼梯上去就能找到教室。";
    for (label, input) in [
        ("short", sample.to_owned()),
        ("mixed_x32", sample.repeat(32)),
        ("mixed_x104", sample.repeat(104)),
        ("plain_x32", plain.repeat(32)),
    ] {
        let mut times = Vec::new();
        for _ in 0..8 {
            black_box(format_numbers(black_box(&input)));
        }
        // Amortize timer resolution and retain the distribution across batches.
        for _ in 0..101 {
            let start = Instant::now();
            for _ in 0..32 {
                black_box(format_numbers(black_box(&input)));
            }
            times.push(start.elapsed().as_nanos() / 32);
        }
        times.sort_unstable();
        println!(
            "{label} chars={} bytes={} p50_ns={} p95_ns={}",
            input.chars().count(),
            input.len(),
            times[50],
            times[95]
        );
    }
}
