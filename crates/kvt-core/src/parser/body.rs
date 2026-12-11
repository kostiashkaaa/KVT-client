//! Разбор и правка многострочного тела подписки и группы ручных ключей.

use super::{
    decode_base64_lenient, parse_uri, server_entry, sing_box_json, wireguard, xray_json, Entry,
    ParseError, SubscriptionContent, CHUNK_SEPARATOR, MAX_SUBSCRIPTION_LINES,
};
use crate::model::Server;
use std::collections::HashSet;

/// Самое длинное название сервера, которое можно задать вручную.
pub const MAX_NAME_CHARS: usize = 120;

/// Разбирает тело подписки: список ссылок, в том числе в base64, или конфиги Xray.
/// Тело из нескольких вставок (`CHUNK_SEPARATOR`) разбирается по кускам.
pub fn parse_subscription_body(body: &str) -> SubscriptionContent {
    let mut out = SubscriptionContent::default();
    let mut seen = HashSet::new();
    let mut offset = 0;
    for chunk in body.split(CHUNK_SEPARATOR) {
        offset += parse_chunk(&mut out, &mut seen, chunk, offset);
    }
    out
}

/// Одна вставка. `offset` — сколько строк было в предыдущих вставках (для номеров
/// строк в ошибках). Возвращает число строк этой вставки.
fn parse_chunk(
    out: &mut SubscriptionContent,
    seen: &mut HashSet<String>,
    chunk: &str,
    offset: usize,
) -> usize {
    // BOM в начале (текст из Блокнота) — не часть base64 и не часть ссылки.
    let trimmed = chunk.trim().trim_start_matches('\u{feff}').trim_start();

    let decoded;
    let text = if trimmed.contains("://") {
        trimmed
    } else if let Some(bytes) = decode_base64_lenient(trimmed) {
        decoded = String::from_utf8_lossy(&bytes).into_owned();
        decoded.as_str()
    } else {
        trimmed
    };

    // `.conf` WireGuard / AmneziaWG: многострочный, поэтому не строка-ссылка; в одной
    // вставке их может быть несколько. Номер «строки» в ошибках — номер конфига.
    // Тот же предел, что у списка ссылок: подписка из тысяч конфигов — та же «бомба».
    if wireguard::looks_like_conf(text) {
        let confs = wireguard::split_confs(text);
        let budget = MAX_SUBSCRIPTION_LINES.saturating_sub(offset);
        if confs.len() > budget {
            out.errors.push((offset + 1, ParseError::TooMany));
        }
        for (idx, conf) in confs.iter().take(budget).enumerate() {
            let entry = wireguard::parse_conf(conf).map(server_entry);
            add_entry(out, seen, offset + idx + 1, entry);
        }
        return text.lines().count();
    }
    // Обрывок `.conf` без `[Interface]` (не скопировался целиком, обрезался
    // буфер): без причины он терялся молча среди строк без ссылок.
    if wireguard::looks_partial_conf(text) {
        out.errors.push((
            offset + 1,
            ParseError::Unsupported(crate::i18n::tr(
                "конфиг WireGuard/AmneziaWG без раздела [Interface] — проверьте, скопировался ли файл целиком",
                "a WireGuard/AmneziaWG config without the [Interface] section — check that the whole file was copied",
            )),
        ));
        return text.lines().count();
    }

    let is_json = text.starts_with('{') || text.starts_with('[');
    // Конфиги sing-box и Xray: номер «строки» в ошибках — номер подключения или
    // конфига в массиве. sing-box первым: у его конфига тоже есть `outbounds`.
    let entries = is_json
        .then(|| sing_box_json::parse(text).or_else(|| xray_json::parse(text)))
        .flatten();
    if let Some(entries) = entries {
        // Тот же предел, что у списка ссылок: один JSON-конфиг не обходит
        // `MAX_SUBSCRIPTION_LINES` десятками тысяч outbound'ов.
        let budget = MAX_SUBSCRIPTION_LINES.saturating_sub(offset);
        let count = entries.len();
        if count > budget {
            out.errors.push((offset + 1, ParseError::TooMany));
        }
        for (idx, entry) in entries.into_iter().take(budget).enumerate() {
            add_entry(out, seen, offset + idx + 1, entry);
        }
        return count;
    }
    if is_json {
        out.errors.push((
            offset,
            ParseError::Unsupported(crate::i18n::tr(
                "JSON без списка подключений (outbounds)",
                "JSON without a list of connections (outbounds)",
            )),
        ));
        return 1;
    }
    if text.starts_with("proxies:") || text.contains("\nproxies:") {
        out.errors.push((
            offset,
            ParseError::Unsupported(crate::i18n::tr(
                "подписки Clash пока не поддерживаются",
                "Clash subscriptions aren't supported yet",
            )),
        ));
        return 1;
    }

    // Тот же предел и то же сообщение, что у JSON: лишнее не режется молча — иначе
    // пользователь не узнал бы, что видна только часть подписки.
    let budget = MAX_SUBSCRIPTION_LINES.saturating_sub(offset);
    let total = text.lines().count();
    if total > budget {
        out.errors.push((offset + 1, ParseError::TooMany));
    }
    for (idx, line) in text.lines().enumerate().take(budget) {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") || !line.contains("://") {
            continue;
        }
        add_entry(out, seen, offset + idx + 1, parse_uri(line));
    }
    total
}

