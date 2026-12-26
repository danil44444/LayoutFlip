//! Временная замена содержимого буфера. Пока буфер открыт, другое приложение
//! не может его изменить. Между открытиями сравниваем номера изменений.
use std::{ptr, thread::sleep, time::Duration};
use windows_sys::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*, Ole::*},
        UI::WindowsAndMessaging::GetWindowThreadProcessId,
    },
    core::w,
};

type Result<T> = std::result::Result<T, &'static str>;
const BUSY: &str = "Буфер обмена занят. Попробуйте ещё раз.";
const SAVE_ERROR: &str = "Не удалось сохранить буфер обмена. Замена отменена.";
const RESTORE_ERROR: &str = "Не удалось полностью восстановить буфер обмена.";
const MAX_BACKUP: usize = 32 * 1024 * 1024;
const MAX_TEXT: usize = 2 * 1024 * 1024;

pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

// SetClipboardData при успехе забирает владение блоком памяти.
struct Block(HGLOBAL);

impl Block {
    fn copy(bytes: &[u8]) -> Result<Self> {
        unsafe {
            let block = Self(GlobalAlloc(GMEM_MOVEABLE, bytes.len()));
            if block.0.is_null() {
                return Err(SAVE_ERROR);
            }
            let dest = GlobalLock(block.0).cast::<u8>();
            if dest.is_null() {
                return Err(SAVE_ERROR);
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
            GlobalUnlock(block.0);
            Ok(block)
        }
    }

    fn put(self, format: u32) -> bool {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return false;
        }
        std::mem::forget(self);
        true
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        unsafe { GlobalFree(self.0) };
    }
}

struct Open;

impl Open {
    fn new(hwnd: HWND) -> Result<Self> {
        for _ in 0..30 {
            if unsafe { OpenClipboard(hwnd) } != 0 {
                return Ok(Self);
            }
            sleep(Duration::from_millis(8));
        }
        Err(BUSY)
    }

    // Только форматы с дескриптором HGLOBAL. Ссылка живёт до GlobalUnlock.
    fn read<T>(&self, format: u32, max: usize, f: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        unsafe {
            let handle = GetClipboardData(format);
            if handle.is_null() {
                return Err(SAVE_ERROR);
            }
            let size = GlobalSize(handle);
            if size == 0 || size > max {
                return Err(SAVE_ERROR);
            }
            let data = GlobalLock(handle).cast::<u8>();
            if data.is_null() {
                return Err(SAVE_ERROR);
            }
            let result = f(std::slice::from_raw_parts(data, size));
            GlobalUnlock(handle);
            result
        }
    }

