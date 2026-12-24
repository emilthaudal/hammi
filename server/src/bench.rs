//! Timings of the simulation, see scripts/bench.sh.

use std::hint::black_box;
use std::time::Instant;

use chrono::{Duration, TimeZone, Utc};

use crate::game::{Ctx, Pet};

#[test]
#[ignore = "a benchmark, see scripts/bench.sh"]
fn bench_tick() {
    let start = Utc.with_ymd_and_hms(2026, 6, 1, 10, 0, 0).unwrap();
    let mut grown = Pet::new(start, 0.0);
    grown.find_egg(start);
    let mut ctx = Ctx { tz: chrono_tz::Europe::Copenhagen, special_days: &[], meadow: &[7], friends: &[8], roll: &mut || 1.0 };
    grown.tick(start + Duration::days(5), &mut ctx);
    // A look brings the pet at most a minute on; a server that was down has more to catch up.
    for (name, step, times) in [("one minute", Duration::minutes(1), 200_000), ("30 days", Duration::days(30), 20)] {
        let mut pet = grown.clone();
        let began = Instant::now();
        for _ in 0..times {
            let to = pet.last_tick + step;
            black_box(pet.tick(to, &mut ctx));
        }
        println!("tick {name}: {:.3} µs", began.elapsed().as_secs_f64() * 1e6 / times as f64);
    }
}