/// Вставка для группы «Добавлено вручную» в виде ссылок, по одной на строку:
/// base64 раскрывается, конфиги Xray в JSON переводятся в ссылки. В группе остаются
/// только ссылки — тогда один сервер удаляется вместе со своей строкой.
/// Нераспознанное (например, Clash) остаётся как есть: разбор покажет ошибку.
pub fn normalize_pasted(body: &str) -> String {
    let trimmed = body.trim().trim_start_matches('\u{feff}').trim_start();
    let decoded;
    let text = if trimmed.contains("://") {
        trimmed
    } else if let Some(bytes) = decode_base64_lenient(trimmed) {
        decoded = String::from_utf8_lossy(&bytes).into_owned();
        decoded.trim()
    } else {
        trimmed
    };
    // `.conf` WireGuard / AmneziaWG — в ссылки `kvt-wg://`: одна строка на сервер.
    // Непригодный `.conf` пропускается, как конфиг JSON без подключений.
    if wireguard::looks_like_conf(text) {
        return wireguard::split_confs(text)
            .iter()
            .filter(|conf| wireguard::parse_conf(conf).is_ok())
            .map(|conf| wireguard::to_link(conf))
            .collect::<Vec<_>>()
            .join("\n");
    }
    if text.starts_with('{') || text.starts_with('[') {
        if let Some(links) = sing_box_json::links(text).or_else(|| xray_json::links(text)) {
            // Конфиг без поддерживаемого подключения пропускается — как и при разборе.
            return links.into_iter().flatten().collect::<Vec<_>>().join("\n");
        }
    }
    text.to_owned()
}

/// Убирает из тела группы «Добавлено вручную» строки сервера `target` (и его
/// точные повторы). `None` — строки этого сервера в теле нет (например, он из
/// нераспознанного куска). Пустые куски выбрасываются.
pub fn remove_server(body: &str, target: &Server) -> Option<String> {
    edit_server_lines(body, target, None)
}

/// Заменяет в теле группы «Добавлено вручную» строку сервера `target` на `line`
/// (точные повторы убираются). `None` — строки этого сервера в теле нет.
pub fn replace_server(body: &str, target: &Server, line: &str) -> Option<String> {
    edit_server_lines(body, target, Some(line))
}

fn edit_server_lines(body: &str, target: &Server, replacement: Option<&str>) -> Option<String> {
    let mut found = false;
    let chunks: Vec<String> = body
        .split(CHUNK_SEPARATOR)
        .map(|chunk| {
            normalize_pasted(chunk)
                .lines()
                .filter_map(|line| {
                    if !matches!(parse_uri(line), Ok(Entry::Server(s)) if *s == *target) {
                        return Some(line.to_owned());
                    }
                    // Первое вхождение заменяется, повторы выбрасываются.
                    let first = !found;
                    found = true;
                    replacement.filter(|_| first).map(str::to_owned)
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|chunk| !chunk.trim().is_empty())
        .collect();
    found.then(|| chunks.join(&format!("\n{CHUNK_SEPARATOR}\n")))
}

/// Ссылка на сервер с другим названием (фрагмент `#…`). Остальное не меняется.
pub fn with_name(line: &str, name: &str) -> Result<String, ParseError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ParseError::MissingField(crate::i18n::tr(
            "название",
            "name",
        )));
    }
    if name.chars().count() > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        return Err(ParseError::InvalidField {
            field: crate::i18n::tr("название", "name"),
            reason: crate::i18n::tr(
                "слишком длинное или с непечатаемыми символами",
                "too long or has non-printable characters",
            ),
        });
    }
    const SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'~');
    let base = line.trim().split('#').next().unwrap_or_default();
    let renamed = format!(
        "{base}#{}",
        percent_encoding::utf8_percent_encode(name, SET)
    );
    // Проверка: ссылка по-прежнему разбирается, и название то, что задали.
    match parse_uri(&renamed)? {
        Entry::Server(s) if s.name == name => Ok(renamed),
        _ => Err(ParseError::InvalidUrl),
    }
}

fn add_entry(
    out: &mut SubscriptionContent,
    seen: &mut HashSet<String>,
    line: usize,
    entry: Result<Entry, ParseError>,
) {
    match entry {
        Ok(Entry::Server(server)) => {
            if seen.insert(dedup_key(&server)) {
                out.servers.push(*server);
            } else {
                out.duplicates += 1;
            }
        }
        Ok(Entry::Info(text)) => out.info.push(text),
        Err(e) => out.errors.push((line, e)),
    }
}

fn dedup_key(s: &Server) -> String {
    // В ключ входит сериализованная модель целиком: два сервера с одним адресом,
    // но разными транспортами — разные варианты, и оба нужны адаптивному выбору.
    serde_json::to_string(s).unwrap_or_default()
}

pub(super) fn is_info_entry(s: &Server) -> bool {
    let addr = s.address.trim_matches(['[', ']']);
    let placeholder_v4 = |v4: std::net::Ipv4Addr| {
        v4.is_unspecified()
            || v4.is_loopback()
            || v4.is_link_local()
            || v4.is_multicast()
            || v4.is_broadcast()
    };
    let placeholder_ip = addr.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
        std::net::IpAddr::V4(v4) => placeholder_v4(v4),
        std::net::IpAddr::V6(v6) => {
            v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || v6.is_unicast_link_local()
                || v6.to_ipv4_mapped().is_some_and(placeholder_v4)
        }
    });
    placeholder_ip || crate::dns::is_localhost_name(addr) || s.port <= 1
}
