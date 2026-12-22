//! Single-instance coordination for the resident launcher process.

#[cfg(windows)]
use std::thread::JoinHandle;

pub enum InstanceAcquisition {
    Primary(PrimaryInstance),
    AlreadyRunning,
}

#[cfg(windows)]
mod windows {
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        thread,
        time::Duration,
    };

    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
        System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
            WaitForMultipleObjects,
        },
    };

    use super::{InstanceAcquisition, PrimaryInstance};

    const MUTEX_NAME: &str = "Local\\Pipit.Launcher.Instance";
    const SHOW_EVENT_NAME: &str = "Local\\Pipit.Launcher.Show";
    const STOP_EVENT_NAME: &str = "Local\\Pipit.Launcher.ListenerStop";

    pub fn acquire<F>(on_show: F) -> Result<InstanceAcquisition, String>
    where
        F: Fn() + Send + 'static,
    {
        let mutex_name = wide_null(MUTEX_NAME);
        // SAFETY: `mutex_name` is a live, NUL-terminated UTF-16 string. Null
        // security attributes and an initially unowned mutex are valid inputs.
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
        if mutex.is_null() {
            return Err(format!(
                "CreateMutexW failed with Win32 error {}",
                // SAFETY: GetLastError reads thread-local state and has no preconditions.
                unsafe { GetLastError() }
            ));
        }
        // SAFETY: GetLastError reads thread-local state and has no preconditions.
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_running {
            // SAFETY: `mutex` is a valid handle returned by CreateMutexW and is
            // closed exactly once here.
            unsafe { CloseHandle(mutex) };
            return Ok(InstanceAcquisition::AlreadyRunning);
        }

        let show_name = wide_null(SHOW_EVENT_NAME);
        let stop_name = wide_null(STOP_EVENT_NAME);
        // SAFETY: Both names are live, NUL-terminated UTF-16 strings. Auto-reset
        // events are created initially non-signaled.
        let show_event = unsafe { CreateEventW(std::ptr::null(), 0, 0, show_name.as_ptr()) };
        let stop_event = unsafe { CreateEventW(std::ptr::null(), 0, 0, stop_name.as_ptr()) };
        if show_event.is_null() || stop_event.is_null() {
            // SAFETY: Each non-null handle below was returned by this function
            // and has not been closed yet.
            unsafe {
                if !show_event.is_null() {
                    CloseHandle(show_event);
                }
                if !stop_event.is_null() {
                    CloseHandle(stop_event);
                }
                CloseHandle(mutex);
            }
            return Err("unable to create single-instance events".to_owned());
        }

        let listener = ListenerState::new(on_show);
        let handles = [stop_event as usize, show_event as usize];
        let worker = thread::Builder::new()
            .name("pipit-show-instance".to_owned())
            .spawn(move || listener.run(handles));
        let worker = match worker {
            Ok(worker) => worker,
            Err(error) => {
                // SAFETY: The event handles and mutex are still owned by this
                // thread because the listener was not started.
                unsafe {
                    CloseHandle(show_event);
                    CloseHandle(stop_event);
                    CloseHandle(mutex);
                }
                return Err(format!("unable to start instance listener: {error}"));
            }
        };

        Ok(InstanceAcquisition::Primary(PrimaryInstance {
            inner: Some(super::PrimaryInstanceInner {
                mutex: mutex as usize,
                show_event: show_event as usize,
                stop_event: stop_event as usize,
                worker: Some(worker),
            }),
        }))
    }

    struct ListenerState {
        callback: Box<dyn Fn() + Send>,
    }

    impl ListenerState {
        fn new<F>(callback: F) -> Self
        where
            F: Fn() + Send + 'static,
        {
            Self {
                callback: Box::new(callback),
            }
        }

        fn run(self, handles: [usize; 2]) {
            let handles = [handles[0] as HANDLE, handles[1] as HANDLE];
            loop {
                // SAFETY: `handles` contains two live event handles for the
                // lifetime of the listener thread. WaitForMultipleObjects does
                // not retain the pointer after returning.
                let result = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
                if result == WAIT_OBJECT_0 {
                    break;
                }
                if result == WAIT_OBJECT_0 + 1 {
                    let _ = catch_unwind(AssertUnwindSafe(|| (self.callback)()));
                }
            }
        }
    }

    pub fn signal_existing() -> Result<(), String> {
        let name = wide_null(SHOW_EVENT_NAME);
        for _ in 0..10 {
            // SAFETY: `name` is a live, NUL-terminated UTF-16 string. The returned
            // handle, when non-null, is owned and closed below.
            let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
            if !event.is_null() {
                // SAFETY: `event` is a valid event handle with EVENT_MODIFY_STATE.
                let signaled = unsafe { SetEvent(event) };
                // SAFETY: `event` was opened by this call and is closed once.
                unsafe { CloseHandle(event) };
                if signaled != 0 {
                    return Ok(());
                }
                return Err("SetEvent failed while waking Pipit".to_owned());
            }
            thread::sleep(Duration::from_millis(20));
        }
        Err("the existing Pipit instance did not expose its wake event".to_owned())
    }

    fn wide_null(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[cfg(test)]
    pub(super) fn wide_null_for_test(value: &str) -> Vec<u16> {
        wide_null(value)
    }
}

#[cfg(windows)]
struct PrimaryInstanceInner {
    mutex: usize,
    show_event: usize,
    stop_event: usize,
    worker: Option<JoinHandle<()>>,
}

pub struct PrimaryInstance {
    #[cfg(windows)]
    inner: Option<PrimaryInstanceInner>,
    #[cfg(not(windows))]
    _private: (),
}

impl Drop for PrimaryInstance {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(mut inner) = self.inner.take() {
            use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::SetEvent};

            let stop_event = inner.stop_event as windows_sys::Win32::Foundation::HANDLE;
            let show_event = inner.show_event as windows_sys::Win32::Foundation::HANDLE;
            let mutex = inner.mutex as windows_sys::Win32::Foundation::HANDLE;
            // SAFETY: These handles are valid and uniquely owned by this guard.
            unsafe {
                SetEvent(stop_event);
            }
            if let Some(worker) = inner.worker.take() {
                let _ = worker.join();
            }
            // SAFETY: Closing each handle once after the listener has stopped.
            unsafe {
                CloseHandle(stop_event);
                CloseHandle(show_event);
                CloseHandle(mutex);
            }
        }
    }
}

#[cfg(windows)]
pub fn acquire<F>(on_show: F) -> Result<InstanceAcquisition, String>
where
    F: Fn() + Send + 'static,
{
    windows::acquire(on_show)
}

#[cfg(windows)]
pub fn signal_existing() -> Result<(), String> {
    windows::signal_existing()
}

#[cfg(not(windows))]
pub fn acquire<F>(_on_show: F) -> Result<InstanceAcquisition, String>
where
    F: Fn() + Send + 'static,
{
    Ok(InstanceAcquisition::Primary(PrimaryInstance {
        _private: (),
    }))
}

#[cfg(not(windows))]
pub fn signal_existing() -> Result<(), String> {
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::windows::wide_null_for_test;

    #[test]
    fn kernel_object_names_are_nul_terminated_utf16() {
        let name = wide_null_for_test("Local\\Pipit.Test");
        assert_eq!(name.last(), Some(&0));
        assert!(name.len() > 1);
    }
}
