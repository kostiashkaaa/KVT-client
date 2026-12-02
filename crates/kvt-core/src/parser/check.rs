//! Проверка уже разобранного `Server` на границе службы (IPC от окна не доверяем).

use super::{hysteria2, sanitized_extra, stream, ParseError, MAX_URI_LEN};
use crate::model::{Protocol, Security, Server, Transport};

/// Проверка сервера, который пришёл не из парсера: служба получает его по IPC от
/// окна и окну не доверяет — из этих полей она соберёт конфиг ядра, которое
/// работает от SYSTEM. Те же ограничения, что при разборе: адрес — имя хоста или
/// IP, строки без управляющих символов, `extra`, фрагментация и порты — по белому
/// списку. Ошибка не содержит значений полей.
pub fn check_server(s: &Server) -> Result<(), ParseError> {
    let invalid = |field: &'static str| ParseError::InvalidField {
        field,
        reason: crate::i18n::tr("недопустимое значение", "invalid value"),
    };

    fn add<'a>(
        texts: &mut Vec<(&'static str, &'a str)>,
        field: &'static str,
        value: Option<&'a str>,
    ) {
        if let Some(v) = value {
            texts.push((field, v));
        }
    }
    let mut texts: Vec<(&'static str, &str)> = vec![("address", s.address.as_str())];
    match &s.protocol {
        Protocol::Vless { id, encryption, .. } => {
            add(&mut texts, "id", Some(id.expose()));
            add(&mut texts, "encryption", encryption.as_deref());
        }
        Protocol::Trojan { password } | Protocol::AnyTls { password } => {
            add(&mut texts, "password", Some(password.expose()));
        }
        Protocol::Shadowsocks { method, password } => {
            add(&mut texts, "method", Some(method.as_str()));
            add(&mut texts, "password", Some(password.expose()));
        }
        Protocol::Hysteria2 {
            password,
            obfs,
            ports,
            pin_sha256,
        } => {
            add(&mut texts, "password", Some(password.expose()));
            if let Some(o) = obfs {
                add(&mut texts, "obfs", Some(o.kind.as_str()));
                add(&mut texts, "obfs-password", Some(o.password.expose()));
            }
            add(&mut texts, "pinSHA256", pin_sha256.as_deref());
            if let Some(p) = ports {
                if hysteria2::normalize_ranges(p).as_deref() != Ok(p.as_str()) {
                    return Err(invalid("ports"));
                }
            }
        }
        Protocol::Vmess { id, cipher } => {
            add(&mut texts, "id", Some(id.expose()));
            add(&mut texts, "cipher", Some(cipher.as_str()));
        }
        Protocol::Tuic {
            uuid,
            password,
            congestion,
            udp_relay_mode,
        } => {
            add(&mut texts, "uuid", Some(uuid.expose()));
            add(&mut texts, "password", Some(password.expose()));
            add(&mut texts, "congestion", congestion.as_deref());
            add(&mut texts, "udp_relay_mode", udp_relay_mode.as_deref());
        }
        Protocol::Socks { username, password } | Protocol::Http { username, password } => {
            add(
                &mut texts,
                "username",
                username.as_ref().map(crate::Secret::expose),
            );
            add(
                &mut texts,
                "password",
                password.as_ref().map(crate::Secret::expose),
            );
        }
        // Своя проверка: ключи, адреса и параметры AmneziaWG разобраны по полям.
        Protocol::WireGuard(wg) => {
            crate::wireguard::validate(wg).map_err(invalid)?;
            if !matches!(s.transport, Transport::Udp) || !matches!(s.security, Security::None) {
                return Err(invalid("transport"));
            }
        }
    }
    match &s.transport {
        Transport::Tcp | Transport::Quic | Transport::Udp => {}
        Transport::Ws { path, host } | Transport::HttpUpgrade { path, host } => {
            add(&mut texts, "path", Some(path.as_str()));
            add(&mut texts, "host", host.as_deref());
        }
        Transport::Grpc { service_name } => {
            add(&mut texts, "serviceName", Some(service_name.as_str()))
        }
        Transport::Xhttp {
            path,
            host,
            mode,
            extra,
        } => {
            add(&mut texts, "path", Some(path.as_str()));
            add(&mut texts, "host", host.as_deref());
            add(&mut texts, "mode", mode.as_deref());
            if let Some(e) = extra {
                if e.len() > MAX_URI_LEN || sanitized_extra(e).is_none() {
                    return Err(invalid("extra"));
                }
            }
        }
    }
    match &s.security {
        Security::None => {}
        Security::Tls(t) => {
            add(&mut texts, "sni", t.sni.as_deref());
            add(&mut texts, "ech", t.ech.as_deref());
            for a in &t.alpn {
                add(&mut texts, "alpn", Some(a.as_str()));
            }
        }
        Security::Reality(r) => {
            add(&mut texts, "sni", Some(r.sni.as_str()));
            add(&mut texts, "pbk", Some(r.public_key.as_str()));
            add(&mut texts, "sid", Some(r.short_id.as_str()));
            add(&mut texts, "spx", r.spider_x.as_deref());
        }
    }
    if let Some((field, _)) = texts
        .iter()
        .find(|(_, v)| v.len() > MAX_URI_LEN || v.chars().any(char::is_control))
    {
        return Err(invalid(field));
    }

    let address = s.address.trim_matches(['[', ']']);
    let host_ok = address.parse::<std::net::IpAddr>().is_ok()
        || matches!(url::Host::parse(address), Ok(url::Host::Domain(_)));
    if !host_ok {
        return Err(invalid("address"));
    }
    if s.port == 0 {
        return Err(invalid("port"));
    }
    if let Some(f) = &s.fragment {
        stream::fragment_from(&f.packets, &f.length, &f.delay)?;
    }
    if s.mux.is_some_and(|n| !(1..=1024).contains(&n)) {
        return Err(invalid("mux"));
    }
    Ok(())
}
