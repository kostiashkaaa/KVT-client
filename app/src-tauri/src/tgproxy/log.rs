//! Журнал прокси: секрет маскируется и при чтении в диагностику, и в файле на диске.

use std::path::PathBuf;
use std::sync::Mutex;

pub(super) static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Журнал прокси — последние строки, без секрета (для экспорта диагностики).
pub fn log_tail() -> String {
    let Some(path) = LOG_PATH.lock().ok().and_then(|p| p.clone()) else {
        return String::new();
    };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(300);
    lines[start..]
        .iter()
        .map(|l| mask_secret(l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Прокси печатает секрет при запуске (строка `Secret:` и ссылка `secret=dd…`).
pub(super) fn mask_secret(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        // 32 и больше шестнадцатеричных символов подряд — секрет (с `dd`/`ee` или без).
        if run.len() >= 32 {
            out.push_str("<скрыто>");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in line.chars() {
        if c.is_ascii_hexdigit() {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Маскирует секрет в журнале прокси (и в `.log.1`) на диске — не только при
/// чтении в окно. Вызывается при остановке прокси и перед его запуском: остаток
/// с прошлого запуска не должен лежать открытым, пока прокси не работает.
pub(super) fn sanitize_log() {
    let Some(path) = LOG_PATH.lock().ok().and_then(|p| p.clone()) else {
        return;
    };
    for path in [path.clone(), path.with_extension("log.1")] {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let masked: String = text.lines().map(mask_secret).collect::<Vec<_>>().join("\n");
        if masked != text {
            if let Err(e) = std::fs::write(&path, &masked) {
                tracing::warn!(error = %e, "журнал прокси не очищен от секрета");
            } else {
                tracing::info!("секрет прокси убран из журнала на диске");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mask_secret;

    #[test]
    fn secret_never_reaches_diagnostics() {
        let s = "00112233445566778899aabbccddeeff";
        assert_eq!(
            mask_secret(&format!("  Secret:        {s}")),
            "  Secret:        <скрыто>"
        );
        assert_eq!(
            mask_secret(&format!(
                "tg://proxy?server=127.0.0.1&port=1443&secret=dd{s}"
            )),
            "tg://proxy?server=127.0.0.1&port=1443&secret=<скрыто>"
        );
        let plain = "[127.0.0.1:61876] DC203 → CF proxy pool hit (kws203.pclead.co.uk)";
        assert_eq!(mask_secret(plain), plain);
    }
}
