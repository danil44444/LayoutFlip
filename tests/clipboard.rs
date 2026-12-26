#![cfg(windows)]

#[path = "../src/clipboard.rs"]
mod clipboard;

use clipboard::Backup;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{
            DataExchange::{CloseClipboard, CountClipboardFormats, EmptyClipboard, OpenClipboard},
            StationsAndDesktops::*,
            Threading::*,
        },
        UI::{Controls::EM_SETSEL, WindowsAndMessaging::*},
    },
    core::w,
};

// Отдельный процесс теста использует только неинтерактивную оконную станцию
// с пустым буфером. Рабочий стол пользователя не переключается.
#[test]
fn copy_paste_and_restore() {
    unsafe {
        let pid = GetCurrentProcessId();
        let station = CreateWindowStationW(null(), 0, GENERIC_ALL, null());
        assert!(!station.is_null(), "{}", std::io::Error::last_os_error());
        let mut flags = USEROBJECTFLAGS::default();
        assert_ne!(
            GetUserObjectInformationW(
                station,
                UOI_FLAGS,
                (&raw mut flags).cast(),
                size_of::<USEROBJECTFLAGS>() as u32,
                null_mut()
            ),
            0
        );
        assert_eq!(flags.dwFlags & WSF_VISIBLE as u32, 0);
        assert_ne!(SetProcessWindowStation(station), 0);
        let desktop = CreateDesktopW(w!("LayoutFlipTest"), null(), null(), 0, GENERIC_ALL, null());
        assert!(!desktop.is_null());
        assert_ne!(SetThreadDesktop(desktop), 0);
        assert_eq!(GetProcessWindowStation(), station);

        let edit = CreateWindowExW(
            0,
            w!("EDIT"),
            null(),
            WS_POPUP,
            0,
            0,
            200,
            40,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!edit.is_null());
        let copy = |text: &str| {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            SetWindowTextW(edit, text.as_ptr());
            SendMessageW(edit, EM_SETSEL, 0, -1);
            SendMessageW(edit, WM_COPY, 0, 0);
        };
        let paste = || {
            SetWindowTextW(edit, w!(""));
            SendMessageW(edit, WM_PASTE, 0, 0);
            let mut buf = [0u16; 64];
            let len = GetWindowTextW(edit, buf.as_mut_ptr(), 64);
            String::from_utf16(&buf[..len as usize]).unwrap()
        };

        assert_eq!(CountClipboardFormats(), 0);
        let mut blank = Backup::save(edit).unwrap();
        copy("ghbdtn");
        assert_eq!(blank.selection(pid).unwrap(), "ghbdtn");
        blank.restore().unwrap();
        assert_eq!(CountClipboardFormats(), 0);

        copy("Сохранено 🦀");
        let mut old = Backup::save(edit).unwrap();
        copy("Ghbdtn");
        assert_eq!(old.selection(pid).unwrap(), "Ghbdtn");
        old.replace("Привет").unwrap();
        assert!(old.unchanged());
        assert_eq!(paste(), "Привет");
        old.restore().unwrap();
        assert_eq!(paste(), "Сохранено 🦀");

        let mut old = Backup::save(edit).unwrap();
        copy("руддщ");
        old.selection(pid).unwrap();
        old.replace("hello").unwrap();
        copy("Новое копирование");
        old.restore().unwrap();
        assert_eq!(paste(), "Новое копирование");
        assert_ne!(OpenClipboard(edit), 0);
        EmptyClipboard();
        CloseClipboard();
        DestroyWindow(edit);
    }
}
