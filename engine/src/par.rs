//! Tiny parallel-for helper (std threads, no external dependency).

#[derive(Clone, Copy)]
pub struct SendPtr<T>(pub *mut T);
unsafe impl<T> Send for SendPtr<T> {}
unsafe impl<T> Sync for SendPtr<T> {}
impl<T> SendPtr<T> {
    #[inline]
    pub fn p(&self) -> *mut T {
        self.0
    }
}

pub fn num_threads() -> usize {
    let cap = if cfg!(target_os = "android") { 4 } else { 8 };
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, cap)
}

/// Runs `f(start, end)` over `0..n` split into up to `num_threads()` chunks.
/// If the OS refuses to spawn a worker (memory pressure), that chunk runs
/// inline instead of panicking across the JNI boundary.
pub fn par_range<F>(n: usize, min_chunk: usize, f: F)
where
    F: Fn(usize, usize) + Sync,
{
    if n == 0 {
        return;
    }
    let threads = num_threads().min(n.div_ceil(min_chunk.max(1)).max(1));
    if threads <= 1 {
        f(0, n);
        return;
    }
    let chunk = n.div_ceil(threads).max(min_chunk);
    std::thread::scope(|s| {
        let mut start = 0usize;
        while start < n {
            let end = (start + chunk).min(n);
            let fr = &f;
            if std::thread::Builder::new()
                .name("vcam-worker".into())
                .spawn_scoped(s, move || fr(start, end))
                .is_err()
            {
                fr(start, end);
            }
            start = end;
        }
    });
}
