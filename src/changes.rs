//! One-shot directory changes shared by the Git worker and the menu's first paint.

use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    mem::size_of_val,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::WAIT_TIMEOUT,
    Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
        FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SECURITY, FILE_NOTIFY_CHANGE_SIZE,
        ReadDirectoryChangesW,
    },
    System::{
        IO::{CancelIoEx, OVERLAPPED},
        Threading::{
            CloseThreadpoolWait, CreateEventW, CreateThreadpoolWait, PTP_CALLBACK_INSTANCE,
            PTP_WAIT, SetThreadpoolWait, WaitForSingleObject,
        },
    },
};

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

struct Watch {
    directory: File,
    event: OwnedHandle,
    wake: Mutex<Option<Wake>>,
}

struct Read {
    watch: Arc<Watch>,
    overlapped: OVERLAPPED,
    buffer: [u32; 128],
}

pub(crate) struct ChangeWatch(Arc<Watch>);

impl ChangeWatch {
    /// A parent watch only needs directory renames, creations and deletions.
    pub(crate) fn new(path: &Path, subtree: bool, wake: &Wake) -> Option<Self> {
        let filter = if subtree {
            FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_ATTRIBUTES
                | FILE_NOTIFY_CHANGE_SECURITY
        } else {
            FILE_NOTIFY_CHANGE_DIR_NAME
        };
        let directory = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(path)
            .ok()?;
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return None;
        }
        let watch = Arc::new(Watch {
            directory,
            event: unsafe { OwnedHandle::from_raw_handle(event) },
            wake: Mutex::new(Some(Arc::clone(wake))),
        });
        let read = Box::new(Read {
            watch: Arc::clone(&watch),
            overlapped: OVERLAPPED {
                hEvent: event,
                ..Default::default()
            },
            buffer: [0; 128],
        });
        let capacity = size_of_val(&read.buffer) as u32;
        let read = Box::into_raw(read);
        unsafe {
            let wait = CreateThreadpoolWait(Some(changed), read.cast(), null());
            if wait != 0 {
                let queued = ReadDirectoryChangesW(
                    watch.directory.as_raw_handle(),
                    (&raw mut (*read).buffer).cast(),
                    capacity,
                    subtree.into(),
                    filter,
                    null_mut(),
                    &raw mut (*read).overlapped,
                    None,
                );
                if queued != 0 {
                    // The callback owns the request until Windows signals completion.
                    SetThreadpoolWait(wait, event, null());
                    return Some(Self(watch));
                }
                CloseThreadpoolWait(wait);
            }
            drop(Box::from_raw(read));
        }
        None
    }

    pub(crate) fn unchanged(&self) -> bool {
        // The manual-reset event stays signaled even when the threadpool observes it first.
        unsafe { WaitForSingleObject(self.0.event.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }
}

unsafe extern "system" fn changed(
    _: PTP_CALLBACK_INSTANCE,
    context: *mut c_void,
    wait: PTP_WAIT,
    _: u32,
) {
    let read = unsafe { Box::from_raw(context.cast::<Read>()) };
    unsafe { CloseThreadpoolWait(wait) };
    if let Some(wake) = read.watch.wake.lock().unwrap().as_ref() {
        wake();
    }
}

impl Drop for ChangeWatch {
    fn drop(&mut self) {
        self.0.wake.lock().unwrap().take();
        unsafe { CancelIoEx(self.0.directory.as_raw_handle(), null()) };
    }
}
