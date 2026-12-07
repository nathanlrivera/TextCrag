use crag_core::{BufferId, FileEncoding, LineEnding, TextBuffer, LARGE_FILE_THRESHOLD_BYTES};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct TrackingAlloc;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static GLOBAL: TrackingAlloc = TrackingAlloc;

fn record_alloc(size: usize) {
    let cur = LIVE_BYTES.fetch_add(size, Ordering::SeqCst) + size;
    let mut peak = PEAK_BYTES.load(Ordering::SeqCst);
    while cur > peak {
        match PEAK_BYTES.compare_exchange_weak(peak, cur, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break,
            Err(actual) => peak = actual,
        }
    }
}

unsafe impl GlobalAlloc for TrackingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: Delegates directly to the system allocator with the requested layout.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record_alloc(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Delegates directly to the system allocator for a pointer previously allocated by it.
        unsafe { System.dealloc(ptr, layout) };
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::SeqCst);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: Delegates directly to the system allocator with valid prior pointer/layout.
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            if new_size >= layout.size() {
                record_alloc(new_size - layout.size());
            } else {
                LIVE_BYTES.fetch_sub(layout.size() - new_size, Ordering::SeqCst);
            }
        }
        new_ptr
    }
}

#[test]
fn large_file_from_file_avoids_extra_full_file_allocation() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("big_4mib.txt");

    let line = b"const VALUE_ROW_LINE: usize = 1234567890;\r\n";
    let target_bytes = 4 * 1024 * 1024 + 4096;
    let mut content = Vec::with_capacity(target_bytes);
    while content.len() < target_bytes {
        content.extend_from_slice(line);
    }
    let file_bytes = content.len();
    assert!(file_bytes as u64 >= LARGE_FILE_THRESHOLD_BYTES);
    std::fs::write(&path, &content).expect("write large file");
    drop(content);

    // Warm allocator baseline and reset peak right before TextBuffer::from_file
    let baseline = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(baseline, Ordering::SeqCst);

    let buf = TextBuffer::from_file(BufferId(1), &path).expect("from_file");
    let peak = PEAK_BYTES.load(Ordering::SeqCst);
    let peak_delta = peak.saturating_sub(baseline);

    assert!(buf.is_large_file);
    assert_eq!(buf.encoding, FileEncoding::Utf8);
    assert_eq!(buf.line_ending, LineEnding::CrLf);
    assert!(buf.disk_snapshot.is_some());
    // Bounded chunked streaming holds only ~256 KiB chunk buffers plus RopeBuilder / Rope storage,
    // staying well below holding a full extra file-sized Vec<u8> + String alongside the final Rope.
    assert!(
        peak_delta < file_bytes + 2 * 1024 * 1024,
        "peak_delta ({peak_delta}) for {file_bytes}-byte file exceeded streaming allocation budget"
    );
}
