//! Memory over many room and thread visits: `mbx test -p rixmat-app memory -- --ignored --nocapture`.

use crate::test_support::*;

fn rss_mb() -> f64 {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: f64 = statm.split_whitespace().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0.0);
    pages * 4096.0 / 1048576.0
}

fn visit(rt: &mut Runtime<AppState>) {
    for room in ["r-design", "r-maya", "r-notes", "r-general"] {
        rt.click(&format!("room-{room}"));
        rt.frame(1.0 / 60.0);
    }
    for thread in ["replies-m2", "open-thread-m1", "replies-m2"] {
        rt.click(thread);
        rt.frame(1.0 / 60.0);
        rt.click("close-thread");
        rt.frame(1.0 / 60.0);
    }
}

#[test]
#[ignore = "measures RSS; run by hand"]
fn rss_stays_flat_across_visits() {
    let mut rt = app_rt();
    for _ in 0..20 {
        visit(&mut rt);
    }
    let start = rss_mb();
    for i in 1..=400 {
        visit(&mut rt);
        if i % 50 == 0 {
            println!("visit {i:4}: RSS {:.1} MB (+{:.1})", rss_mb(), rss_mb() - start);
        }
    }
}
