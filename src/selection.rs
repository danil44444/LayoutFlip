use crate::{
    clipboard::{self, Backup},
    layout,
};
use std::{
    mem::size_of,
    ptr::null_mut,
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Controls::{EM_GETSEL, EM_REPLACESEL},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

type Result<T> = std::result::Result<T, &'static str>;
const NO_TEXT: &str = "Выделите текст в поле ввода и попробуйте ещё раз.";
const LOST_FOCUS: &str = "Окно или поле ввода сменилось. Замена отменена.";
const DENIED: &str = "Приложение не принимает команды копирования или вставки.";

fn wait(ms: u64, ready: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !ready() {
        if start.elapsed() >= Duration::from_millis(ms) {
            return false;
        }
        sleep(Duration::from_millis(8));
    }
    true
}

fn class_name(hwnd: HWND) -> String {
    let mut name = [0; 128];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..len as usize]).to_ascii_lowercase()
}

fn pid(hwnd: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut id) };
    id
}

fn focus() -> HWND {
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetGUIThreadInfo(0, &mut gui) } == 0 || gui.flags & GUI_INMENUMODE != 0 {
        return null_mut();
    }
    gui.hwndFocus
}

fn released() -> bool {
    [
        VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_SPACE, VK_LBUTTON, VK_RBUTTON,
    ]
    .iter()
    .all(|&key| unsafe { GetAsyncKeyState(key.into()) >= 0 })
}

fn shortcut(key: VIRTUAL_KEY) -> Result<()> {
    let input = |key, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let keys = [
        input(VK_CONTROL, 0),
        input(key, 0),
        input(key, KEYEVENTF_KEYUP),
        input(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(4, keys.as_ptr(), size_of::<INPUT>() as i32) };
    if sent != 4 {
        if sent > 0 {
            unsafe { SendInput(2, keys[2..].as_ptr(), size_of::<INPUT>() as i32) };
        }
        return Err(DENIED);
    }
    Ok(())
}

// Помним только последнее окно, а не ввод пользователя. При нажатии на
// значок Windows может успеть передать фокус панели задач или её меню.
#[derive(Clone, Copy)]
pub struct Target {
    hwnd: HWND,
    pid: u32,
}

impl Target {
    pub fn capture(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null()
            || matches!(
                class_name(hwnd).as_str(),
                "shell_traywnd"
                    | "shell_secondarytraywnd"
                    | "notifyiconoverflowwindow"
                    | "toplevelwindowforoverflowxamlisland"
                    | "layoutflip.tray"
                    | "#32768"
            )
        {
            return None;
        }
        Some(Self {
            hwnd,
            pid: pid(hwnd),
        })
    }

    pub fn foreground() -> Option<Self> {
        Self::capture(unsafe { GetForegroundWindow() })
    }

    pub fn convert(self, tray: HWND, from_tray: bool) -> Result<()> {
        let window = self.hwnd;
        if self.pid == 0
            || pid(window) != self.pid
            || unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 }
            || matches!(
                class_name(window).as_str(),
                "progman" | "workerw" | "consolewindowclass" | "cascadia_hosting_window_class"
            )
        {
            return Err(NO_TEXT);
        }
        if from_tray && unsafe { GetForegroundWindow() } != window {
            unsafe { SetForegroundWindow(window) };
            if !wait(
                300,
                || unsafe { GetForegroundWindow() == window } && !focus().is_null(),
            ) {
                return Err(LOST_FOCUS);
            }
        }
        let field = focus();
        if field.is_null()
            || unsafe { GetForegroundWindow() != window || GetAncestor(field, GA_ROOT) != window }
        {
            return Err(LOST_FOCUS);
        }
        if !wait(1500, released) {
            return Err("Отпустите клавиши после нажатия Ctrl+Alt+Пробел.");
        }
        let name = class_name(field);
        let plain = name == "edit" || name.starts_with("windowsforms10.edit.");
        let native = plain || name.starts_with("richedit");
        if native && unsafe { GetWindowLongW(field, GWL_STYLE) } & (ES_PASSWORD | ES_READONLY) != 0
        {
            return Err("Это поле защищено или доступно только для чтения.");
        }
        let editor = Editor {
            window,
            field,
            native,
        };
        let range = editor.range()?;
        if plain && let Some((start, end)) = range {
            return editor.flip_plain(start, end);
        }
        let mut backup = Backup::save(tray)?;
        let result = editor.flip(&mut backup, range);
        backup.restore()?;
        result
    }
}

