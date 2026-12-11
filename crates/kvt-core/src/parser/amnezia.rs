//! Ссылка `vpn://` из приложения Amnezia: экспорт настроек одной строкой (или QR).
//!
//! Тело — base64 (обычно url-без заполнения); внутри либо сразу JSON, либо
//! Qt-сжатые байты (`qCompress`: 4 байта ожидаемого размера + поток zlib — так
//! делает приложение Amnezia, `importController.cpp`). В JSON серверы лежат в
//! `containers`; нужен контейнер WireGuard/AmneziaWG, а в нём `last_config`:
//! либо готовый текст `.conf` (импорт третьих сторон кладёт его в `config`),
//! либо карта полей клиента (`client_priv_key`, `server_pub_key`, `hostName`…).
//!
//! Из карты собирается обычный `.conf` — и дальше работает общий разбор
//! (`wireguard::parse_conf`): нормализация, белые списки AmneziaWG, пределы.
//! Никаких сетей и команд: `.conf` пишет KVT из проверенных полей.

use super::wireguard::{self, MAX_CONF_LEN};
use super::{decode_base64_lenient, ParseError, MAX_NAME_CHARS};
use crate::i18n::tr;
use crate::model::Server;
use serde_json::Value;
use std::fmt::Write as _;

pub(super) const SCHEME: &str = "vpn";
/// Предел ссылки: сжатый JSON — сотни байт, несжатый — единицы килобайт.
pub(super) const MAX_LINK_LEN: usize = 256 * 1024;
/// Предел распакованного JSON: сжатый мусор может тянуться долго.
const MAX_CONTENT: usize = 512 * 1024;
/// Предел одного поля: теги `I1`–`I5` бывают в несколько килобайт.
const MAX_VALUE: usize = 16 * 1024;
/// Ключи AmneziaWG в `last_config` (как в самом приложении Amnezia,
/// `configKeys.h`): те же имена, что в `.conf`.
const AWG_CONF_KEYS: [&str; 25] = [
    "Jc",
    "Jmin",
    "Jmax",
    "S1",
    "S2",
    "S3",
    "S4",
    "H1",
    "H2",
    "H3",
    "H4",
    "I1",
    "I2",
    "I3",
    "I4",
    "I5",
    "HeaderProtectionKey",
    "ContentPaddingAddition",
    "RekeyAfterTime",
    "RekeyTimeout",
    "RejectAfterTime",
    "KeepaliveTimeout",
    "MaxHandshakeAttempts",
    "RandomTrailers",
    "DisableCookies",
];
const WG_PORT: u16 = 51820;

/// Причины, по которым в конфиге Amnezia не нашлось сервера: тексты статические —
/// `ParseError` не создаётся из строк со вставками.
fn unsupported_containers() -> ParseError {
    ParseError::Unsupported(tr(
        "в конфиге Amnezia нет списка containers",
        "the Amnezia config has no containers list",
    ))
}

fn unsupported_container() -> ParseError {
    ParseError::Unsupported(tr(
        "в конфиге Amnezia нет контейнера WireGuard/AmneziaWG",
        "the Amnezia config has no WireGuard/AmneziaWG container",
    ))
}

fn unsupported_last_config() -> ParseError {
    ParseError::Unsupported(tr(
        "в конфиге Amnezia нет настроек WireGuard (last_config)",
        "the Amnezia config has no WireGuard settings (last_config)",
    ))
}

fn missing(field: &'static str) -> ParseError {
    ParseError::MissingField(field)
}

/// `vpn://<base64>[#имя]`. Имя из фрагмента — важнее `description` из JSON.
pub(super) fn parse_link(input: &str) -> Result<Server, ParseError> {
    let rest = input
        .get(SCHEME.len() + 3..)
        .ok_or(ParseError::InvalidUrl)?;
    let (body, fragment) = rest.split_once('#').unwrap_or((rest, ""));
    let bytes = decode_base64_lenient(body).ok_or(ParseError::InvalidUrl)?;
    if bytes.len() > MAX_CONTENT {
        return Err(ParseError::TooLong);
    }
    let text = String::from_utf8(unpack(bytes)).map_err(|_| ParseError::InvalidUrl)?;
    let mut server = conf_from_json(&text)?;
    let renamed: String = super::decode_component(fragment)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let renamed = renamed.trim();
    if !renamed.is_empty() {
        server.name = renamed.chars().take(MAX_NAME_CHARS).collect();
    }
    Ok(server)
}

