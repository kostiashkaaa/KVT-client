//! Разбор `.bat` Flowseal: из файла берутся только аргументы `winws2.exe`, каждый флаг
//! сверяется с белым списком, пути — только через подстановки `%LISTS%` и `%LUA%`.

use super::lua::{self, LUA};
use super::youtube_ws::{OPTIONS_MARKER, PROFILE_MARKER};
use super::{title, valid_id, Strategy, ZapretError};

/// Флаги winws2, которые встречаются в стратегиях Flowseal 2.x и YouTube WS. Остальные
/// (`--debug`, `--wf-raw`, `--wf-save`, `--hostlist-auto`, `--user`…) отвергаются.
const ALLOWED_FLAGS: &[&str] = &[
    "--new",
    "--name",
    "--template",
    "--import",
    "--wf-tcp-out",
    "--wf-udp-out",
    "--wf-tcp-empty",
    "--filter-tcp",
    "--filter-udp",
    "--filter-l3",
    "--filter-l7",
    "--hostlist",
    "--hostlist-exclude",
    "--hostlist-domains",
    "--hostlist-exclude-domains",
    "--ipset",
    "--ipset-exclude",
    "--ipcache-hostname",
    "--ipcache-lifetime",
    "--payload",
    "--in-range",
    "--out-range",
    "--blob",
    "--lua-init",
    "--lua-desync",
];

/// Флаги, значение которых — файл списка из `lists`.
const FILE_FLAGS: &[&str] = &[
    "--hostlist",
    "--hostlist-exclude",
    "--ipset",
    "--ipset-exclude",
];

pub(super) const LISTS: &str = "%LISTS%";
pub(super) const GAME_TCP: &str = "%GameFilterTCP%";
pub(super) const GAME_UDP: &str = "%GameFilterUDP%";

/// Начало команды в `.bat`: всё после него — аргументы.
const COMMAND: &str = "winws2.exe\"";

/// Склеивает строки с `^` в конце и берёт всё после `winws2.exe"`. Пустая строка после
/// `^` команду не обрывает — так её читает и cmd, а Flowseal 2.x разделяет ими профили.
fn command_tail(text: &str) -> Option<String> {
    let mut joined = String::new();
    let mut collecting = false;
    for line in text.lines() {
        let line = line.trim_end();
        if !collecting {
            let Some(pos) = line.find(COMMAND) else {
                continue;
            };
            collecting = true;
            joined.push_str(&line[pos + COMMAND.len()..]);
        } else if line.is_empty() {
            continue;
        } else {
            joined.push(' ');
            joined.push_str(line);
        }
        match joined.strip_suffix('^') {
            Some(rest) => joined.truncate(rest.len()),
            None => return Some(joined),
        }
    }
    collecting.then_some(joined)
}

/// Разбор как в cmd: кавычки группируют, `^` экранирует следующий символ.
fn tokenize(s: &str) -> Result<Vec<String>, ZapretError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '^' if !quoted => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if quoted {
        return Err(ZapretError::Quote);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

fn safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Значение без путей и спецсимволов: порты, числа, режимы, домены, диапазоны (`-n3`).
fn safe_plain(value: &str) -> bool {
    value
        .replace(GAME_TCP, "")
        .replace(GAME_UDP, "")
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ',' | ':' | '=' | '+' | '_' | '-'))
}

/// Имя профиля (`--name="Domain Quic"`): буквы, цифры, пробел — только для журнала winws2.
fn safe_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))
}

pub(super) fn check_arg(arg: &str) -> Result<(), ZapretError> {
    // Маркеры YouTube WS раскрывает `render` из своих констант.
    if arg == OPTIONS_MARKER || arg == PROFILE_MARKER {
        return Ok(());
    }
    let (flag, value) = match arg.split_once('=') {
        Some((f, v)) => (f, Some(v)),
        None => (arg, None),
    };
    if !ALLOWED_FLAGS.contains(&flag) {
        return Err(ZapretError::Flag(flag.to_owned()));
    }
    let Some(value) = value else {
        return Ok(());
    };
    let ok = match flag {
        "--lua-desync" => lua::desync_ok(value),
        "--lua-init" => lua::init_ok(value),
        "--blob" => lua::blob_ok(value),
        "--name" => safe_name(value),
        _ => match value.strip_prefix(LISTS) {
            Some(name) => FILE_FLAGS.contains(&flag) && safe_file_name(name),
            None => !value.contains(LUA) && safe_plain(value),
        },
    };
    if ok {
        Ok(())
    } else {
        Err(ZapretError::Value(flag.to_owned(), value.to_owned()))
    }
}

/// Стратегия из текста `.bat`. Любой неизвестный флаг или путь — ошибка целиком.
pub fn parse_bat(id: &str, text: &str) -> Result<Strategy, ZapretError> {
    if !valid_id(id) {
        return Err(ZapretError::UnknownStrategy(id.to_owned()));
    }
    let tail = command_tail(text).ok_or(ZapretError::NoWinws)?;
    let args = tokenize(&tail)?;
    if args.is_empty() {
        return Err(ZapretError::NoWinws);
    }
    for arg in &args {
        check_arg(arg)?;
    }
    let needs_timestamps = args.iter().any(|a| {
        a.strip_prefix("--lua-desync=")
            .is_some_and(lua::uses_timestamps)
    });
    Ok(Strategy {
        id: id.to_owned(),
        title: title(id),
        recommended: !text.contains("NOT RECOMMENDED"),
        needs_timestamps,
        args,
    })
}
