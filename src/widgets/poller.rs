//! The shared Poller: one long-lived helper thread for a widget's slow readings.

use super::*;

/// One long-lived helper thread for a widget's slow readings: it runs `job` every `every` while a
/// widget keeps asking (`ask`, called when the widget draws) and sleeps without waking once no
/// widget has asked for a while. (A new thread for every reading — what the media widget used to
/// do every 2 s — slowly grew memory inside Windows' services.)
pub(crate) struct Poller {
    asked: std::sync::Mutex<Option<std::time::Instant>>,
    wake: std::sync::Mutex<bool>,
    cv: std::sync::Condvar,
    started: std::sync::atomic::AtomicBool,
}

impl Poller {
    pub(crate) const fn new() -> Self {
        Poller { asked: std::sync::Mutex::new(None), wake: std::sync::Mutex::new(false), cv: std::sync::Condvar::new(), started: std::sync::atomic::AtomicBool::new(false) }
    }

    /// Runs the job now instead of at the next period (after `ask`: something new is waiting).
    pub(crate) fn wake(&self) {
        if let Ok(mut w) = self.wake.lock() {
            *w = true;
            self.cv.notify_one();
        }
    }

    /// A widget wants fresh readings: start the thread the first time, wake it if it was asleep.
    pub(crate) fn ask(&'static self, name: &'static str, every: Duration, job: fn()) {
        use std::sync::atomic::Ordering;
        // Leak test: read 100 times as often.
        let every = if crate::leak_test("poller") { every / 100 } else { every };
        // Asleep when nobody asked for three periods (at least 10 s).
        let idle_after = (every * 3).max(Duration::from_secs(10));
        let was_idle = self
            .asked
            .lock()
            .map(|mut g| {
                let idle = g.map(|t| t.elapsed() >= idle_after).unwrap_or(true);
                *g = Some(std::time::Instant::now());
                idle
            })
            .unwrap_or(false);
        if !self.started.swap(true, Ordering::SeqCst) {
            let spawned = std::thread::Builder::new().name(name.into()).spawn(move || loop {
                let wanted = self.asked.lock().ok().and_then(|g| *g).map(|t| t.elapsed() < idle_after).unwrap_or(false);
                if wanted {
                    let _ = std::panic::catch_unwind(job);
                    #[cfg(windows)]
                    crate::runloop::wake_after(Duration::ZERO);
                }
                let g = self.wake.lock().unwrap_or_else(|e| e.into_inner());
                let mut g = if wanted {
                    self.cv.wait_timeout_while(g, every, |w| !*w).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0)
                } else {
                    self.cv.wait_while(g, |w| !*w).unwrap_or_else(|e| e.into_inner())
                };
                *g = false;
            });
            if spawned.is_err() {
                self.started.store(false, Ordering::SeqCst);
            }
            return; // a new thread reads at once
        }
        if was_idle {
            if let Ok(mut w) = self.wake.lock() {
                *w = true;
                self.cv.notify_one();
            }
        }
    }
}