/// Qt-сжатие (`qCompress`): 4 байта ожидаемого размера (big-endian) + zlib.
/// Не похоже — байты как есть: Amnezia допускает и несжатый JSON.
fn unpack(bytes: Vec<u8>) -> Vec<u8> {
    if let Some(zlib) = bytes.get(4..) {
        // Предел — от распакованной бомбы: больше `MAX_CONTENT` не читаем.
        if let Ok(text) = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(zlib, MAX_CONTENT)
        {
            if !text.is_empty() {
                return text;
            }
        }
    }
    bytes
}

/// Строка конфигурации: значение — одной строкой, без `#` (иначе она сломала бы
/// собранный `.conf`), не длиннее `MAX_VALUE`.
fn line(conf: &mut String, key: &'static str, value: &str) -> Result<(), ParseError> {
    if value.is_empty()
        || value.len() > MAX_VALUE
        || value.contains('#')
        || value.chars().any(|c| c.is_control())
    {
        return Err(ParseError::InvalidField {
            field: key,
            reason: tr("недопустимое значение", "invalid value"),
        });
    }
    writeln!(conf, "{key} = {value}").map_err(|_| ParseError::TooLong)
}

fn required<'a>(v: &'a Value, key: &'static str) -> Result<&'a str, ParseError> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| missing(key))
}

fn conf_from_json(text: &str) -> Result<Server, ParseError> {
    let root: Value = serde_json::from_str(text).map_err(|_| ParseError::InvalidUrl)?;
    let containers = root
        .get("containers")
        .and_then(Value::as_array)
        .ok_or_else(unsupported_containers)?;
    // Приоритет — контейнер по умолчанию; иначе первый WireGuard/AmneziaWG.
    let default = root.get("defaultContainer").and_then(Value::as_str);
    let proto = |c: &Value| -> Option<&str> {
        match c.get("container").and_then(Value::as_str)? {
            "amnezia-awg" => Some("awg"),
            "amnezia-wireguard" => Some("wireguard"),
            _ => None,
        }
    };
    let mut fallback: Option<(&Value, &str)> = None;
    let mut chosen: Option<(&Value, &str)> = None;
    for c in containers {
        let Some(p) = proto(c) else { continue };
        if default.is_some_and(|d| c.get("container").and_then(Value::as_str) == Some(d)) {
            chosen = Some((c, p));
            break;
        }
        fallback.get_or_insert((c, p));
    }
    let (chosen, proto) = chosen.or(fallback).ok_or_else(unsupported_container)?;
    let config = chosen.get(proto).ok_or_else(unsupported_container)?;
    // Готовый `.conf` (импорт третьих сторон в самом Amnezia) — как есть.
    if let Some(raw) = config
        .get("config")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        return wireguard::parse_conf(raw);
    }
    let last = config
        .get("last_config")
        .and_then(Value::as_str)
        .ok_or_else(unsupported_last_config)?;
    let last: Value = serde_json::from_str(last).map_err(|_| ParseError::InvalidUrl)?;

    let mut conf = String::from("[Interface]\n");
    line(&mut conf, "PrivateKey", required(&last, "client_priv_key")?)?;
    line(&mut conf, "Address", required(&last, "client_ip")?)?;
    // DNS — из корня конфигурации Amnezia.
    let dns: Vec<&str> = root
        .get("dns1")
        .and_then(Value::as_str)
        .into_iter()
        .chain(root.get("dns2").and_then(Value::as_str))
        .collect();
    if !dns.is_empty() {
        line(&mut conf, "DNS", &dns.join(", "))?;
    }
    if let Some(mtu) = last.get("mtu").and_then(value_text) {
        line(&mut conf, "MTU", &mtu)?;
    }
    for key in AWG_CONF_KEYS {
        if let Some(v) = last.get(key).and_then(value_text) {
            line(&mut conf, key, &v)?;
        }
    }
    conf.push_str("[Peer]\n");
    line(&mut conf, "PublicKey", required(&last, "server_pub_key")?)?;
    if let Some(psk) = last.get("psk_key").and_then(Value::as_str) {
        line(&mut conf, "PresharedKey", psk)?;
    }
    let host = required(&last, "hostName")?;
    if host.contains(['[', ']']) {
        return Err(missing("hostName"));
    }
    let port = last
        .get("port")
        .and_then(value_text)
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(WG_PORT);
    let endpoint = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    line(&mut conf, "Endpoint", &endpoint)?;
    if let Some(ips) = last.get("allowed_ips").and_then(Value::as_array) {
        let ips: Vec<&str> = ips.iter().filter_map(Value::as_str).collect();
        if !ips.is_empty() {
            line(&mut conf, "AllowedIPs", &ips.join(", "))?;
        }
    }
    if let Some(keepalive) = last.get("persistent_keep_alive").and_then(value_text) {
        line(&mut conf, "PersistentKeepalive", &keepalive)?;
    }
    if conf.len() > MAX_CONF_LEN {
        return Err(ParseError::TooLong);
    }
    let mut server = wireguard::parse_conf(&conf)?;
    // Имя — из конфигурации Amnezia (его задаёт пользователь их приложения).
    let name = ["description", "displayName", "name"]
        .iter()
        .find_map(|k| root.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if let Some(name) = name {
        server.name = name.chars().take(MAX_NAME_CHARS).collect();
    }
    Ok(server)
}