    fn text(&self) -> Result<String> {
        self.read(CF_UNICODETEXT.into(), MAX_TEXT, |bytes| {
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes);
            let mut text = String::new();
            for c in char::decode_utf16(units) {
                let c = c.map_err(|_| "Некорректный текст в буфере обмена.")?;
                if c == '\0' {
                    return Ok(text);
                }
                text.push(c);
            }
            Err("Не удалось прочитать выделенный текст.")
        })
    }

    fn copied_line(&self) -> bool {
        // Некоторые редакторы по Ctrl+C без выделения копируют целую строку.
        unsafe {
            let line_tag = RegisterClipboardFormatW(w!("MSDEVLineSelect"));
            let vs_tag =
                RegisterClipboardFormatW(w!("VisualStudioEditorOperationsLineCutCopyClipboardTag"));
            if IsClipboardFormatAvailable(line_tag) != 0 || IsClipboardFormatAvailable(vs_tag) != 0
            {
                return true;
            }
            let code = RegisterClipboardFormatW(w!("vscode-editor-data"));
            if IsClipboardFormatAvailable(code) == 0 {
                return false;
            }
            self.read(code, MAX_TEXT, |data| {
                let data: Vec<_> = data
                    .iter()
                    .copied()
                    .filter(|&b| b != 0 && b != b' ')
                    .collect();
                let flag = br#""isFromEmptySelection":true"#;
                Ok(data.windows(flag.len()).any(|w| w == flag))
            })
            .unwrap_or(true)
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

pub struct Backup {
    hwnd: HWND,
    formats: Vec<(u32, Block)>,
    pub initial: u32,
    restore_at: Option<u32>,
}

impl Backup {
    pub fn save(hwnd: HWND) -> Result<Self> {
        let open = Open::new(hwnd)?;
        let mut formats = Vec::new();
        let mut left = MAX_BACKUP;
        let mut format = 0;
        let mut bitmap_saved = false;
        let mut has_content = false;
        unsafe {
            // Системные форматы со своими типами дескрипторов (например,
            // HBITMAP) пропускаем. Для изображений Windows предоставляет DIB.
            let content = [
                RegisterClipboardFormatW(w!("HTML Format")),
                RegisterClipboardFormatW(w!("Rich Text Format")),
                RegisterClipboardFormatW(w!("PNG")),
            ];
            let metadata = [
                RegisterClipboardFormatW(w!("Preferred DropEffect")),
                RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
                RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
                RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")),
            ];
            while let next @ 1.. = EnumClipboardFormats(format) {
                format = next;
                match format as u16 {
                    CF_UNICODETEXT | CF_HDROP | CF_TIFF => (),
                    CF_DIB | CF_DIBV5 if !bitmap_saved => bitmap_saved = true,
                    _ if content.contains(&format) || metadata.contains(&format) => (),
                    _ => continue,
                }
                has_content |= !metadata.contains(&format);
                let data = open.read(format, left, |bytes| {
                    left -= bytes.len();
                    Block::copy(bytes)
                })?;
                formats.push((format, data));
            }
            if !has_content && CountClipboardFormats() > 0 {
                return Err(SAVE_ERROR);
            }
        }
        Ok(Self {
            hwnd,
            formats,
            initial: sequence(),
            restore_at: None,
        })
    }

    pub fn selection(&mut self, pid: u32) -> Result<String> {
        let open = Open::new(self.hwnd)?;
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(GetClipboardOwner(), &mut owner) };
        if owner != pid || sequence() == self.initial {
            return Err("Содержимое буфера обмена изменилось. Замена отменена.");
        }
        let result = if open.copied_line()
            || unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT.into()) } == 0
        {
            Err("Сначала выделите текст в поле ввода.")
        } else {
            open.text()
        };
        // Отложенная выдача формата сама может изменить номер.
        self.restore_at = Some(sequence());
        result
    }

    pub fn replace(&mut self, text: &str) -> Result<()> {
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let value = Block::copy(&bytes)?;
        let flag = Block::copy(&[0; 4])?;
        let open = Open::new(self.hwnd)?;
        if !self.unchanged() || unsafe { EmptyClipboard() } == 0 {
            return Err(BUSY);
        }
        let exclude =
            unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) };
        let ok = flag.put(exclude) && value.put(CF_UNICODETEXT.into());
        // При закрытии Windows добавляет синтезированные форматы текста и
        // меняет номер ещё раз. Не присваиваем себе чужое копирование.
        drop(open);
        let written = sequence();
        if unsafe { GetClipboardOwner() } != self.hwnd {
            self.restore_at = None;
            return Err(BUSY);
        }
        self.restore_at = Some(written);
        if ok { Ok(()) } else { Err(BUSY) }
    }

    pub fn unchanged(&self) -> bool {
        self.restore_at == Some(sequence())
    }

    pub fn restore(self) -> Result<()> {
        if self.restore_at.is_none() {
            return Ok(());
        }
        let _open = Open::new(self.hwnd).map_err(|_| RESTORE_ERROR)?;
        if !self.unchanged() {
            // Если пользователь уже скопировал что-то ещё — оставляем это.
            return Ok(());
        }
        if unsafe { EmptyClipboard() } == 0 {
            return Err(RESTORE_ERROR);
        }
        let mut ok = true;
        for (format, data) in self.formats {
            ok &= data.put(format);
        }
        if ok { Ok(()) } else { Err(RESTORE_ERROR) }
    }
}
