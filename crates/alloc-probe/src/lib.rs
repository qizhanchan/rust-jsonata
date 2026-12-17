//! Test-only counting allocator used to verify steady-state allocation-free
//! evaluation. This crate intentionally opts out of the workspace's
//! `forbid(unsafe_code)` lint because implementing `GlobalAlloc` requires it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNT: Cell<usize> = const { Cell::new(0) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

fn record() {
    let active = ACTIVE.with(|c| c.get());
    if active {
        COUNT.with(|c| c.set(c.get().saturating_add(1)));
    }
}

/// A global allocator that counts allocations on the current thread while a
/// counting closure is active.
pub struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record();
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record();
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// Runs `f` on the current thread and returns its result together with the
/// number of heap allocations requested during the call.
pub fn count<R>(f: impl FnOnce() -> R) -> (R, usize) {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            if self.0 {
                ACTIVE.with(|c| c.set(false));
            }
        }
    }
    let prev_active = ACTIVE.with(|c| c.replace(true));
    let prev_count = COUNT.with(|c| c.replace(0));
    let _reset = Reset(!prev_active);
    let result = f();
    let allocations = COUNT.with(|c| c.get());
    ACTIVE.with(|c| c.set(prev_active));
    COUNT.with(|c| c.set(prev_count.saturating_add(allocations)));
    (result, allocations)
}

/// Returns the number of allocations recorded by the most recent `count` call
/// (or the current running count when active).
pub fn allocations() -> usize {
    COUNT.with(|c| c.get())
}
