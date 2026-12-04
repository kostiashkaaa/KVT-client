//! Ошибки прокси для Telegram: в окно и журнал — текстом.

use kvt_core::tgproxy;

/// Почему прокси для Telegram не запустился или не получил список доменов.
/// В окно и журнал — текстом (`Display`).
#[derive(Debug, thiserror::Error)]
pub(crate) enum TgProxyError {
    #[error("{}", kvt_core::i18n::tr(
        "Не найден прокси для Telegram. Переустановите KVT (для разработки: scripts\\fetch-tgproxy.ps1).",
        "The Telegram proxy wasn't found. Reinstall KVT (for development: scripts\\fetch-tgproxy.ps1).",
    ))]
    Missing,
    #[error("{}", kvt_core::i18n::tr(
        "Файл прокси для Telegram изменён — KVT его не запустит. Переустановите KVT (для разработки: scripts\\fetch-tgproxy.ps1).",
        "The Telegram proxy file was modified — KVT won't run it. Reinstall KVT (for development: scripts\\fetch-tgproxy.ps1).",
    ))]
    Modified,
    #[error(
        "{}",
        kvt_core::i18n::tr(
            "Не удалось создать ключ прокси для Telegram.",
            "Couldn't create the Telegram proxy key.",
        )
    )]
    Key,
    #[error(
        "{}",
        kvt_core::i18n::tr(
            "Не найдена папка настроек Windows.",
            "The Windows settings folder wasn't found.",
        )
    )]
    NoConfigFolder,
    #[error(
        "{}",
        kvt_core::i18n::tr("Не найден каталог программы.", "The app folder wasn't found.")
    )]
    NoAppFolder,
    #[error(
        "{}",
        kvt_core::i18n::tr("Не найдена папка данных.", "The data folder wasn't found.")
    )]
    NoDataFolder,
    #[error("{}", kvt_core::trf!(
        "Порт {} занят другой программой — скорее всего, уже запущен другой прокси для Telegram (например, tg-ws-proxy Flowseal). Закройте его: адрес у прокси KVT тот же, Telegram перенастраивать не нужно.",
        "Port {} is taken by another app — most likely another Telegram proxy is running (e.g. Flowseal's tg-ws-proxy). Close it: KVT's proxy has the same address, so Telegram needs no reconfiguring.",
        tgproxy::PORT
    ))]
    PortBusy,
    #[error("{}", kvt_core::trf!(
        "Прокси для Telegram не запустился: {}",
        "The Telegram proxy didn't start: {}",
        .0
    ))]
    Start(String),
    /// Файловая операция, DPAPI, Job Object или сетевой клиент; текст — от системы.
    #[error("{0}")]
    Io(String),
    /// Лимит `NetGovernor` к GitHub.
    #[error(transparent)]
    Throttled(#[from] crate::fetch::FetchError),
    #[error("{}", kvt_core::trf!("GitHub ответил ошибкой {}", "GitHub returned error {}", .0))]
    Status(u16),
    #[error(
        "{}",
        kvt_core::i18n::tr("слишком большой ответ", "response too large")
    )]
    TooLarge,
    #[error("{}", kvt_core::i18n::tr("пустой список", "empty list"))]
    EmptyList,
    #[error(
        "{}",
        kvt_core::i18n::tr("ответ GitHub не разобран", "couldn't read the GitHub response")
    )]
    BadAnswer,
    #[error(
        "{}",
        kvt_core::i18n::tr(
            "Список уже обновляется — подождите несколько секунд.",
            "The list is already being updated — wait a few seconds."
        )
    )]
    Busy,
    #[error(
        "{}",
        kvt_core::i18n::tr(
            "Прокси уже обновляется — подождите.",
            "The proxy is already being updated — please wait."
        )
    )]
    Updating,
    #[error("{}", kvt_core::trf!(
        "Новая версия прокси не подошла: {}",
        "The new proxy version can't be used: {}",
        .0
    ))]
    Release(#[from] tgproxy::ReleaseError),
    #[error(
        "{}",
        kvt_core::i18n::tr(
            "Архив прокси не совпал с SHA-256 от GitHub — он испорчен по дороге. Попробуйте ещё раз позже.",
            "The proxy archive doesn't match GitHub's SHA-256 — it was damaged in transit. Try again later."
        )
    )]
    HashMismatch,
    #[error(
        "{}",
        kvt_core::i18n::tr(
            "В архиве прокси нет ровно одного tg-ws-proxy.exe разумного размера.",
            "The proxy archive doesn't hold exactly one tg-ws-proxy.exe of a sane size."
        )
    )]
    BadArchive,
    #[error("{}", kvt_core::trf!(
        "Новая версия прокси не прошла проверку ({}) — KVT остаётся на прежней.",
        "The new proxy version failed the check ({}) — KVT keeps the current one.",
        .0
    ))]
    Incompatible(&'static str),
}

impl From<TgProxyError> for String {
    fn from(e: TgProxyError) -> Self {
        e.to_string()
    }
}

impl TgProxyError {
    pub(super) fn io(e: impl std::fmt::Display) -> Self {
        Self::Io(e.to_string())
    }
}
