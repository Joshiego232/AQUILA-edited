// Copyright (C) 2026 AQUILA contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Keeps the display and computer awake while Karaoke or Live is open, and restores normal sleep as soon as both close.

use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Karaoke,
    Live,
}

#[derive(Default)]
struct State {
    karaoke: bool,
    live: bool,
    #[cfg(not(target_os = "linux"))]
    hold: Option<PlatformHold>,
    #[cfg(target_os = "linux")]
    portal: portal::Controller,
}

static STATE: Mutex<State> = Mutex::new(State {
    karaoke: false,
    live: false,
    #[cfg(not(target_os = "linux"))]
    hold: None,
    #[cfg(target_os = "linux")]
    portal: portal::Controller::new(),
});

/// Updates whether `source` needs the display and computer kept awake.
pub(crate) fn set(source: Source, on: bool) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    match source {
        Source::Karaoke => state.karaoke = on,
        Source::Live => state.live = on,
    }
    let want = state.karaoke || state.live;
    #[cfg(target_os = "linux")]
    {
        if crate::transport::is_headless() {
            state.portal.set_without_spawn(want);
        } else {
            state.portal.set(want, linux_portal_worker);
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        if want && state.hold.is_none() {
            state.hold = PlatformHold::acquire();
        } else if !want {
            state.hold = None;
        }
    }
}

/// Whether `source` is currently requesting wakefulness.
#[cfg(test)]
pub(crate) fn source_active(source: Source) -> bool {
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    match source {
        Source::Karaoke => state.karaoke,
        Source::Live => state.live,
    }
}

/// Whether the OS sleep-prevention assertion is currently held. Linux asks the desktop for it, and tests have none: there,
/// whether it would be asked.
#[cfg(test)]
pub(crate) fn active() -> bool {
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(target_os = "linux")]
    { state.karaoke || state.live }
    #[cfg(not(target_os = "linux"))]
    { state.hold.is_some() }
}

#[cfg(target_os = "macos")]
struct PlatformHold(objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>);

// Apple documents the token returned by beginActivityWithOptions:reason: as safe to pass to endActivity: from any thread.
#[cfg(target_os = "macos")]
unsafe impl Send for PlatformHold {}

#[cfg(target_os = "macos")]
impl PlatformHold {
    fn acquire() -> Option<Self> {
        Self::acquire_reason("AQUILA stage")
    }

    fn acquire_reason(reason: &str) -> Option<Self> {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let options = NSActivityOptions::IdleDisplaySleepDisabled
            | NSActivityOptions::UserInitiated
            | NSActivityOptions::LatencyCritical;
        let reason = NSString::from_str(reason);
        let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(options, &reason);
        Some(PlatformHold(token))
    }
}

#[cfg(target_os = "macos")]
impl Drop for PlatformHold {
    fn drop(&mut self) {
        use objc2_foundation::NSProcessInfo;
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0); }
    }
}

#[cfg(windows)]
struct PlatformHold;

#[cfg(windows)]
impl PlatformHold {
    fn acquire() -> Option<Self> {
        use windows_sys::Win32::System::Power::{
            ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
        (prev != 0).then_some(PlatformHold)
    }
}

#[cfg(windows)]
impl Drop for PlatformHold {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
        unsafe { SetThreadExecutionState(ES_CONTINUOUS); }
    }
}

