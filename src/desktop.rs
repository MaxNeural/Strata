//! Desktop session ownership and native move/size loops.
use super::*;
use std::cell::RefCell;
pub struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
unsafe fn lock(name: &[u16]) -> Option<Instance> {
    SetLastError(0);
    let slot = Instance(CreateMutexW(null(), 0, name.as_ptr()));
    if slot.0.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
        None
    } else {
        Some(slot)
    }
}
impl Instance {
    pub unsafe fn enter(class: &[u16]) -> Option<Self> {
        let slot = lock(&w(r"Local\Strata.Desktop.Instance"));
        // Also find an older Rust build that predates the mutex.
        let mut other = FindWindowW(class.as_ptr(), null());
        if slot.is_none() && other.is_null() {
            for _ in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(25));
                other = FindWindowW(class.as_ptr(), null());
                if !other.is_null() {
                    break;
                }
            }
        }
        if !other.is_null() {
            if IsIconic(other) != 0 {
                ShowWindowAsync(other, SW_RESTORE);
            } else {
                ShowWindowAsync(other, SW_SHOW);
            }
            SetForegroundWindow(other);
            return None;
        }
        slot
    }
}

thread_local! {
    // DefWindowProc runs a nested message loop for native resizing. Lend it
    // ownership only while dispatching that message. No App pointer is stored
    // in an HWND, and callbacks entering recursively cannot borrow it twice.
    static SIZING:RefCell<Option<Box<App>>>=const{RefCell::new(None)};
}
pub fn during(app: Box<App>, dispatch: impl FnOnce()) -> Box<App> {
    SIZING.with(|s| {
        let prior = s.replace(Some(app));
        dispatch();
        s.replace(prior).unwrap()
    })
}
pub fn resize(h: HWND, work: impl FnOnce(&mut App)) -> bool {
    SIZING.with(|s| {
        let Ok(mut owner) = s.try_borrow_mut() else {
            return false;
        };
        let Some(app) = owner.as_deref_mut().filter(|v| v.h == h) else {
            return false;
        };
        work(app);
        true
    })
}
#[test]
fn exclusive_instance() {
    unsafe {
        let n = w(&format!(r"Local\Strata.TestLock.{}", GetCurrentProcessId()));
        let l = lock(&n).unwrap();
        assert!(lock(&n).is_none());
        drop(l);
        assert!(lock(&n).is_some());
    }
}
#[test]
fn nested_dispatch_ownership() {
    let h = 1usize as HWND;
    let app = Box::new(App::new(h, null_mut(), json!({}), PathBuf::new()));
    let result = during(app, || {
        assert!(!resize(null_mut(), |_| panic!()));
        assert!(resize(h, |a| {
            a.page = 3;
            assert!(!resize(h, |_| panic!()));
        }));
    });
    assert_eq!(result.page, 3);
    assert!(!resize(h, |_| panic!()));
}
