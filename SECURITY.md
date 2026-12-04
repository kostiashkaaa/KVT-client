# Безопасность

KVT отвечает за то, куда уходит ваш трафик, поэтому к уязвимостям мы относимся серьёзно.

## Как сообщить об уязвимости

Пожалуйста, **не открывайте публичный Issue**. Сообщите приватно через
[Security Advisories](https://github.com/kostiashkaaa/KVT-client/security/advisories/new)
этого репозитория («Report a vulnerability»).

Опишите, что можно сделать и как это воспроизвести, и укажите версию KVT и Windows.
Не прикладывайте свои настоящие ключи и ссылки подписок.

Мы ответим, как только разберёмся, и выпустим исправление новой версией на странице
[Releases](https://github.com/kostiashkaaa/KVT-client/releases). Если хотите, укажем вас
в описании исправления.

## Что особенно важно

- утечки трафика или DNS мимо туннеля, в том числе при обрыве и с включённым kill switch;
- способы управлять службой KVT (у неё права администратора) из чужой программы;
- утечка ключей, ссылок подписок или адресов серверов в журналы, диагностику или окно;
- разбор подписок и ссылок, после которого KVT падает или делает лишнее.

## Модель угроз

Что KVT защищает, от кого и где проходят границы доверия. Устройство подробнее — в
[ARCHITECTURE.md](ARCHITECTURE.md).

**Что защищаем:** трафик и DNS — не уходят мимо туннеля, пока VPN включён (с kill
switch — и пока он переподключается или упал); секреты — ключи серверов, ссылки
подписок с токенами, адреса серверов; систему — служба работает от SYSTEM, и через неё
нельзя получить эти права.

**Границы доверия:**

| Граница | Что проверяется |
|---|---|
| Окно (`kvt.exe`, права пользователя) → служба (SYSTEM) | named pipe только для SYSTEM, администраторов и интерактивных пользователей, только локально; клиент — `kvt.exe` из каталога службы, у установленной службы его SHA-256 сверяется с манифестом в `ProgramData\KVT` (нет манифеста — отказ); пока VPN, zapret или kill switch работают, команды принимаются только от пользователя Windows, который их включил (владелец также сохраняется в `ProgramData\KVT\run\kill-switch.on` на случай сбоя службы в рамках текущей загрузки Windows), или от администратора (`access.rs`), с проверкой и при приёме команды (атомарный переход в `Connecting`), и повторно под блокировкой состояния (включая `ZapretUpdate`); только типизированные команды `kvt_core::ipc`, без путей, аргументов и сырых конфигов — конфиг ядра служба строит сама; системные утилиты запускаются только по абсолютному пути из `System32`; `Ping` и пробы проверяют только неслужебные порты и публичные адреса как до, так и после DoH/DNS-разрешения |
| Провайдер подписки → KVT | подписка разбирается только в окне, без прав; служба заново проверяет пришедший сервер (`check_server`, синтаксис хоста в `downloadSettings.address`); loopback, link-local и `*.localhost` отсеиваются из списка серверов; ответ ограничен по размеру, запросы к локальной сети и `localhost` запрещены (включая редиректы), ID устройства при перенаправлении на другой хост не отправляется |
| Ядро (Xray, sing-box, sing-box для AmneziaWG, winws2 и его скрипты Lua) | приходят только с выпуском KVT, со сверкой SHA-256; работают в Job Object службы; ядро AmneziaWG (форк sing-box-lx, один сопровождающий) запускается только для серверов AmneziaWG — остальные идут на ядра без форка; из `.conf` берутся только ключи, адреса и параметры обфускации по белому списку, команды `PostUp`/`PreUp` не выполняются; конфиг с секретами лежит на диске до старта ядра в каталоге только для SYSTEM и администраторов; аргументы winws2 берутся из стратегий Flowseal по белому списку флагов: Lua — только скрипты комплекта с известным SHA-256, без `luaexec` и без кода строкой (кроме одной известной строки стратегии EXP), `--blob` — только hex |
| Сеть и WFP (`kvt-service`) | `DnsGuard` и kill switch блокируют мимо туннеля DNS/DoT (порты 53, 853), а также локальные multicast-протоколы разрешения имён mDNS (5353) и LLMNR (5355); при отсутствии IPv6 у TUN исходящий IPv6 мимо туннеля закрывается; каждый подслой WFP создаётся в динамической сессии с уникальным GUID |
| Диск | ссылки подписок и ключи — DPAPI текущего пользователя; каталоги службы в `ProgramData\KVT` — только SYSTEM и администраторы, каталог с чужим владельцем убирается в сторону и создаётся заново |
| Журналы, диагностика, окно | ключи, токены, UUID, `header_protection_key` и адреса серверов маскируются (`kvt_core::redact`); при копировании ссылки подписки запрещаются история буфера обмена и облачная синхронизация Windows; в WebView уходят только данные для показа |

**От кого защищаемся:** другая программа или другой пользователь на том же компьютере
без прав администратора; провайдер подписки с враждебным ответом; провайдер интернета,
который подменяет DNS, режет и замораживает соединения.

**Вне модели:** администратор компьютера и вредоносная программа с его правами —
они могут заменить службу; программа, запущенная от вашего же имени, может читать
то, что расшифровывает DPAPI (ссылки подписок); взлом самого VPN-сервера; анализ
трафика по объёму и времени. Подписи кода пока нет: сверка с манифестом защищает от
подмены `kvt.exe` без прав администратора, но не заменяет подпись. После полной
перезагрузки Windows отметка kill switch предыдущей сессии снимается (в рамках
текущей загрузки ОС после сбоя службы kill switch и владелец восстанавливаются
автоматически).

**Что смотреть первым при аудите:**

1. `crates/kvt-service/src/pipe.rs`, `access.rs`, `handler.rs`, `manifest.rs` — кто может управлять
   службой и какие команды она принимает.
2. `crates/kvt-service/src/wfp/`, `supervisor/killswitch.rs` — kill switch и DNS
   только через туннель, восстановление после падения службы.
3. `crates/kvt-service/src/dirs.rs`, `win.rs` — права на каталоги и подмена файлов.
4. `crates/kvt-core/src/parser/`, `subscription.rs`, `compile/` — разбор недоверенных
   подписок и сборка конфига ядра (никаких параметров ядра «как есть» из ссылки).
5. `crates/kvt-core/src/redact.rs`, `netlog.rs` — что попадает в журналы.

## Аудиты безопасности

Код регулярно проверяется белым ящиком (static white-box security review от лица
инженера по безопасности) по всем пяти контурам выше, интерфейсу WebView и
сценариям сборки/обновления:

- **2026-11-29 (аудит безопасности по `SECURITY.md`):** проверены IPC/авторизация,
  WFP kill switch и DNS-защита, права каталогов и запуск системных утилит,
  парсеры и сборка конфигов, редактирование журналов и экспорт диагностики.
  Закрыты:
  - обход контроля владельца восстановленного kill switch до первого опроса `Status`
    (инициализация стартового `snapshot` в `pipe.rs` фактическим состоянием);
  - TOCTOU-гонки между `Owner::admit` и `state.lock()` (атомарная фиксация
    `Connecting` и повторная проверка `Owner::allows` под блокировкой, в том
    числе при `ZapretUpdate`);
  - SSRF / пробинг локальной сети в `Request::Ping`, системном DNS-fallback и
    `sitecheck` (единая проверка публичных IPv4/IPv6 и `::ffff:…` до и после
    DoH/DNS-разрешения);
  - утечки имён через mDNS (5353) и LLMNR (5355) мимо WFP `block_dns` и риск
    коллизии `random_guid()` для подслоя WFP;
  - оставшиеся запуски системных утилит Windows без пути `System32` в `kvt.exe`
    (`diagexport.rs`, `diagnostics.rs`, `netinfo.rs`, `zapret/diagnose.rs`);
  - валидация `downloadSettings.address` через `url::Host`/`IpAddr` и отсев
    `127.0.0.0/8`, `169.254.0.0/16`, `::ffff:…`, `*.localhost` в `is_info_entry`.
- **2026-11-21 — 2026-11-23 (предыдущие аудиты):** закрыты замечания по
  `Hello`/версии протокола, абсолютному пути `System32` в службе и установщике,
  восстановлению владельца kill switch, парсеру WireGuard/AmneziaWG, DPAPI,
  отделению `sing-box-awg.exe` только под AWG, маскированию `header_protection_key`
  и обновлению зависимостей (`cookie 0.18.3`).

## Поддерживаемые версии

Исправления выходят для последней версии. Обновиться можно файлом
`KVT-x.y.z-update.exe` со страницы Releases.

---

**English:** please report vulnerabilities privately via
[Security Advisories](https://github.com/kostiashkaaa/KVT-client/security/advisories/new),
not in public issues. Fixes ship in the latest release. The threat model above: the
unprivileged app talks to the SYSTEM service over a local named pipe that only accepts
`kvt.exe` from the service folder (hash-checked against the install manifest), enforces
session/restored-kill-switch ownership both at admission and under the state lock, and
only accepts typed commands; untrusted subscriptions are parsed without privileges and
probing/pinging restricts targets to public IPs before and after DoH/DNS resolution;
WFP blocks out-of-tunnel DNS/DoT/mDNS/LLMNR; system binaries are invoked by full
`System32` paths; cores ship with KVT and are hash-checked; secrets are DPAPI-encrypted
and redacted from logs. Out of scope: a local administrator, malware running as you, a
compromised VPN server. Internal white-box security audits were completed on
2026-11-21, 2026-11-23, and 2026-11-29.