#[cfg(any(target_os = "linux", test))]
mod portal {
    use std::sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Condvar, Mutex,
    };
    use std::thread;
    use std::time::Duration;

    pub(super) const PORTAL_TIMEOUT: Duration = Duration::from_secs(10);

    pub(super) struct Hold {
        stop: Option<Sender<()>>,
    }

    impl Hold {
        pub(super) fn spawn(work: impl FnOnce(Receiver<()>) + Send + 'static) -> Option<Self> {
            let (stop, rx) = mpsc::channel::<()>();
            thread::Builder::new().name("keep-awake".into()).spawn(move || work(rx)).ok()?;
            Some(Self { stop: Some(stop) })
        }

        #[cfg(test)]
        pub(super) fn take_sender(&mut self) -> Option<Sender<()>> {
            self.stop.take()
        }
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            if let Some(stop) = self.stop.take() {
                let _ = stop.send(());
            }
        }
    }

    /// Waits until the sender sends `()` or is dropped (`Disconnected`). Never spins forever on disconnect.
    pub(super) fn wait_until_stop(rx: &Receiver<()>, poll: Duration) {
        loop {
            match rx.recv_timeout(poll) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    #[cfg(test)]
    pub(super) fn call_timed<T: Send + 'static>(
        timeout: Duration,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new().name("keep-awake-call".into()).spawn(move || {
            let _ = tx.send(f());
        }).ok()?;
        rx.recv_timeout(timeout).ok()
    }

    #[derive(Default)]
    pub(super) struct WorkerState {
        pub(super) want: bool,
        pub(super) alive: bool,
    }

    #[derive(Default)]
    pub(super) struct Controller {
        shared: Option<Arc<(Mutex<WorkerState>, Condvar)>>,
    }

    impl Controller {
        pub(super) const fn new() -> Self {
            Self { shared: None }
        }

        fn shared(&mut self) -> Arc<(Mutex<WorkerState>, Condvar)> {
            self.shared
                .get_or_insert_with(|| Arc::new((Mutex::new(WorkerState::default()), Condvar::new())))
                .clone()
        }

        #[cfg(target_os = "linux")]
        pub(super) fn set_without_spawn(&mut self, want: bool) {
            if let Some(shared) = &self.shared {
                let (lock, cvar) = &**shared;
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                st.want = want;
                cvar.notify_all();
            }
        }

        pub(super) fn set(
            &mut self,
            want: bool,
            spawn_worker: impl FnOnce(Arc<(Mutex<WorkerState>, Condvar)>) + Send + 'static,
        ) {
            let shared = self.shared();
            let (lock, cvar) = &*shared;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.want = want;
            cvar.notify_all();
            if want && !st.alive {
                st.alive = true;
                let worker_shared = shared.clone();
                drop(st);
                if thread::Builder::new()
                    .name("keep-awake".into())
                    .spawn(move || spawn_worker(worker_shared))
                    .is_err()
                {
                    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                    st.alive = false;
                }
            }
        }

        #[cfg(test)]
        pub(super) fn is_alive(&self) -> bool {
            let Some(shared) = &self.shared else { return false };
            shared.0.lock().unwrap_or_else(|e| e.into_inner()).alive
        }
    }

    /// Atomically checks whether wakefulness is still wanted; if not, marks the worker stopped under the same lock
    /// so a concurrent `set(true)` never observes `alive == true` right before this worker exits.
    pub(super) fn stop_if_unwanted(shared: &Arc<(Mutex<WorkerState>, Condvar)>) -> bool {
        let mut st = shared.0.lock().unwrap_or_else(|e| e.into_inner());
        if st.want {
            false
        } else {
            st.alive = false;
            shared.1.notify_all();
            true
        }
    }

    pub(super) fn finish_worker(shared: &Arc<(Mutex<WorkerState>, Condvar)>) {
        let mut st = shared.0.lock().unwrap_or_else(|e| e.into_inner());
        st.alive = false;
        shared.1.notify_all();
    }

    pub(super) fn still_wanted(shared: &Arc<(Mutex<WorkerState>, Condvar)>) -> bool {
        shared.0.lock().unwrap_or_else(|e| e.into_inner()).want
    }

    #[cfg(test)]
    pub(super) fn run_sync_controller<S>(
        shared: Arc<(Mutex<WorkerState>, Condvar)>,
        acquire: impl FnMut() -> Option<S>,
        close: impl FnMut(S),
    ) {
        run_sync_controller_hooked(shared, acquire, close, || {});
    }

    #[cfg(test)]
    pub(super) fn run_sync_controller_hooked<S>(
        shared: Arc<(Mutex<WorkerState>, Condvar)>,
        mut acquire: impl FnMut() -> Option<S>,
        mut close: impl FnMut(S),
        mut before_exit_check: impl FnMut(),
    ) {
        loop {
            before_exit_check();
            if stop_if_unwanted(&shared) {
                return;
            }
            let Some(session) = acquire() else {
                finish_worker(&shared);
                return;
            };
            if still_wanted(&shared) {
                let (lock, cvar) = &*shared;
                let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                while st.want {
                    st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            }
            close(session);
            before_exit_check();
            if stop_if_unwanted(&shared) {
                return;
            }
        }
    }
}

#[cfg(target_os = "linux")]
async fn with_timeout<T>(timeout: std::time::Duration, fut: impl std::future::Future<Output = T>) -> Option<T> {
    futures_lite::future::or(
        async move { Some(fut.await) },
        async move {
            async_io::Timer::after(timeout).await;
            None
        },
    )
    .await
}

#[cfg(target_os = "linux")]
fn linux_portal_worker(shared: std::sync::Arc<(std::sync::Mutex<portal::WorkerState>, std::sync::Condvar)>) {
    async_io::block_on(async move {
        use ashpd::desktop::inhibit::{InhibitFlags, InhibitProxy};
        loop {
            if portal::stop_if_unwanted(&shared) {
                return;
            }
            let Some(Ok(proxy)) = with_timeout(portal::PORTAL_TIMEOUT, InhibitProxy::new()).await else {
                portal::finish_worker(&shared);
                return;
            };
            if portal::stop_if_unwanted(&shared) {
                return;
            }
            let Some(Ok(req)) = with_timeout(
                portal::PORTAL_TIMEOUT,
                proxy.inhibit(None, InhibitFlags::Idle | InhibitFlags::Suspend, "AQUILA stage"),
            )
            .await
            else {
                portal::finish_worker(&shared);
                return;
            };
            while portal::still_wanted(&shared) {
                async_io::Timer::after(std::time::Duration::from_millis(200)).await;
            }
            let _ = with_timeout(portal::PORTAL_TIMEOUT, req.close()).await;
            if portal::stop_if_unwanted(&shared) {
                return;
            }
        }
    });
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
struct PlatformHold;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl PlatformHold {
    fn acquire() -> Option<Self> { Some(PlatformHold) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_assertion_is_visible_in_pmset_and_clears_on_drop() {
        let out = || {
            let output = std::process::Command::new("pmset").args(["-g", "assertions"]).output().expect("pmset");
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        let hold = PlatformHold::acquire_reason("AQUILA stage test").expect("activity token");
        std::thread::sleep(std::time::Duration::from_millis(100));
        let during = out();
        assert!(during.contains("AQUILA stage test"), "expected AQUILA stage test assertion in:\n{during}");
        drop(hold);
        std::thread::sleep(std::time::Duration::from_millis(150));
        let after = out();
        assert!(!after.contains("AQUILA stage test"), "expected AQUILA stage test assertion cleared in:\n{after}");
    }

    #[test]
    fn dropped_sender_stops_portal_loop_within_one_second() {
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let mut hold = portal::Hold::spawn(move |rx| {
            portal::wait_until_stop(&rx, std::time::Duration::from_millis(20));
            let _ = done_tx.send(());
        }).expect("spawn");
        // Case A: sender dropped without sending anything.
        drop(hold.take_sender());
        let stopped = done_rx.recv_timeout(std::time::Duration::from_secs(1)).is_ok();
        if !stopped {
            // Avoid hanging the test process if the buggy loop refuses to exit.
            std::mem::forget(hold);
        }
        assert!(stopped, "portal loop did not stop after sender was dropped");
    }

    #[test]
    fn hanging_portal_drop_returns_fast_and_worker_exits_on_timeout() {
        let (drop_tx, drop_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let hold = portal::Hold::spawn(move |_rx| {
            // Simulate a portal request that never responds, bounded by the request timeout.
            let _ = portal::call_timed(std::time::Duration::from_millis(120), || {
                std::thread::sleep(std::time::Duration::from_secs(5));
            });
            let _ = done_tx.send(());
        }).expect("spawn");
        std::thread::spawn(move || {
            drop(hold);
            let _ = drop_tx.send(());
        });
        assert!(
            drop_rx.recv_timeout(std::time::Duration::from_millis(50)).is_ok(),
            "Drop blocked waiting on a hanging portal request"
        );
        assert!(
            done_rx.recv_timeout(std::time::Duration::from_secs(1)).is_ok(),
            "worker thread did not finish within timeout"
        );
    }

    #[test]
    fn rapid_open_close_reuses_one_worker_and_closes_when_released() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let spawns = Arc::new(AtomicUsize::new(0));
        let acquires = Arc::new(AtomicUsize::new(0));
        let closes = Arc::new(AtomicUsize::new(0));
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release_rx = Arc::new(Mutex::new(Some(release_rx)));
        let mut ctrl = portal::Controller::new();

        for round in 0..20 {
            let spawns_c = spawns.clone();
            let acquires_c = acquires.clone();
            let closes_c = closes.clone();
            let entered_tx_c = entered_tx.clone();
            let release_rx_c = release_rx.clone();
            ctrl.set(true, move |shared| {
                spawns_c.fetch_add(1, Ordering::SeqCst);
                portal::run_sync_controller(
                    shared,
                    || {
                        acquires_c.fetch_add(1, Ordering::SeqCst);
                        let _ = entered_tx_c.send(());
                        if let Some(rx) = release_rx_c.lock().unwrap().take() {
                            let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
                        }
                        Some(())
                    },
                    |()| {
                        closes_c.fetch_add(1, Ordering::SeqCst);
                    },
                );
            });
            if round == 0 {
                entered_rx.recv_timeout(std::time::Duration::from_secs(1)).expect("entered acquire");
            }
            ctrl.set(false, |_| {});
        }
        // Release the in-flight acquire after all rapid toggles already ended with want=false.
        let _ = release_tx.send(());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while ctrl.is_alive() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!ctrl.is_alive(), "worker stayed alive after rapid open/close");
        assert_eq!(spawns.load(Ordering::SeqCst), 1, "rapid open/close must not accumulate threads");
        assert_eq!(acquires.load(Ordering::SeqCst), closes.load(Ordering::SeqCst), "every acquire must close");
        assert_eq!(portal::PORTAL_TIMEOUT, std::time::Duration::from_secs(10));
    }

    #[test]
    fn reopen_between_close_and_worker_exit_keeps_screen_awake() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;

        let acquires = Arc::new(AtomicUsize::new(0));
        let reacquired = Arc::new(AtomicBool::new(false));
        let injected = Arc::new(AtomicUsize::new(0));
        let (closed_tx, closed_rx) = std::sync::mpsc::channel();
        let (reacq_tx, reacq_rx) = std::sync::mpsc::channel();
        let mut ctrl = portal::Controller::new();
        let shared = Arc::new((Mutex::new(portal::WorkerState { want: true, alive: true }), std::sync::Condvar::new()));
        let worker_shared = shared.clone();
        let acquires_c = acquires.clone();
        let reacquired_c = reacquired.clone();
        let injected_c = injected.clone();
        let (trigger_tx, trigger_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            portal::run_sync_controller_hooked(
                worker_shared,
                move || {
                    let n = acquires_c.fetch_add(1, Ordering::SeqCst) + 1;
                    if n == 2 {
                        reacquired_c.store(true, Ordering::SeqCst);
                        let _ = reacq_tx.send(());
                    }
                    Some(n)
                },
                move |_n| {
                    let _ = closed_tx.send(());
                },
                move || {
                    if injected_c.fetch_add(1, Ordering::SeqCst) == 1 {
                        let _ = trigger_tx.send(());
                        let _ = resume_rx.recv_timeout(std::time::Duration::from_secs(1));
                    }
                },
            );
        });
        // Close once the first acquire is held, then reopen right when the worker is about to exit.
        let _ = closed_rx.recv_timeout(std::time::Duration::from_millis(50));
        {
            let mut st = shared.0.lock().unwrap();
            st.want = false;
            shared.1.notify_all();
        }
        trigger_rx.recv_timeout(std::time::Duration::from_secs(1)).expect("reached before_finish");
        // Simulate set(true) arriving concurrently right before finish_worker().
        {
            let mut st = shared.0.lock().unwrap();
            st.want = true;
            shared.1.notify_all();
            // Because alive is still true, Controller::set(true) would NOT spawn a new worker.
            assert!(st.alive);
        }
        let _ = resume_tx.send(());
        let ok = reacq_rx.recv_timeout(std::time::Duration::from_millis(300)).is_ok() && reacquired.load(Ordering::SeqCst);
        {
            let mut st = shared.0.lock().unwrap();
            st.want = false;
            shared.1.notify_all();
        }
        let _ = handle.join();
        let _ = &mut ctrl;
        assert!(ok, "worker exited while want became true between still_wanted and finish_worker");
    }
}
