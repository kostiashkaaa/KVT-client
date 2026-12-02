//! Ошибки загрузки подписки.

use kvt_core::i18n::tr;
use kvt_core::trf;

/// Почему подписка не загрузилась. Текст для пользователя — в `Display`, без ссылки:
/// в ней токен подписки. На границе с окном превращается в строку (`From`).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FetchError {
    /// Ссылка «добавить в приложение» без адреса подписки (текст из `kvt-core`).
    #[error("{0}")]
    AppLink(&'static str),
    #[error(
        "{}",
        tr("Ссылка на подписку повреждена", "The subscription link is broken")
    )]
    BrokenLink,
    #[error(
        "{}",
        tr(
            "Подписка загружается только по https",
            "Subscriptions load over https only"
        )
    )]
    NotHttps,
    #[error(
        "{}",
        tr("В ссылке нет адреса сервера", "The link has no server address")
    )]
    NoHost,
    /// Адрес указывает на этот компьютер или локальную сеть.
    #[error(
        "{}",
        tr(
            "Ссылка подписки указывает на этот компьютер или локальную сеть",
            "The subscription link points to this computer or a local network"
        )
    )]
    LocalNetwork,
    /// Лимит `NetGovernor` к серверу подписки: секунды до повтора.
    #[error("{}", trf!(
        "Слишком частые запросы к серверу подписки — повторите через {} с",
        "Too many requests to the subscription server — try again in {} s",
        .0
    ))]
    TooFrequent(u64),
    /// То же для других запросов окна (обновления, прокси Telegram).
    #[error("{}", trf!(
        "Слишком частые запросы к этому серверу — повторите через {} с",
        "Too many requests to this server — try again in {} s",
        .0
    ))]
    TooFrequentHost(u64),
    /// Признак ТСПУ: соединения к SNI замерли, `NetGovernor` держит паузу.
    #[error("{}", trf!(
        "Провайдер интернета притормозил соединения с этим сервером — подождите {} с",
        "Your ISP stalled connections to this server — wait {} s",
        .0
    ))]
    Frozen(u64),
    #[error("{}", tr(
        "Провайдер ограничивает число устройств и ждёт ID устройства — разрешите его в «Расширенных» у подписки",
        "The provider limits devices and expects a device ID — allow it in the subscription's “Advanced”",
    ))]
    HwidRequired,
    #[error(
        "{}",
        tr(
            "Провайдер не принял ID устройства — проверьте ID в «Расширенных» у подписки",
            "The provider rejected the device ID — check the ID in the subscription's “Advanced”",
        )
    )]
    HwidRejected,
    #[error("{}", tr(
        "У провайдера достигнут лимит устройств — удалите лишнее устройство в личном кабинете провайдера",
        "The provider's device limit is reached — remove an extra device in your provider's account",
    ))]
    HwidLimit,
    #[error(
        "{}",
        tr(
            "Сервер подписки не ответил вовремя",
            "The subscription server didn't respond in time",
        )
    )]
    Timeout,
    #[error("{}", tr(
        "Не удалось подключиться к серверу подписки — возможно, он заблокирован. Включите VPN и повторите",
        "Couldn't connect to the subscription server — it may be blocked. Turn on the VPN and try again",
    ))]
    Connect,
    #[error(
        "{}",
        tr(
            "Сервер подписки перенаправляет слишком много раз",
            "The subscription server redirects too many times",
        )
    )]
    TooManyRedirects,
    /// HTTP-код ответа.
    #[error("{}", trf!(
        "Сервер подписки ответил ошибкой {}",
        "The subscription server returned error {}",
        .0
    ))]
    Status(u16),
    #[error("{}", tr("Подписка слишком большая", "The subscription is too large"))]
    TooLarge,
    /// Прочая ошибка reqwest — уже без адреса (`describe`).
    #[error("{}", trf!(
        "Не удалось загрузить подписку: {}",
        "Couldn't load the subscription: {}",
        .0
    ))]
    Request(String),
    /// Ни один клиент из очереди не вернул ответа.
    #[error(
        "{}",
        tr("Не удалось загрузить подписку", "Couldn't load the subscription")
    )]
    Failed,
    /// Отравленный замок состояния (`errors::state_text`).
    #[error("{}", crate::errors::state_text())]
    State,
}

impl From<FetchError> for String {
    fn from(e: FetchError) -> Self {
        e.to_string()
    }
}
