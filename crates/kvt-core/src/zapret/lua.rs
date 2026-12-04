//! Проверка аргументов winws2, которые касаются Lua: `--lua-desync`, `--lua-init`,
//! `--blob`. Lua в winws2 открыт со стандартными библиотеками (`os.execute`, `io.open`),
//! а сам winws2 работает от SYSTEM, поэтому код из аргументов не принимается:
//!
//! - `--lua-desync` — только функции из [`DESYNC_FUNCTIONS`] (без `luaexec`) и
//!   параметры `ключ` или `ключ=значение` из безопасных символов;
//! - `--lua-init` — только `@%LUA%<скрипт комплекта>` (хэши — в `LUA_HASHES`) или
//!   строка ровно из [`INIT_LITERALS`];
//! - `--blob` — только `имя:0x<hex>`, без файлов.

use super::release::lua_scripts;

/// Подстановка каталога скриптов Lua (`lua` комплекта).
pub(super) const LUA: &str = "%LUA%";

/// Функции стратегий Flowseal 2.x и YouTube WS. `luaexec` (код из параметра) сюда не
/// входит намеренно.
const DESYNC_FUNCTIONS: &[&str] = &[
    "fake",
    "fakedsplit",
    "fakeddisorder",
    "hostfakesplit",
    "multisplit",
    "multidisorder",
    "send",
    "syndata",
    "udplen",
    "quic_upgrade",
    "wssize",
    "wssize_first_retry",
    "wssize_compensate",
];

/// Код строкой, который встречается в стратегиях Flowseal (`general (EXP)`): 256 нулевых
/// байт для фейка. Принимается только совпадение целиком.
const INIT_LITERALS: &[&str] = &["zero256=string.rep(string.char(0),256)"];

/// Длинный фейк из hex — уже не «шаблон», а неизвестные данные.
const MAX_BLOB_HEX: usize = 512;

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// Значение параметра: числа, имена, позиции (`sld+2`, `endhost-3`), списки через
/// запятую, `sni=www.google.com` внутри `tls_mod`.
fn param_value(s: &str) -> bool {
    s.len() <= 256
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ',' | '+' | '-' | '_' | '='))
}

/// `функция[:ключ[=значение]]…`.
pub(super) fn desync_ok(value: &str) -> bool {
    let mut parts = value.split(':');
    let Some(function) = parts.next() else {
        return false;
    };
    if !DESYNC_FUNCTIONS.contains(&function) {
        return false;
    }
    parts.all(|p| {
        let (key, val) = p.split_once('=').unwrap_or((p, ""));
        // `code` — параметр `luaexec`; у других функций его нет, но и пропускать незачем.
        ident(key) && key != "code" && param_value(val)
    })
}

/// `@%LUA%<скрипт комплекта>` или известная строка целиком.
pub(super) fn init_ok(value: &str) -> bool {
    if let Some(name) = value.strip_prefix('@').and_then(|v| v.strip_prefix(LUA)) {
        return lua_scripts().any(|s| s == name);
    }
    INIT_LITERALS.contains(&value)
}

/// `имя:0x<hex>`.
pub(super) fn blob_ok(value: &str) -> bool {
    let Some((name, data)) = value.split_once(':') else {
        return false;
    };
    let Some(hex) = data.strip_prefix("0x") else {
        return false;
    };
    ident(name)
        && !hex.is_empty()
        && hex.len() <= MAX_BLOB_HEX
        && hex.len() % 2 == 0
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Стратегия подделывает TCP timestamp (`tcp_ts=…`, `tcp_ts_up`): без включённых в
/// Windows timestamps в пакете нет этой опции, и такая подделка ничего не делает.
pub(super) fn uses_timestamps(value: &str) -> bool {
    value
        .split(':')
        .skip(1)
        .any(|p| p == "tcp_ts_up" || p.starts_with("tcp_ts="))
}
