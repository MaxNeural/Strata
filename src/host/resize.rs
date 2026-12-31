//! A live resize may take tens of milliseconds inside the client. The host and
//! the child share an input queue after SetParent, so SWP_ASYNCWINDOWPOS on
//! the host UI thread alone does not guarantee a non-blocking call.
//!
//! The worker owns no windows. One wake-up is sufficient, regardless of the
//! number of changes. Always fetch the newest rectangle at the point of use.
//! No coordinates, window references or client images are kept in the queue.
use super::*;
use std::{
    os::windows::io::AsRawHandle,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, SyncSender, TrySendError},
        Arc,
    },
    thread::{Builder, JoinHandle},
    time::Instant,
};

pub(super) struct Reflow {
    wake: Option<SyncSender<()>>,
    cancel: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

impl Reflow {
    pub(super) fn new(host: &Hosted) -> Option<Self> {
        let (wake, inbox) = sync_channel::<()>(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (child, owner, _) = host.c.identity();
        let frame = host.frame as usize;
        let parent = host.main as usize;
        let worker = Builder::new()
            .name("Strata resize".into())
            .stack_size(256 * 1024)
            .spawn(move || unsafe {
                let (h, frame, parent) = (child as HWND, frame as HWND, parent as HWND);
                let context = GetWindowDpiAwarenessContext(frame);
                if !context.is_null() {
                    SetThreadDpiAwarenessContext(context);
                }
                while inbox.recv().is_ok() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let mut r = zeroed();
                    if GetParent(frame) != parent
                        || pid(frame) != GetCurrentProcessId()
                        || GetParent(h) != frame
                        || pid(h) != owner
                        || IsWindowVisible(h) == 0
                        || IsIconic(parent) != 0
                        || IsHungAppWindow(h) != 0
                        || GetClientRect(frame, &mut r) == 0
                        || r.right <= 0
                        || r.bottom <= 0
                        || stop.load(Ordering::Acquire)
                    {
                        continue;
                    }
                    // Deliberately synchronous on this dedicated thread. The
                    // final layout cannot race an unacknowledged posted move.
                    SetWindowPos(
                        h,
                        null_mut(),
                        0,
                        0,
                        r.right,
                        r.bottom,
                        SWP_NOMOVE
                            | SWP_NOZORDER
                            | SWP_NOOWNERZORDER
                            | SWP_DEFERERASE
                            | SWP_NOACTIVATE,
                    );
                }
            })
            .ok()?;
        Some(Self {
            wake: Some(wake),
            cancel,
            worker,
        })
    }
    pub(super) fn request(&self) -> bool {
        self.wake
            .as_ref()
            .is_some_and(|q| matches!(q.try_send(()), Ok(()) | Err(TrySendError::Full(_))))
    }
    // Closing the sender leaves the last wake-up in place. The worker
    // reads the actual frame size before exiting. User input can resume
    // immediately while the client processes the final WM_SIZE.
    pub(super) fn drain(&mut self) {
        self.wake.take();
    }
    pub(super) fn draining(&self) -> bool {
        self.wake.is_none()
    }
    pub(super) fn finished(&self) -> bool {
        self.worker.is_finished()
    }
    pub(super) unsafe fn finish(&mut self) -> bool {
        self.cancel.store(true, Ordering::Release);
        self.wake.take();
        let handle = self.worker.as_raw_handle();
        let now = Instant::now();
        // A client may send its parent WM_NOTIFY while the worker is waiting
        // for it. Dispatch sent messages only, never dequeue input or actions.
        while !self.finished() {
            let Some(left) = 120u128.checked_sub(now.elapsed().as_millis()) else {
                return false;
            };
            match MsgWaitForMultipleObjectsEx(
                1,
                &handle,
                left as u32,
                QS_SENDMESSAGE,
                MWMO_INPUTAVAILABLE,
            ) {
                WAIT_OBJECT_0 => return true,
                1 => {
                    let mut msg = zeroed();
                    PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
                }
                _ => return self.finished(),
            }
        }
        true
    }
}
