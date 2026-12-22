use std::{
    num::NonZeroUsize,
    sync::{Mutex, PoisonError},
    thread,
};

const MAX_THREADS: usize = 8;

pub fn for_each<T: Send>(items: Vec<T>, work: impl Fn(T) + Sync) {
    let available = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    let threads = available.min(MAX_THREADS).min(items.len());
    if threads < 2 {
        items.into_iter().for_each(work);
        return;
    }
    let queue = Mutex::new(items.into_iter());
    let run = || {
        loop {
            let next = queue.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some(item) = next else {
                return;
            };
            work(item);
        }
    };
    thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(run);
        }
        run();
    });
}
