//! Размер и позиция панели одним вызовом. Два вызова Tauri (`set_size`, затем
//! `set_position`) — это два кадра: при панели задач снизу окно сначала вырастало вниз,
//! за панель задач, и только потом подпрыгивало на место. `SetWindowPos` ставит
//! прямоугольник целиком — окно сразу там, где должно быть.
//!
//! У окна без рамки, но с тенью (`decorations(false)` + `shadow(true)`) Windows оставляет
//! невидимые поля вокруг содержимого: окно больше своей клиентской области. Tauri при
//! `set_size` прибавляет их сам, `SetWindowPos` — нет, поэтому поля считаются здесь так же,
//! как у Tauri: разность прямоугольника окна и клиентской области. Без них панель
//! получилась бы ниже и уже, чем нужно, и низ обрезало бы.

#![allow(unsafe_code)]

use tauri::WebviewWindow;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
};

/// Ставит окно так, чтобы его содержимое (клиентская область) было шириной `w` и высотой
/// `h` физических пикселей, а верхний левый угол окна — в `(x, y)`; ровно то, что делают
/// `set_size` и `set_position` по очереди, но за один вызов. `false` — окна уже нет или
/// система отказала: звать нужно прежние `set_size` и `set_position`.
pub(super) fn set(window: &WebviewWindow, x: i32, y: i32, w: i32, h: i32) -> bool {
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let hwnd = hwnd.0.cast();
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut client = outer;
    // SAFETY: `hwnd` — живой дескриптор окна панели, его только что вернул Tauri; оба
    // указателя ведут на локальные `RECT`, которые вызов только заполняет. Окно
    // принадлежит потоку интерфейса, и команды панели исполняются на нём же.
    unsafe {
        if GetWindowRect(hwnd, &mut outer) == 0 || GetClientRect(hwnd, &mut client) == 0 {
            return false;
        }
    }
    let extra_w = (outer.right - outer.left) - (client.right - client.left);
    let extra_h = (outer.bottom - outer.top) - (client.bottom - client.top);
    // SAFETY: тот же дескриптор; указатель порядка окон (`hwndInsertAfter`) при
    // `SWP_NOZORDER` не читается, поэтому null годится. Вызов ничего из переданного не хранит.
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            x,
            y,
            w + extra_w,
            h + extra_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) != 0
    }
}
