//! Hidden window for what reaches the app from outside its own windows: the tray icon, the global shortcuts
//! and a second start of the program.

use crate::{Action, Message};
use std::cell::{Cell, OnceCell};
use tao::event_loop::EventLoopProxy;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_L, VK_LEFT, VK_NEXT,
                VK_P, VK_PRIOR, VK_RIGHT,
            },
            Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const CLASS: PCWSTR = w!("ytm-rust-events");
const TRAY: u32 = WM_APP + 1;
const SHOW: u32 = WM_APP + 2;

/// Together with Ctrl+Alt
const SHORTCUTS: [(&str, VIRTUAL_KEY, Action); 6] = [
    ("P", VK_P, Action::Toggle),
    ("→", VK_RIGHT, Action::Next),
    ("←", VK_LEFT, Action::Previous),
    ("L", VK_L, Action::Like),
    ("Page Up", VK_PRIOR, Action::Louder),
    ("Page Down", VK_NEXT, Action::Quieter),
];

thread_local! {
    static PROXY: OnceCell<EventLoopProxy<Message>> = const { OnceCell::new() };
    static ICON_SHOWN: Cell<bool> = const { Cell::new(false) };
    static TURKISH: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

pub struct Events(HWND);

impl Events {
    pub fn new(proxy: EventLoopProxy<Message>) -> Option<Self> {
        let _ = PROXY.with(|cell| cell.set(proxy));
        unsafe {
            TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            let instance = GetModuleHandleW(None).ok()?.into();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: CLASS, ..Default::default() });
            // Not a message-only window: those do not receive TaskbarCreated
            CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(instance), None).ok().map(Events)
        }
    }

    pub fn show_icon(&self, on: bool) {
        if ICON_SHOWN.replace(on) != on {
            notify(self.0, on);
        }
    }

    /// Language of the menu
    pub fn set_turkish(&self, on: bool) {
        TURKISH.set(on);
    }

    /// Returns the shortcuts that another program already uses.
    pub fn set_shortcuts(&self, on: bool) -> Vec<&'static str> {
        let mut taken = Vec::new();
        for (id, (label, key, action)) in SHORTCUTS.iter().enumerate() {
            let repeat = if matches!(action, Action::Louder | Action::Quieter) { Default::default() } else { MOD_NOREPEAT };
            unsafe {
                let _ = UnregisterHotKey(Some(self.0), id as i32);
                if on && RegisterHotKey(Some(self.0), id as i32, MOD_CONTROL | MOD_ALT | repeat, key.0.into()).is_err() {
                    taken.push(*label);
                }
            }
        }
        taken
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.show_icon(false); // Windows would leave a dead icon behind
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Called by a second start of the program: asks the running one to show itself.
pub fn show_running() {
    unsafe {
        if let Ok(window) = FindWindowW(CLASS, None) {
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
            let _ = PostMessageW(Some(window), SHOW, WPARAM(0), LPARAM(0));
        }
    }
}

fn send(message: Message) {
    PROXY.with(|cell| cell.get().map(|proxy| proxy.send_event(message)));
}

fn notify(window: HWND, on: bool) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY,
        ..Default::default()
    };
    for (to, from) in data.szTip.iter_mut().zip("YouTube Music".encode_utf16()) {
        *to = from;
    }
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        data.hIcon = LoadIconW(Some(module.into()), PCWSTR(1 as _)).unwrap_or_default();
        let _ = Shell_NotifyIconW(if on { NIM_ADD } else { NIM_DELETE }, &data);
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match (message, lparam.0 as u32) {
        (WM_HOTKEY, _) => {
            if let Some((_, _, action)) = SHORTCUTS.get(wparam.0) {
                send(Message::Do(*action));
            }
        }
        (TRAY, WM_LBUTTONUP) | (SHOW, _) => send(Message::Show),
        (TRAY, WM_RBUTTONUP) => open_menu(window),
        // Explorer restarted and lost every icon
        _ if message == TASKBAR_CREATED.get() && ICON_SHOWN.get() => notify(window, true),
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn open_menu(window: HWND) {
    let items = [
        ("Open YouTube Music", "YouTube Music'i aç", Some(Message::Show)),
        ("Mini player", "Mini oynatıcı", Some(Message::Mini)),
        ("", "", None),
        ("Play / pause", "Oynat / duraklat", Some(Message::Do(Action::Toggle))),
        ("Next song", "Sonraki şarkı", Some(Message::Do(Action::Next))),
        ("Previous song", "Önceki şarkı", Some(Message::Do(Action::Previous))),
        ("", "", None),
        ("Quit", "Çıkış", Some(Message::Quit)),
    ];
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (i, (english, turkish, message)) in items.iter().enumerate() {
            let kind = if message.is_some() { MF_STRING } else { MF_SEPARATOR };
            let _ = AppendMenuW(menu, kind, i + 1, &HSTRING::from(if TURKISH.get() { *turkish } else { *english }));
        }
        let _ = SetMenuDefaultItem(menu, 1, 0);
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let _ = SetForegroundWindow(window); // otherwise a click elsewhere does not close the menu
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, cursor.x, cursor.y, None, window, None);
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    };
    if let Some((_, _, Some(message))) = items.into_iter().nth(chosen.wrapping_sub(1)) {
        send(message);
    }
}