/// Числа Amnezia пишет и числом, и строкой — берём как текст.
fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_uri;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;

    /// Ключи WireGuard: base64 ровно от 32 байт, иначе `wireguard::validate`
    /// отвергнет модель.
    const KEY: &str = "YEocP0XnRPOZ8pZDsCbSDY5vlNwFJCKjR8+Tl5n0DGM=";
    const KEY2: &str = "sRHdS8ss5pR0yWRe7LFSc2iMv5fHgVuOHEv7Hvaw9Qo=";

    /// Минимальный конфиг Amnezia с контейнером AWG.
    fn amnezia_json(awg: bool) -> String {
        let mut last = serde_json::json!({
            "client_priv_key": KEY,
            "client_ip": "10.8.1.2/32",
            "server_pub_key": KEY2,
            "hostName": "203.0.113.5",
            "port": 34567,
            "allowed_ips": ["0.0.0.0/0", "::/0"],
        });
        if awg {
            last["Jc"] = serde_json::json!(4);
            last["Jmin"] = serde_json::json!("40");
            last["Jmax"] = serde_json::json!("70");
            last["S1"] = serde_json::json!(15);
            last["S2"] = serde_json::json!(15);
        }
        let container = if awg {
            "amnezia-awg"
        } else {
            "amnezia-wireguard"
        };
        let proto = if awg { "awg" } else { "wireguard" };
        serde_json::json!({
            "description": "Мой Amnezia",
            "dns1": "10.8.1.1",
            "defaultContainer": container,
            "containers": [{
                "container": container,
                proto: { "last_config": last.to_string(), "port": 34567 },
            }],
        })
        .to_string()
    }

    /// Сжатие как у Qt (`qCompress`): 4 байта размера + zlib.
    fn qt_compress(data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend(miniz_oxide::deflate::compress_to_vec_zlib(data, 6));
        out
    }

    fn link(body: &[u8]) -> String {
        format!("vpn://{}", URL_SAFE_NO_PAD.encode(body))
    }

    #[test]
    fn native_awg_config_is_parsed() {
        for compressed in [false, true] {
            let json = amnezia_json(true);
            let body = if compressed {
                qt_compress(json.as_bytes())
            } else {
                json.into_bytes()
            };
            let server = match parse_uri(&link(&body)).unwrap() {
                crate::parser::Entry::Server(s) => *s,
                _ => panic!("ожидался сервер"),
            };
            assert_eq!(server.name, "Мой Amnezia");
            assert_eq!(server.address, "203.0.113.5");
            assert_eq!(server.port, 34567);
            let crate::model::Protocol::WireGuard(wg) = &server.protocol else {
                panic!("ожидался WireGuard");
            };
            // AWG-поля дошли до модели: ядро выберется форком sing-box.
            assert_eq!(
                wg.awg
                    .as_ref()
                    .unwrap()
                    .params
                    .get("jc")
                    .map(String::as_str),
                Some("4")
            );
            assert_eq!(wg.dns.first().map(String::as_str), Some("10.8.1.1"));
            assert!(
                crate::core_select::select_core(&server).core
                    == crate::core_select::CoreKind::SingBoxAwg
            );
        }
    }

    #[test]
    fn plain_wireguard_container_works_too() {
        let body = amnezia_json(false).into_bytes();
        let server = match parse_uri(&link(&body)).unwrap() {
            crate::parser::Entry::Server(s) => *s,
            _ => panic!("ожидался сервер"),
        };
        assert_eq!(
            crate::core_select::select_core(&server).core,
            crate::core_select::CoreKind::SingBox
        );
    }

    /// Конфиг с готовым `.conf` внутри `config` (так Amnezia сохраняет импорт
    /// третьих сторон) — берётся как есть.
    #[test]
    fn third_party_raw_conf_is_taken_directly() {
        let conf = format!(
            "[Interface]\nPrivateKey = {KEY}\nAddress = 10.8.1.2/32\n\n[Peer]\nPublicKey = {KEY2}\nEndpoint = 203.0.113.5:51820\nAllowedIPs = 0.0.0.0/0\n"
        );
        let json = serde_json::json!({
            "containers": [{
                "container": "amnezia-wireguard",
                "wireguard": {
                    "config": conf,
                    "last_config": "{}",
                },
            }],
        })
        .to_string();
        let server = match parse_uri(&link(&json.into_bytes())).unwrap() {
            crate::parser::Entry::Server(s) => *s,
            _ => panic!("ожидался сервер"),
        };
        assert_eq!(server.address, "203.0.113.5");
        assert_eq!(server.port, 51820);
    }

    #[test]
    fn name_fragment_wins_over_description() {
        let json = amnezia_json(false);
        let link = format!(
            "{}#{}",
            link(&json.into_bytes()),
            "%D0%A4%D0%B0%D0%B9%D0%BB"
        );
        let server = match parse_uri(&link).unwrap() {
            crate::parser::Entry::Server(s) => *s,
            _ => panic!("ожидался сервер"),
        };
        assert_eq!(server.name, "Файл");
    }

    #[test]
    fn ipv6_host_gets_brackets() {
        let mut root: Value = serde_json::from_str(&amnezia_json(false)).unwrap();
        let lc = root["containers"][0]["wireguard"]["last_config"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut last: Value = serde_json::from_str(&lc).unwrap();
        last["hostName"] = serde_json::json!("2001:db8::5");
        root["containers"][0]["wireguard"]["last_config"] = last.to_string().into();
        let server = match parse_uri(&link(&root.to_string().into_bytes())).unwrap() {
            crate::parser::Entry::Server(s) => *s,
            _ => panic!("ожидался сервер"),
        };
        assert_eq!(server.address, "2001:db8::5");
        let crate::model::Protocol::WireGuard(wg) = &server.protocol else {
            panic!("ожидался WireGuard");
        };
        assert_eq!(wg.peers[0].host, "2001:db8::5");
    }

    #[test]
    fn junk_is_rejected_with_a_reason() {
        // Не base64.
        assert!(matches!(
            parse_uri("vpn://!!!"),
            Err(ParseError::InvalidUrl)
        ));
        // base64, но не JSON.
        let bad = link(b"just text");
        assert!(matches!(parse_uri(&bad), Err(ParseError::InvalidUrl)));
        // JSON без контейнеров WireGuard (только openvpn).
        let openvpn = serde_json::json!({
            "containers": [{
                "container": "amnezia-openvpn",
                "openvpn": { "last_config": "{}" },
            }],
        })
        .to_string();
        let bad = link(&openvpn.into_bytes());
        match parse_uri(&bad) {
            Err(ParseError::Unsupported(reason)) => {
                assert!(reason.contains("Amnezia"), "{reason}")
            }
            other => panic!("ожидалась понятная причина: {other:?}"),
        }
        // last_config без нужных полей.
        let broken = serde_json::json!({
            "containers": [{
                "container": "amnezia-wireguard",
                "wireguard": { "last_config": "{\"hostName\":\"x\"}" },
            }],
        })
        .to_string();
        let bad = link(&broken.into_bytes());
        assert!(matches!(
            parse_uri(&bad),
            Err(ParseError::MissingField("client_priv_key"))
        ));
    }

    /// Значение с переводом строки не должно расшатать собранный `.conf`.
    #[test]
    fn multiline_value_is_refused() {
        let mut root: Value = serde_json::from_str(&amnezia_json(false)).unwrap();
        let lc = root["containers"][0]["wireguard"]["last_config"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut last: Value = serde_json::from_str(&lc).unwrap();
        last["client_priv_key"] = serde_json::json!("good\n[Peer]\nPublicKey = injected");
        root["containers"][0]["wireguard"]["last_config"] = last.to_string().into();
        let bad = link(&root.to_string().into_bytes());
        assert!(
            matches!(parse_uri(&bad), Err(ParseError::InvalidField { .. })),
            "перевод строки в значении — отказ"
        );
    }

    /// Бомба: сжатые нули распаковываются больше предела — отказ, не зависание.
    #[test]
    fn compressed_bomb_is_capped() {
        let zeros = vec![0u8; MAX_CONTENT * 4];
        let bomb = qt_compress(&zeros);
        let link = link(&bomb);
        assert!(matches!(parse_uri(&link), Err(ParseError::InvalidUrl)));
    }
}
