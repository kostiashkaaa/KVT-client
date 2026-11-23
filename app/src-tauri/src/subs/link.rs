//! Ссылка подписки — секрет (в ней токен): окно её не получает. Показывается только
//! адрес сайта провайдера, а скопировать ссылку можно кнопкой — в буфер её кладёт Rust.

use super::*;

/// Адрес сайта провайдера из ссылки подписки (без пути и токена) — для подписи на
/// карточке. У подписок без ссылки (ручные ключи) и у нечитаемых ссылок — `None`.
pub(super) fn link_host(sub: &Subscription) -> Option<String> {
    host_of(sub.url.as_ref()?.expose())
}

fn host_of(link: &str) -> Option<String> {
    url::Url::parse(link).ok()?.host_str().map(str::to_owned)
}

/// Кладёт ссылку подписки в буфер обмена. Ссылка не попадает ни в окно, ни в журнал,
/// ни в историю буфера Windows (Win+V).
#[tauri::command]
pub fn copy_subscription_link(
    id: String,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let link = {
        let guard = state.store.lock().map_err(lock_err)?;
        guard
            .as_ref()
            .and_then(|s| s.get(&id))
            .ok_or(SubsError::Gone)?
            .url
            .clone()
            .ok_or(kvt_core::i18n::tr(
                "У этой подписки нет ссылки — ключи добавлены вручную.",
                "This subscription has no link — the keys were added manually.",
            ))?
    };
    let owner = window.hwnd().map_err(|_| copy_failed())?;
    if crate::qr::clipboard::set_private_text(owner.0.cast(), link.expose()) {
        Ok(())
    } else {
        Err(copy_failed())
    }
}

fn copy_failed() -> String {
    kvt_core::i18n::tr(
        "Не удалось скопировать: буфер обмена занят другой программой. Повторите.",
        "Couldn't copy: the clipboard is in use by another program. Try again.",
    )
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_has_neither_path_nor_token() {
        let host = host_of("https://sub.example.com:8443/api/sub/SECRET-TOKEN?x=1");
        assert_eq!(host.as_deref(), Some("sub.example.com"));
    }

    #[test]
    fn garbage_has_no_host() {
        assert_eq!(host_of("not a url"), None);
        assert_eq!(host_of(""), None);
    }
}
