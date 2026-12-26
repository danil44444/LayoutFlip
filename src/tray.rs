use crate::selection::Target;
use std::{
    cell::Cell,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{Accessibility::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("LayoutFlip.Tray");
const TRAY: u32 = WM_APP + 1;
const HINT: u32 = WM_APP + 2;
const HOTKEY: i32 = 1;
const HELP: &str = "Выделите текст и нажмите Ctrl+Alt+Пробел или значок АЯ в трее.";
const MOUSE_ONLY: &str =
    "Сочетание Ctrl+Alt+Пробел недоступно. Выделите текст и нажмите значок АЯ в трее.";

// Обе функции обратного вызова Windows выполняются в потоке с циклом сообщений.
thread_local! {
    static LAST: Cell<Option<Target>> = const { Cell::new(None) };
    static RESTART: Cell<u32> = const { Cell::new(0) };
    static HAS_HOTKEY: Cell<bool> = const { Cell::new(false) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn write_utf16(dest: &mut [u16], text: &str) {
    let room = dest.len() - 1;
    for (slot, unit) in dest[..room].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
    }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn add_icon(hwnd: HWND) -> bool {
    unsafe {
        let mut data = icon_data(hwnd);
        data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        data.uCallbackMessage = TRAY;
        data.hIcon = LoadImageW(
            GetModuleHandleW(null()),
            1 as PCWSTR,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        let tip = if HAS_HOTKEY.get() {
            "LayoutFlip  •  RU ↔ EN\nИсправить выделение: Ctrl+Alt+Пробел"
        } else {
            "LayoutFlip  •  RU ↔ EN\nЩёлкните, чтобы исправить выделение"
        };
        write_utf16(&mut data.szTip, tip);
        !data.hIcon.is_null() && Shell_NotifyIconW(NIM_ADD, &data) != 0
    }
}

fn notify(hwnd: HWND, text: &str) {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
    write_utf16(&mut data.szInfoTitle, "LayoutFlip  •  RU ↔ EN");
    write_utf16(&mut data.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

fn convert(hwnd: HWND, target: Option<Target>, from_tray: bool) {
    if BUSY.replace(true) {
        return;
    }
    let result = target
        .ok_or("Сначала выделите текст в поле ввода.")
        .and_then(|editor| editor.convert(hwnd, from_tray));
    if let Err(message) = result {
        notify(hwnd, message);
    }
    BUSY.set(false);
}

fn menu(hwnd: HWND) {
    let target = Target::foreground().or(LAST.get());
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let action = if HAS_HOTKEY.get() {
            w!("Исправить выделение\tCtrl+Alt+Пробел")
        } else {
            w!("Исправить выделение")
        };
        AppendMenuW(menu, MF_STRING, 1, action);
        AppendMenuW(menu, MF_STRING, 2, w!("Как пользоваться…"));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 3, w!("Выход"));
        SetMenuDefaultItem(menu, 1, 0);
        let mut pos = POINT::default();
        GetCursorPos(&mut pos);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pos.x,
            pos.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match cmd {
            1 => convert(hwnd, target, true),
            2 => {
                let tip = if HAS_HOTKEY.get() { HELP } else { MOUSE_ONLY };
                let info = format!(
                    "{tip}\n\nПримеры:\n    Ghbdtn → Привет\n    Руддщ → Hello\n\nВыделяйте только ошибочный фрагмент. Для отмены нажмите Ctrl+Z в редакторе.\n\nАктивная раскладка клавиатуры не меняется.\0"
                );
                let text: Vec<_> = info.encode_utf16().collect();
                MessageBoxW(
                    hwnd,
                    text.as_ptr(),
                    w!("LayoutFlip  •  RU ↔ EN"),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            3 => {
                DestroyWindow(hwnd);
            }
            _ => (),
        }
    }
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if let Some(target) = Target::capture(window) {
        LAST.set(Some(target));
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if wp == HOTKEY as usize => convert(hwnd, Target::foreground(), false),
        TRAY => match lp as u32 {
            WM_LBUTTONUP => convert(hwnd, Target::foreground().or(LAST.get()), true),
            WM_RBUTTONUP => menu(hwnd),
            _ => (),
        },
        HINT => notify(hwnd, if HAS_HOTKEY.get() { HELP } else { MOUSE_ONLY }),
        WM_DESTROY => unsafe {
            UnregisterHotKey(hwnd, HOTKEY);
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
            PostQuitMessage(0);
        },
        _ if msg != 0 && msg == RESTART.get() => {
            add_icon(hwnd);
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    0
}

fn start() -> bool {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            lpszClassName: CLASS,
            hInstance: GetModuleHandleW(null()),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return false;
        }
        // Скрытое окно принимает команды трея и сообщение о перезапуске Explorer.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("LayoutFlip"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        if hwnd.is_null() {
            return false;
        }
        RESTART.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        HAS_HOTKEY.set(
            RegisterHotKey(
                hwnd,
                HOTKEY,
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                VK_SPACE.into(),
            ) != 0,
        );
        if !add_icon(hwnd) {
            DestroyWindow(hwnd);
            return false;
        }
        LAST.set(Target::foreground());
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        PostMessageW(hwnd, HINT, 0, 0);
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if !hook.is_null() {
            UnhookWinEvent(hook);
        }
        true
    }
}

pub fn run() {
    unsafe {
        let instance = CreateMutexW(null(), 0, w!("Local\\LayoutFlip.Tray.RuEn"));
        if !instance.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let hwnd = FindWindowW(CLASS, null());
            if !hwnd.is_null() {
                PostMessageW(hwnd, HINT, 0, 0);
            }
        } else if instance.is_null() || !start() {
            MessageBoxW(
                null_mut(),
                w!("Не удалось запустить LayoutFlip в области уведомлений."),
                w!("LayoutFlip"),
                MB_OK | MB_ICONERROR,
            );
        }
        if !instance.is_null() {
            CloseHandle(instance);
        }
    }
}
