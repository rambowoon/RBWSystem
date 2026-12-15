use std::ffi::c_void;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, COLORREF, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND,
    ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForSingleObject,
    INFINITE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowLongW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongW,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, LWA_ALPHA, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_RESTORE, SW_SHOWNOACTIVATE,
    SW_SHOWNORMAL, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("RBWSystemMonitor");
const SINGLE_INSTANCE_MUTEX: PCWSTR = w!("Local\\RBWSystemMonitor_SingleInstance");
const SHOW_WINDOW_EVENT: PCWSTR = w!("Local\\RBWSystemMonitor_ShowWindow");

/// Holds the named Win32 mutex guaranteeing a single running GUI instance.
pub struct SingleInstanceGuard(HANDLE);

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Acquires the single-instance Win32 mutex. Returns `None` if another instance already holds it.
pub fn acquire_single_instance(retry_on_relaunch: bool) -> Option<SingleInstanceGuard> {
    let attempts = if retry_on_relaunch { 15 } else { 1 };
    for idx in 0..attempts {
        if let Ok(handle) = unsafe { CreateMutexW(None, false, SINGLE_INSTANCE_MUTEX) } {
            let err = unsafe { GetLastError() };
            if err == ERROR_ALREADY_EXISTS {
                unsafe {
                    let _ = CloseHandle(handle);
                }
            } else if !handle.is_invalid() {
                return Some(SingleInstanceGuard(handle));
            }
        }
        if idx + 1 < attempts {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    None
}

/// Creates the named Win32 auto-reset event used to wake an existing tray-hidden instance.
pub fn create_show_window_event() -> Option<usize> {
    let handle = unsafe { CreateEventW(None, false, false, SHOW_WINDOW_EVENT) }.ok()?;
    if handle.is_invalid() {
        None
    } else {
        Some(handle.0 as usize)
    }
}

/// Signals the named Win32 event to wake up the existing instance's main window.
pub fn signal_existing_show_window() {
    if let Ok(handle) = unsafe { CreateEventW(None, false, false, SHOW_WINDOW_EVENT) } {
        if !handle.is_invalid() {
            unsafe {
                let _ = SetEvent(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

/// Signals a held show-window event handle (used on shutdown to unblock the waiter thread).
pub fn signal_show_window_handle(raw: usize) {
    let handle = HANDLE(raw as *mut c_void);
    if !handle.is_invalid() {
        unsafe {
            let _ = SetEvent(handle);
        }
    }
}

/// Blocks until the show-window event is signaled; returns `true` if signaled cleanly.
pub fn wait_show_window_handle(raw: usize) -> bool {
    let handle = HANDLE(raw as *mut c_void);
    if handle.is_invalid() {
        return false;
    }
    unsafe { WaitForSingleObject(handle, INFINITE) == WAIT_OBJECT_0 }
}

/// Closes a previously created show-window event handle.
pub fn close_show_window_handle(raw: usize) {
    let handle = HANDLE(raw as *mut c_void);
    if !handle.is_invalid() {
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
}

/// Restores and brings an existing `RBW System Monitor` window to the foreground.
pub fn focus_existing_main_window() {
    signal_existing_show_window();
    if let Ok(hwnd) = unsafe { FindWindowW(None, w!("RBW System Monitor")) } {
        if !hwnd.0.is_null() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

/// Configures `RBW Overlay` as a non-taskbar, non-activating topmost tool window with optional click-through.
pub fn configure_overlay_window(click_through: bool) -> bool {
    let Ok(hwnd) = (unsafe { FindWindowW(None, w!("RBW Overlay")) }) else {
        return false;
    };
    if hwnd.0.is_null() {
        return false;
    }

    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) };
    let needs_taskbar_refresh =
        (style & (WS_EX_TOOLWINDOW.0 as i32)) == 0 || (style & (WS_EX_APPWINDOW.0 as i32)) != 0;

    let mut new_style = (style & !(WS_EX_APPWINDOW.0 as i32))
        | (WS_EX_TOOLWINDOW.0 as i32)
        | (WS_EX_NOACTIVATE.0 as i32)
        | (WS_EX_TOPMOST.0 as i32);

    if click_through {
        new_style |= (WS_EX_LAYERED.0 as i32) | (WS_EX_TRANSPARENT.0 as i32);
    } else {
        new_style &= !((WS_EX_TRANSPARENT.0 as i32) | (WS_EX_LAYERED.0 as i32));
    }

    unsafe {
        if needs_taskbar_refresh {
            let _ = ShowWindow(hwnd, SW_HIDE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, new_style);
            if click_through {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        } else if new_style != style {
            SetWindowLongW(hwnd, GWL_EXSTYLE, new_style);
            if click_through {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            }
        } else if click_through {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
    }
    true
}

/// Reasserts `HWND_TOPMOST` on `RBW Overlay` without activating it so it stays visible over the Taskbar.
pub fn raise_overlay_topmost() {
    if let Ok(hwnd) = unsafe { FindWindowW(None, w!("RBW Overlay")) } {
        if !hwnd.0.is_null() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }
}

/// Returns `true` if the current process is running with elevated Administrator privileges.
pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok.is_err() || token.is_invalid() {
        return false;
    }

    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len: u32 = 0;
    let res = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    unsafe {
        let _ = CloseHandle(token);
    }

    res.is_ok() && elevation.TokenIsElevated != 0
}

/// Relaunches the current executable requesting UAC elevation (`runas`).
/// Returns `true` if the elevated process was started, or `false` if the user cancelled UAC.
pub fn relaunch_as_admin(extra_args: &str) -> bool {
    let Ok(exe_path) = std::env::current_exe() else {
        return false;
    };
    let Some(exe_str) = exe_path.to_str() else {
        return false;
    };

    let exe_wide: Vec<u16> = exe_str.encode_utf16().chain(std::iter::once(0)).collect();
    let args_wide: Vec<u16> = extra_args.encode_utf16().chain(std::iter::once(0)).collect();
    let args_ptr = if extra_args.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(args_wide.as_ptr())
    };

    let hinst = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_wide.as_ptr()),
            args_ptr,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    (hinst.0 as isize) > 32
}

fn expected_startup_cmd(exe_str: &str) -> String {
    format!("\"{exe_str}\" --autostart")
}

/// Registers or removes the current executable in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_start_with_windows(enabled: bool) -> bool {
    if enabled {
        let Ok(exe_path) = std::env::current_exe() else {
            return false;
        };
        let Some(exe_str) = exe_path.to_str() else {
            return false;
        };
        let cmd = expected_startup_cmd(exe_str);
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = unsafe {
            std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2)
        };

        let mut hkey = HKEY::default();
        let create_status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                Some(0),
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if create_status != ERROR_SUCCESS {
            return false;
        }
        let set_status =
            unsafe { RegSetValueExW(hkey, RUN_VALUE_NAME, Some(0), REG_SZ, Some(bytes)) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        set_status == ERROR_SUCCESS
    } else {
        let mut hkey = HKEY::default();
        let open_status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_status == ERROR_FILE_NOT_FOUND {
            return true;
        }
        if open_status != ERROR_SUCCESS {
            return false;
        }
        let del_status = unsafe { RegDeleteValueW(hkey, RUN_VALUE_NAME) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        del_status == ERROR_SUCCESS || del_status == ERROR_FILE_NOT_FOUND
    }
}

fn read_start_with_windows_raw() -> Option<String> {
    let mut hkey = HKEY::default();
    let open_status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_READ, &mut hkey) };
    if open_status != ERROR_SUCCESS {
        return None;
    }

    let mut size: u32 = 0;
    let query_size =
        unsafe { RegQueryValueExW(hkey, RUN_VALUE_NAME, None, None, None, Some(&mut size)) };
    if query_size != ERROR_SUCCESS || size == 0 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return None;
    }

    let mut buf = vec![0u8; size as usize];
    let mut reg_type = REG_VALUE_TYPE::default();
    let query_val = unsafe {
        RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if query_val != ERROR_SUCCESS || reg_type != REG_SZ {
        return None;
    }

    let u16_len = (size as usize).min(buf.len()) / 2;
    let mut wide = Vec::with_capacity(u16_len);
    for &chunk in buf[..u16_len * 2].as_chunks::<2>().0 {
        wide.push(u16::from_le_bytes(chunk));
    }
    while wide.last() == Some(&0) {
        wide.pop();
    }

    let raw = String::from_utf16_lossy(&wide).trim().to_string();
    if raw.is_empty() {
        None
    } else {
        Some(raw)
    }
}

/// Checks whether the `RBWSystemMonitor` Run entry exists and matches the current executable + `--autostart`.
pub fn is_start_with_windows_enabled() -> bool {
    let Some(reg_cmd) = read_start_with_windows_raw() else {
        return false;
    };
    let Ok(exe_path) = std::env::current_exe() else {
        return false;
    };
    let Some(exe_str) = exe_path.to_str() else {
        return false;
    };
    reg_cmd.eq_ignore_ascii_case(&expected_startup_cmd(exe_str))
}

/// If a Run registry entry exists for an older executable location or missing `--autostart`, updates it.
pub fn sync_start_with_windows_entry() -> bool {
    let Some(reg_cmd) = read_start_with_windows_raw() else {
        return false;
    };
    let Ok(exe_path) = std::env::current_exe() else {
        return false;
    };
    let Some(exe_str) = exe_path.to_str() else {
        return false;
    };
    if reg_cmd.eq_ignore_ascii_case(&expected_startup_cmd(exe_str)) {
        true
    } else {
        set_start_with_windows(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_mutex_blocks_duplicate_until_dropped() {
        let first = acquire_single_instance(false).expect("acquire first single-instance mutex");
        assert!(
            acquire_single_instance(false).is_none(),
            "second acquire must fail while first guard is alive"
        );
        drop(first);
        let reacquired =
            acquire_single_instance(false).expect("re-acquire mutex after dropping first guard");
        drop(reacquired);
    }
}

