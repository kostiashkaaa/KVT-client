//! Обработка срабатываний правил ошибок ядра, аварийного выхода и переподключения.

use super::{core_errors, Supervisor, TUN_IPV6};

impl Supervisor {
    /// Сработало правило ошибок ядра, после которого положено переподключиться.
    /// Переподключение идёт секунды, поэтому `Status` его не делает: служба
    /// запускает его отдельно, и «Отключить» его прерывает (`pipe::reconnect`).
    pub fn reconnect_pending(&self) -> bool {
        let Ok(issues) = self.issues.lock() else {
            return false;
        };
        let Some(issue) = issues.as_ref() else {
            return false;
        };
        if self.running.is_none() && !self.retry_after_exit {
            return false;
        }
        issue.action == core_errors::Action::Reconnect
            && ((issue.code == TUN_IPV6 && !self.ipv6_failed) || !self.reconnected)
    }

    /// Обрабатывает сработавшее правило ошибок ядра. `Some(текст)` — подключение
    /// остановлено, текст — причина для пользователя. Без `reconnect` правило, по
    /// которому надо переподключиться, остаётся ждать (`reconnect_pending`).
    pub async fn handle_issue(&mut self, reconnect: bool) -> Option<String> {
        if !reconnect && self.reconnect_pending() {
            return None;
        }
        let issue = self.issues.lock().ok()?.take()?;
        // Ядро уже не работает — действуем, только если это повтор после его выхода.
        let after_exit = std::mem::take(&mut self.retry_after_exit);
        if self.running.is_none() && !after_exit {
            return None;
        }
        match issue.action {
            core_errors::Action::Log => None,
            // Windows не дала задать адаптеру IPv6 (IPv6 выключен способом, которого не
            // видно в реестре). Без переподключения ядро сдалось бы через 15 попыток.
            // Не тратит общий повтор: следующий старт может упереться в «адаптер занят».
            core_errors::Action::Reconnect if issue.code == TUN_IPV6 && !self.ipv6_failed => {
                self.ipv6_failed = true;
                let plan = self.last_plan.clone()?;
                tracing::warn!(
                    "Windows не дала настроить IPv6 у адаптера — переподключение только с IPv4"
                );
                match self.connect(&plan).await {
                    Ok(()) => None,
                    Err(e) => Some(format!("{} {e}", issue.text)),
                }
            }
            core_errors::Action::Reconnect if !self.reconnected => {
                self.reconnected = true;
                let plan = self.last_plan.clone()?;
                tracing::warn!(code = %issue.code, "переподключение по ошибке ядра");
                match self.connect(&plan).await {
                    Ok(()) => None,
                    Err(e) => Some(format!("{} {e}", issue.text)),
                }
            }
            core_errors::Action::Reconnect | core_errors::Action::Stop => {
                tracing::warn!(code = %issue.code, "подключение остановлено по ошибке ядра");
                self.halt_core().await;
                Some(kvt_core::trf!(
                    "{} Подключение остановлено.",
                    "{} Connection stopped.",
                    issue.text
                ))
            }
        }
    }

    /// Останавливает ядро и zapret, но не kill switch: как при падении ядра,
    /// интернет мимо туннеля не открывается до явного «Отключить».
    pub(super) async fn halt_core(&mut self) {
        if let Some(mut running) = self.running.take() {
            let _ = running.child.kill().await;
        }
        self.stop_zapret().await;
    }

    /// Если ядро или zapret завершились сами — причина (последние строки лога).
    pub fn exited(&mut self) -> Option<String> {
        if let Some(reason) = self.zapret.as_mut().and_then(crate::zapret::Winws::exited) {
            self.set_zapret(None);
            let last = self.recent_log(1).pop().unwrap_or_default();
            tracing::error!(%reason, %last, "zapret завершился");
            // «Гибрид»: без winws ядро осталось бы работать, а статус — «ошибка»:
            // окно предлагало бы «Подключить», автопереключение перестало бы следить
            // за туннелем. Останавливаем и ядро — состояние совпадает со статусом,
            // kill switch (если включён) держит интернет закрытым, как при сбое ядра.
            if let Some(mut running) = self.running.take() {
                let _ = running.child.start_kill();
                tracing::info!("ядро остановлено вслед за zapret");
            }
            return Some(format!("{reason}: {last}"));
        }
        let running = self.running.as_mut()?;
        match running.child.try_wait() {
            Ok(Some(status)) => {
                self.running = None;
                let last = self.recent_log(1).pop().unwrap_or_default();
                tracing::error!(%status, %last, "ядро завершилось само");
                // «Гибрид»: без ядра winws продолжал бы менять трафик, а статус —
                // «ошибка». Переподключение запустит его заново вместе с ядром.
                if self.zapret.is_some() {
                    self.set_zapret(None);
                    tracing::info!("zapret остановлен вслед за ядром");
                }
                // Понятный текст, если последняя строка подходит под правило.
                let rule = self
                    .last_plan
                    .as_ref()
                    .and_then(|p| core_errors::classify(p.core, &last))
                    .filter(|r| r.action != core_errors::Action::Log);
                // Ошибка, после которой положено переподключиться, а ядро завершилось
                // раньше, чем её обработали (Wintun: «адаптер занят» — после остановки
                // ядра от адаптера остаётся устройство, которое Wintun убирает при
                // неудачной попытке, и следующая проходит). Переподключает handle_issue.
                if let Some(rule) =
                    rule.filter(|r| r.action == core_errors::Action::Reconnect && !self.reconnected)
                {
                    if let Ok(mut slot) = self.issues.lock() {
                        *slot = Some(core_errors::Triggered {
                            code: rule.code.clone(),
                            text: rule.message().to_owned(),
                            action: rule.action,
                        });
                        self.retry_after_exit = true;
                        return None;
                    }
                }
                let known = rule.map(|r| r.message().to_owned());
                Some(known.unwrap_or_else(|| {
                    kvt_core::trf!(
                        "VPN-ядро неожиданно остановилось: {last}",
                        "The VPN core stopped unexpectedly: {last}"
                    )
                }))
            }
            _ => None,
        }
    }
}
