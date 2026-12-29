use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = System.alloc(l);
        if !p.is_null() {
            let n = LIVE.fetch_add(l.size(), SeqCst) + l.size();
            PEAK.fetch_max(n, SeqCst);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), SeqCst);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let q = System.realloc(p, l, n);
        if !q.is_null() {
            let live = LIVE.fetch_add(n, SeqCst) + n - l.size();
            LIVE.fetch_sub(l.size(), SeqCst);
            PEAK.fetch_max(live, SeqCst);
        }
        q
    }
}
#[global_allocator]
static ALLOC: Counting = Counting;
#[test]
fn long_label_and_group_peak_budgets() {
    let label = "9".repeat(16_000);
    let mut input=format!("lrsync v1\nsection a\nl{label} 000000..001000 \"a\"\nsection b\nl1{label} 000000..001000 \"b\"\n");
    for i in 0..35_000 {
        input.push_str(&format!("rel rhyme r{i} a b\n"));
    }
    assert!(input.len() < 1_048_576);
    let start = LIVE.load(SeqCst);
    PEAK.store(start, SeqCst);
    let d = lrsync_core::parse(&input).unwrap();
    let c = lrsync_core::canonicalize(&d);
    let used = PEAK.load(SeqCst) - start;
    eprintln!("long-label peak bytes: {used}; budget: 67108864");
    assert!(used < 64 * 1024 * 1024, "peak {used}");
    assert!(c.contains("r34999"));

    for group in ["voice", "stage"] {
        let mut input = String::from("lrsync v1\nsection verse\nl1 000000..000000 \"vefa\"\n");
        for i in 0.. {
            let row = match group {
                "voice" => format!("voice v{i} feature \"Vale\" l1 ~shade\n"),
                _ => format!("stage s{i} l1 ~shade\n"),
            };
            if input.len() + row.len() + 30 > 1_048_576 {
                break;
            }
            input.push_str(&row);
        }
        if group == "stage" {
            input.push_str("expr l1 ~justify(center)\n");
        }
        let start = LIVE.load(SeqCst);
        PEAK.store(start, SeqCst);
        let parsed = lrsync_core::parse(&input).unwrap();
        let used = PEAK.load(SeqCst) - start;
        let budget = 4 * input.len() + 16 * 1_048_576;
        assert!(
            used <= budget,
            "{group}: peak {used} bytes, budget {budget}"
        );
        assert!(!parsed.warnings().is_empty());
    }
}
