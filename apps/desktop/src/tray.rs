use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const EVENT: u32 = WM_APP + 0x342;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayAction {
    Dashboard,
    Start,
    Restart,
    Stop,
    Exit,
    RestoreIcon,
}
thread_local! {
    static NEXT: Cell<Option<TrayAction>> = const { Cell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
fn copy(buffer: &mut [u16], text: &str) {
    buffer.fill(0);
    let limit = buffer.len() - 1;
    for (slot, value) in buffer.iter_mut().take(limit).zip(text.encode_utf16()) {
        *slot = value;
    }
}

fn menu(hwnd: HWND) -> Option<TrayAction> {
    let commands = [
        ("Show dashboard", TrayAction::Dashboard),
        ("Start all", TrayAction::Start),
        ("Restart all", TrayAction::Restart),
        ("Stop all", TrayAction::Stop),
        ("Stop all and exit", TrayAction::Exit),
    ];
    unsafe {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return Some(TrayAction::Dashboard);
        }
        for (index, (label, _)) in commands.iter().enumerate() {
            AppendMenuW(popup, MF_STRING, index + 1, wide(label).as_ptr());
        }
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            cursor.x,
            cursor.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(popup);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        commands
            .get(selected.checked_sub(1)? as usize)
            .map(|(_, action)| *action)
    }
}

unsafe extern "system" fn callback(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    created: usize,
) -> LRESULT {
    if message == EVENT && wp == id {
        let action = match lp as u32 {
            WM_LBUTTONUP => Some(TrayAction::Dashboard),
            WM_RBUTTONUP => menu(hwnd),
            _ => None,
        };
        if action.is_some() {
            NEXT.set(action);
        }
        return 0;
    }
    if created != 0 && message as usize == created {
        NEXT.set(Some(TrayAction::RestoreIcon));
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    status: String,
    pub hidden: bool,
}
impl Tray {
    pub fn attach(window: &gpui_kit::Window) -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let hwnd = handle.hwnd.get() as HWND;
        unsafe {
            let created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            if SetWindowSubclass(hwnd, Some(callback), 1, created as usize) == 0 {
                return None;
            }
            let mut icon = LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1));
            if icon.is_null() {
                icon = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uCallbackMessage: EVENT,
                hIcon: icon,
                ..Default::default()
            };
            let mut tray = Self {
                data,
                status: String::new(),
                hidden: false,
            };
            copy(&mut tray.data.szTip, "Dev Orchestrator");
            tray.install().then_some(tray)
        }
    }
    fn install(&mut self) -> bool {
        self.data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        unsafe { Shell_NotifyIconW(NIM_ADD, &self.data) != 0 }
    }
    pub fn poll(&mut self, status: String) -> Option<TrayAction> {
        let action = NEXT.take();
        if action == Some(TrayAction::RestoreIcon) && !self.install() {
            self.show();
        }
        if status != self.status {
            copy(&mut self.data.szTip, &status);
            self.data.uFlags = NIF_TIP;
            if unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) } != 0 {
                self.status = status;
            }
        }
        action
    }
    pub fn hide(&mut self) -> bool {
        self.data.uFlags = NIF_TIP;
        unsafe {
            if Shell_NotifyIconW(NIM_MODIFY, &self.data) == 0 {
                return false;
            }
            ShowWindowAsync(self.data.hWnd, SW_HIDE);
        }
        self.hidden = true;
        true
    }
    pub fn show(&mut self) {
        unsafe {
            let hwnd = self.data.hWnd;
            ShowWindowAsync(
                hwnd,
                if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            SetForegroundWindow(hwnd);
        }
        self.hidden = false;
    }
    pub fn notify(&mut self, message: &str) -> bool {
        self.data.uFlags = NIF_INFO;
        self.data.dwInfoFlags = NIIF_ERROR;
        copy(
            &mut self.data.szInfoTitle,
            "Dev Orchestrator · Service failed",
        );
        copy(&mut self.data.szInfo, message);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) != 0 }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            RemoveWindowSubclass(self.data.hWnd, Some(callback), 1);
        }
    }
}
