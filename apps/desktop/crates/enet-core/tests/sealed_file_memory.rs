//! EXP-2969: the largest file goes from path to path with a few blocks in
//! memory. Counted by this binary's own allocator, so it is one test alone.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use enet_core::sealed_file::{open_file, seal_file, sealed_file_bytes, MAX_FILE_BYTES};

struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        PEAK.fetch_max(HELD.fetch_add(layout.size(), Relaxed) + layout.size(), Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn peak_of<T>(what: &str, work: impl FnOnce() -> T) -> (T, usize) {
    let before = HELD.load(Relaxed);
    PEAK.store(before, Relaxed);
    let start = Instant::now();
    let done = work();
    let peak = PEAK.load(Relaxed) - before;
    println!("{what}: peak {} KiB, {} ms", peak / 1024, start.elapsed().as_millis());
    (done, peak)
}

#[test]
fn the_largest_file_needs_a_few_blocks_of_memory() {
    let folder = std::env::temp_dir().join(format!("exp-sealed-memory-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let at = |name: &str| folder.join(name);
    let byte = |i: u64| (i * 31 + (i >> 8) + 7) as u8;
    let mut plain = BufWriter::new(File::create(at("plain")).unwrap());
    for i in 0..MAX_FILE_BYTES {
        plain.write_all(&[byte(i)]).unwrap();
    }
    plain.into_inner().unwrap();

    let (entry, sealing) = peak_of("seal 50 MB", || seal_file(&at("plain"), &at("sealed")).unwrap());
    assert_eq!(entry.size, MAX_FILE_BYTES);
    assert_eq!(fs::metadata(at("sealed")).unwrap().len(), sealed_file_bytes(MAX_FILE_BYTES));
    let ((), opening) = peak_of("open 50 MB", || open_file(&entry, &at("sealed"), &at("opened")).unwrap());
    let mut opened = 0;
    for (i, b) in BufReader::new(File::open(at("opened")).unwrap()).bytes().enumerate() {
        assert_eq!(b.unwrap(), byte(i as u64), "byte {i}");
        opened += 1;
    }
    assert_eq!(opened, MAX_FILE_BYTES);
    fs::remove_dir_all(&folder).unwrap();
    for peak in [sealing, opening] {
        assert!(peak < 512 * 1024, "{peak} bytes at once");
    }
}
