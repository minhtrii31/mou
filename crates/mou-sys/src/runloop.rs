//! Run loops: waking a thread, timers, and running until stopped.

use crate::guard::guard;
use crate::time;
use mou_core::types::Ns;
use objc2_core_foundation::{
    CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, CFRunLoopTimer,
    CFRunLoopTimerContext, kCFRunLoopCommonModes,
};
use std::cell::RefCell;
use std::ffi::c_void;

/// Runs the current thread's loop until [`Waker::stop`] is called.
pub fn run() {
    CFRunLoop::run();
}

/// Runs the loop for a while. Returns early after something was handled.
pub fn run_for(timeout: Ns) {
    // SAFETY: reads a constant string of the framework.
    let mode = unsafe { objc2_core_foundation::kCFRunLoopDefaultMode };
    CFRunLoop::run_in_mode(mode, timeout as f64 / 1e9, true);
}

/// Frees what macOS puts aside during `f` right after it, and not only with the next event.
pub fn tidily<T>(f: impl FnOnce() -> T) -> T {
    objc2::rc::autoreleasepool(|_| f())
}

/// Deliver work that may open a modal dialog outside the main dispatch queue. This leaves
/// the queue free for mouse status, wake and termination requests while the dialog is visible.
pub fn on_main_loop(f: impl FnOnce() + Send + 'static) {
    let main = CFRunLoop::main().expect("the main thread has a run loop");
    let once = std::cell::Cell::new(Some(f));
    let block = block2::RcBlock::new(move || {
        guard((), || {
            if let Some(f) = once.take() {
                f();
            }
        });
    });
    // SAFETY: Core Foundation copies the block and runs it on the main loop in the default mode.
    unsafe {
        main.perform_block(objc2_core_foundation::kCFRunLoopDefaultMode.map(|m| m.as_ref()), Some(&block));
    }
    main.wake_up();
}

type Callback = RefCell<Box<dyn FnMut()>>;

/// Calls the closure behind `info`, unless it is already running.
unsafe extern "C-unwind" fn perform(info: *mut c_void) {
    guard((), || {
        // SAFETY: `info` is the closure box owned by the `Source` or `Timer`, which outlives its callbacks.
        let callback = unsafe { &*info.cast::<Callback>() };
        if let Ok(mut f) = callback.try_borrow_mut() {
            f();
        }
    });
}

/// Runs a closure on this thread whenever a [`Waker`] asks for it.
pub struct Source {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
    // Freed after the source is invalid.
    _callback: Box<Callback>,
}

/// Wakes the thread of a [`Source`]. Can be used from every thread.
#[derive(Clone)]
pub struct Waker {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

// SAFETY: CFRunLoopSourceSignal, CFRunLoopWakeUp, and CFRunLoopStop are documented as thread-safe, and
// reference counting of CoreFoundation objects is atomic.
unsafe impl Send for Waker {}
// SAFETY: as above.
unsafe impl Sync for Waker {}

impl Waker {
    pub fn wake(&self) {
        self.source.signal();
        self.run_loop.wake_up();
    }

    /// Makes [`run`] return.
    pub fn stop(&self) {
        self.run_loop.stop();
    }
}

impl Source {
    /// Adds a source to the current thread's loop.
    pub fn new(callback: impl FnMut() + 'static) -> Self {
        let callback: Box<Callback> = Box::new(RefCell::new(Box::new(callback)));
        let mut context = CFRunLoopSourceContext {
            version: 0,
            info: std::ptr::from_ref(&*callback).cast_mut().cast(),
            retain: None,
            release: None,
            copyDescription: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: Some(perform),
        };
        // SAFETY: the context is copied; `info` stays valid until `drop` invalidates the source.
        let source = unsafe { CFRunLoopSource::new(None, 0, &raw mut context) }.expect("a run loop source");
        let run_loop = CFRunLoop::current().expect("every thread has a run loop");
        // SAFETY: reads a constant string of the framework.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        Self { source, run_loop, _callback: callback }
    }

    pub fn waker(&self) -> Waker {
        Waker { source: self.source.clone(), run_loop: self.run_loop.clone() }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.source.invalidate();
    }
}

/// Runs a closure on this thread at a chosen time.
pub struct Timer {
    timer: CFRetained<CFRunLoopTimer>,
    at: std::cell::Cell<Option<Ns>>,
    _callback: Box<Callback>,
}

const NEVER: f64 = 1e11;

unsafe extern "C-unwind" fn timer_fired(_: *mut CFRunLoopTimer, info: *mut c_void) {
    // SAFETY: `info` is the closure box owned by the `Timer`.
    unsafe { perform(info) };
}

impl Timer {
    /// Adds a timer to the current thread's loop. It is off until [`Timer::set`].
    pub fn new(callback: impl FnMut() + 'static) -> Self {
        let callback: Box<Callback> = Box::new(RefCell::new(Box::new(callback)));
        let mut context = CFRunLoopTimerContext {
            version: 0,
            info: std::ptr::from_ref(&*callback).cast_mut().cast(),
            retain: None,
            release: None,
            copyDescription: None,
        };
        // SAFETY: the context is copied; `info` stays valid until `drop` invalidates the timer. A repeating
        // timer with a huge interval can be set again after it fired.
        let timer =
            unsafe { CFRunLoopTimer::new(None, NEVER, NEVER, 0, 0, Some(timer_fired), &raw mut context) }
                .expect("a run loop timer");
        let run_loop = CFRunLoop::current().expect("every thread has a run loop");
        // SAFETY: reads a constant string of the framework.
        run_loop.add_timer(Some(&timer), unsafe { kCFRunLoopCommonModes });
        Self { timer, at: std::cell::Cell::new(None), _callback: callback }
    }

    /// macOS may call this much later, together with something else, so that it wakes up less often.
    #[must_use]
    pub fn with_leeway(self, leeway: Ns) -> Self {
        // SAFETY: the timer is valid, and the time is not negative.
        unsafe { self.timer.set_tolerance(leeway as f64 / 1e9) };
        self
    }

    /// Fires at `at`, or never.
    pub fn set(&self, at: Option<Ns>) {
        if self.at.replace(at) == at && at.is_none() {
            return;
        }
        let date =
            at.map_or(NEVER, |at| CFAbsoluteTimeGetCurrent() + at.saturating_sub(time::now()) as f64 / 1e9);
        self.timer.set_next_fire_date(date);
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.timer.invalidate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::types::MS;
    use std::rc::Rc;
    use std::sync::mpsc;

    #[test]
    fn a_waker_works_from_another_thread() {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let t = std::thread::spawn(move || {
            let mut n = 0;
            let s = Source::new(move || {
                n += 1;
                done_tx.send(n).unwrap();
            });
            tx.send(s.waker()).unwrap();
            run();
        });
        let w = rx.recv().unwrap();
        w.wake();
        assert_eq!(done_rx.recv().unwrap(), 1);
        w.wake();
        assert_eq!(done_rx.recv().unwrap(), 2);
        w.stop();
        t.join().unwrap();
    }

    #[test]
    fn a_timer_can_be_set_again() {
        let hits = Rc::new(std::cell::Cell::new(0));
        let h = hits.clone();
        let t = Timer::new(move || h.set(h.get() + 1));
        for want in 1..=2 {
            let start = time::now();
            t.set(Some(start + 10 * MS));
            while hits.get() < want && time::now() < start + 500 * MS {
                run_for(20 * MS);
            }
            assert_eq!(hits.get(), want);
            assert!(time::now() - start >= 9 * MS);
        }
        t.set(None);
        run_for(20 * MS);
        assert_eq!(hits.get(), 2);
    }
}