struct Editor {
    window: HWND,
    field: HWND,
    native: bool,
}

impl Editor {
    // Стандартным полям Windows адресуем сообщения прямо в поле. В браузерах
    // и других редакторах используем их обычные команды Ctrl+C и Ctrl+V.
    fn message(&self, msg: u32, wparam: usize, lparam: isize) -> Result<usize> {
        let mut result = 0;
        let ok = unsafe {
            SendMessageTimeoutW(
                self.field,
                msg,
                wparam,
                lparam,
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                500,
                &mut result,
            )
        };
        if ok == 0 { Err(DENIED) } else { Ok(result) }
    }

    fn range(&self) -> Result<Option<(u32, u32)>> {
        if !self.native {
            return Ok(None);
        }
        let (mut start, mut end) = (0u32, 0u32);
        self.message(
            EM_GETSEL,
            (&raw mut start) as usize,
            (&raw mut end) as isize,
        )?;
        if start == end {
            Err(NO_TEXT)
        } else {
            Ok(Some((start, end)))
        }
    }

    fn active(&self) -> bool {
        unsafe { GetForegroundWindow() == self.window && focus() == self.field && released() }
    }

    // У обычного EDIT индексы выделения совпадают с позициями в UTF-16.
    // У RichEdit правила для переводов строк другие: там используем WM_COPY.
    fn flip_plain(&self, start: u32, end: u32) -> Result<()> {
        if start >= end || end > 1024 * 1024 || !self.active() {
            return Err(NO_TEXT);
        }
        let mut data = vec![0u16; end as usize + 1];
        let len = self.message(WM_GETTEXT, data.len(), data.as_mut_ptr() as isize)?;
        if len != end as usize {
            return Err(NO_TEXT);
        }
        let text = String::from_utf16(&data[start as usize..len]).map_err(|_| NO_TEXT)?;
        let corrected = layout::flip(&text);
        if corrected != text {
            let replacement: Vec<u16> = corrected.encode_utf16().chain([0]).collect();
            if !self.active() || self.range()? != Some((start, end)) {
                return Err(LOST_FOCUS);
            }
            // wParam = TRUE разрешает стандартную отмену по Ctrl+Z.
            self.message(EM_REPLACESEL, 1, replacement.as_ptr() as isize)?;
        }
        Ok(())
    }

    fn flip(&self, backup: &mut Backup, range: Option<(u32, u32)>) -> Result<()> {
        if !self.active() || clipboard::sequence() != backup.initial {
            return Err(LOST_FOCUS);
        }
        if self.native {
            self.message(WM_COPY, 0, 0)?;
        } else {
            shortcut(VK_C)?;
        }
        if !wait(500, || clipboard::sequence() != backup.initial) {
            return Err(NO_TEXT);
        }
        let original = backup.selection(pid(self.field))?;
        if original.is_empty() {
            return Err(NO_TEXT);
        }
        let corrected = layout::flip(&original);
        if corrected == original {
            return Ok(());
        }
        backup.replace(&corrected)?;
        if !self.active() || self.range()? != range || !backup.unchanged() {
            return Err(LOST_FOCUS);
        }
        if self.native {
            self.message(WM_PASTE, 0, 0)?;
        } else {
            shortcut(VK_V)?;
            // SendInput только ставит события в очередь. Даём редактору
            // обработать вставку перед восстановлением буфера обмена.
            sleep(Duration::from_millis(220));
        }
        Ok(())
    }
}
