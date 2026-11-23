//! Буфер обмена. Для `screen` — две безобидные справки: номер изменения и есть ли
//! в нём картинка (буфер не открывается и не читается — содержимое окно берёт само,
//! когда пользователь вернулся в KVT). И запись секретного текста — ссылки подписки.

#![allow(unsafe_code)]

use std::time::Duration;
use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// Стандартные форматы картинки в буфере: Windows сама достраивает недостающие
/// из имеющихся, так что снимок экрана виден хотя бы одним из них.
const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

const CF_UNICODETEXT: u32 = 13;

/// Кладёт в буфер обмена секретный текст (ссылку подписки) так, чтобы он не попал
/// в историю буфера (Win+V) и не синхронизировался с другими устройствами. `owner` —
/// окно KVT: у буфера без владельца `SetClipboardData` не работает. `false` — буфер
/// занят другой программой или записать не удалось.
pub fn set_private_text(owner: HWND, text: &str) -> bool {
    let wide: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // Буфер на миг может держать другая программа: несколько попыток.
    let opened = (0..10).any(|attempt| {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(20));
        }
        // SAFETY: окно живо, пока выполняется команда; буфер закрывается ниже.
        unsafe { OpenClipboard(owner) != 0 }
    });
    if !opened {
        return false;
    }
    // SAFETY: буфер открыт этим потоком; EmptyClipboard делает окно его владельцем.
    let stored = unsafe { EmptyClipboard() != 0 } && put(CF_UNICODETEXT, &wide);
    if stored {
        // Без этих пометок Windows сохранила бы ссылку в историю и облачный буфер.
        for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
            let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: строка заканчивается нулём и живёт до конца вызова.
            let format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
            if format != 0 {
                put(format, &0u32.to_le_bytes());
            }
        }
    }
    // SAFETY: буфер открыт выше этим же потоком.
    unsafe { CloseClipboard() };
    stored
}

/// Отдаёт буферу копию `bytes` в формате `format`. Буфер должен быть открыт.
fn put(format: u32, bytes: &[u8]) -> bool {
    // SAFETY: блок выделен под `bytes.len()` и заблокирован на время копирования;
    // после успешного `SetClipboardData` им владеет система, при неудаче — освобождаем.
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if mem.is_null() {
            return false;
        }
        let dst = GlobalLock(mem).cast::<u8>();
        if dst.is_null() {
            GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        GlobalUnlock(mem);
        if SetClipboardData(format, mem).is_null() {
            GlobalFree(mem);
            return false;
        }
    }
    true
}

/// Номер изменения буфера обмена: растёт при каждой записи в него.
pub fn sequence() -> u32 {
    // SAFETY: функция без параметров, ничего не разыменовывает и буфер не открывает.
    unsafe { GetClipboardSequenceNumber() }
}

/// В буфере сейчас есть картинка (а не только текст или файлы).
pub fn has_image() -> bool {
    [CF_DIB, CF_DIBV5, CF_BITMAP]
        .into_iter()
        // SAFETY: формат — число, буфер не открывается.
        .any(|format| unsafe { IsClipboardFormatAvailable(format) } != 0)
}
