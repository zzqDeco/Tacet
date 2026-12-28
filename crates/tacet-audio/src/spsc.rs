//! Lock-free, bounded, pre-allocated Single-Producer Single-Consumer (SPSC) ring buffer
//! for real-time audio callback communication without mutexes or heap allocations on the RT path.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct SpscInner<T> {
    slots: Box<[UnsafeCell<MaybeUninit<T>>]>,
    cap: usize,
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl<T> Drop for SpscInner<T> {
    fn drop(&mut self) {
        let mut tail = *self.tail.get_mut();
        let head = *self.head.get_mut();
        while tail != head {
            // SAFETY: Every slot in the range `[tail, head)` (modulo `cap`) was initialized by
            // `SpscProducer::try_push` and has not yet been read by `SpscConsumer::try_pop`.
            // Because `Drop` has exclusive `&mut self`, no concurrent access is possible.
            unsafe {
                (*self.slots[tail].get()).assume_init_drop();
            }
            tail = (tail + 1) % self.cap;
        }
    }
}

/// Producer half of a bounded lock-free SPSC ring buffer.
pub(crate) struct SpscProducer<T> {
    inner: Arc<SpscInner<T>>,
}

/// Consumer half of a bounded lock-free SPSC ring buffer.
pub(crate) struct SpscConsumer<T> {
    inner: Arc<SpscInner<T>>,
}

// SAFETY: `SpscProducer<T>` owns exclusive write access to `head` and slots outside `[tail, head)`,
// transferring ownership of `T: Send` items across threads via Acquire/Release atomic synchronization.
unsafe impl<T: Send> Send for SpscProducer<T> {}

// SAFETY: `SpscConsumer<T>` owns exclusive read access to `tail` and slots inside `[tail, head)`,
// receiving ownership of `T: Send` items across threads via Acquire/Release atomic synchronization.
unsafe impl<T: Send> Send for SpscConsumer<T> {}

/// Allocates a pre-sized lock-free SPSC ring buffer holding up to `capacity` items.
pub(crate) fn spsc_ring<T>(capacity: usize) -> (SpscProducer<T>, SpscConsumer<T>) {
    let cap = capacity.max(1) + 1;
    let slots: Vec<UnsafeCell<MaybeUninit<T>>> = (0..cap)
        .map(|_| UnsafeCell::new(MaybeUninit::uninit()))
        .collect();
    let inner = Arc::new(SpscInner {
        slots: slots.into_boxed_slice(),
        cap,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (
        SpscProducer {
            inner: Arc::clone(&inner),
        },
        SpscConsumer { inner },
    )
}

impl<T> SpscProducer<T> {
    /// Returns an approximate count of items currently queued in the ring.
    pub(crate) fn len(&self) -> usize {
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        (head + self.inner.cap - tail) % self.inner.cap
    }

    /// Returns an approximate count of free slots available to push without blocking.
    pub(crate) fn free(&self) -> usize {
        (self.inner.cap - 1).saturating_sub(self.len())
    }

    /// Attempts to push `val` without blocking or allocating; returns `Err(val)` if full.
    pub(crate) fn try_push(&self, val: T) -> Result<(), T> {
        let head = self.inner.head.load(Ordering::Relaxed);
        let next = (head + 1) % self.inner.cap;
        let tail = self.inner.tail.load(Ordering::Acquire);
        if next == tail {
            return Err(val);
        }
        // SAFETY: Only the single `SpscProducer` writes `slots[head]`, and `next != tail` paired
        // with the `Acquire` load of `tail` proves the consumer has finished reading this slot.
        unsafe {
            (*self.inner.slots[head].get()).write(val);
        }
        self.inner.head.store(next, Ordering::Release);
        Ok(())
    }
}

impl<T> SpscConsumer<T> {
    /// Attempts to pop the oldest item without blocking or allocating; returns `None` if empty.
    pub(crate) fn try_pop(&self) -> Option<T> {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        if tail == head {
            return None;
        }
        // SAFETY: Only the single `SpscConsumer` reads `slots[tail]`, and `tail != head` paired
        // with the `Acquire` load of `head` proves the producer initialized this slot before
        // publishing `head` with `Release`.
        let val = unsafe { (*self.inner.slots[tail].get()).assume_init_read() };
        let next = (tail + 1) % self.inner.cap;
        self.inner.tail.store(next, Ordering::Release);
        Some(val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    #[test]
    fn spsc_ring_wraparound_capacity_and_fifo_order() {
        let (tx, rx) = spsc_ring::<u32>(3);
        assert_eq!(rx.try_pop(), None);
        assert!(tx.try_push(1).is_ok());
        assert!(tx.try_push(2).is_ok());
        assert!(tx.try_push(3).is_ok());
        assert_eq!(tx.try_push(4), Err(4));

        assert_eq!(rx.try_pop(), Some(1));
        assert!(tx.try_push(4).is_ok());
        assert_eq!(rx.try_pop(), Some(2));
        assert_eq!(rx.try_pop(), Some(3));
        assert_eq!(rx.try_pop(), Some(4));
        assert_eq!(rx.try_pop(), None);
    }

    #[test]
    fn spsc_ring_multithreaded_fifo_transfer() {
        const COUNT: usize = 10_000;
        let (tx, rx) = spsc_ring::<usize>(64);
        let producer = thread::spawn(move || {
            for i in 0..COUNT {
                while tx.try_push(i).is_err() {
                    thread::yield_now();
                }
            }
        });
        let mut received = Vec::with_capacity(COUNT);
        while received.len() < COUNT {
            if let Some(v) = rx.try_pop() {
                received.push(v);
            } else {
                thread::yield_now();
            }
        }
        producer.join().unwrap();
        for (i, &v) in received.iter().enumerate() {
            assert_eq!(i, v);
        }
    }

    #[test]
    fn spsc_ring_drop_destroys_only_remaining_unconsumed_items() {
        struct DropCounter(Arc<AtomicUsize>);
        impl Drop for DropCounter {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }

        let drops = Arc::new(AtomicUsize::new(0));
        {
            let (tx, rx) = spsc_ring::<DropCounter>(4);
            tx.try_push(DropCounter(Arc::clone(&drops))).ok();
            tx.try_push(DropCounter(Arc::clone(&drops))).ok();
            tx.try_push(DropCounter(Arc::clone(&drops))).ok();
            let first = rx.try_pop().unwrap();
            drop(first);
            assert_eq!(drops.load(Ordering::Relaxed), 1);
            // Leave 2 unconsumed items inside the ring when both ends drop.
        }
        assert_eq!(drops.load(Ordering::Relaxed), 3);
    }
}
