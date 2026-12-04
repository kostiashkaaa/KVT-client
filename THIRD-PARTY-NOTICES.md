# Сторонние компоненты KVT

KVT распространяется по лицензии GNU GPL версии 3 (файл `LICENSE`). Вместе с ним
поставляются программы и данные других авторов — каждая под своей лицензией. Их тексты
лежат в папке `licenses` рядом с `kvt.exe`; исходники — по ссылкам ниже.

| Компонент | Что делает в KVT | Лицензия | Исходники |
|---|---|---|---|
| Xray-core | VPN-ядро (VLESS, Reality, XHTTP и др.) | MPL-2.0 | https://github.com/XTLS/Xray-core |
| sing-box | VPN-ядро (Hysteria2, TUIC и др.) | GPL-3.0-or-later | https://github.com/SagerNet/sing-box |
| sing-box-lx (Leadaxe) | Ядро для серверов AmneziaWG (`sing-box-awg.exe`, версия `1.14.4-lx.35`): sing-box 1.14.4 с поддержкой AmneziaWG и его собственными библиотеками; запускается только для таких серверов. Исходники сборки — тег `v1.14.4-lx.35` | GPL-3.0-or-later (к лицензии sing-box добавлено условие об имени: производные работы не вправе использовать имя и подразумевать связь без согласия) | https://github.com/Leadaxe/sing-box-lx |
| Wintun | Драйвер виртуального адаптера (TUN) | Prebuilt Binaries License (WireGuard LLC) — только готовые подписанные файлы, без изменений | https://www.wintun.net |
| zapret2 (winws2, zapret-lib.lua, zapret-antidpi.lua) | Обход DPI (версия 1.0.7); текст — `zapret2-LICENSE.txt` в папке `licenses` | MIT | https://github.com/bol-van/zapret2 |
| zapret-discord-youtube (Flowseal) | Стратегии, списки и скрипты Lua для winws2 | MIT | https://github.com/Flowseal/zapret-discord-youtube |
| WinDivert | Драйвер перехвата пакетов для winws2 (версия 2.2) | LGPL-3.0 (или GPL-2.0 — на выбор); текст — `WinDivert-LICENSE.txt` в папке `licenses` | https://github.com/basil00/WinDivert |
| Cygwin (cygwin1.dll) | Библиотека, нужная winws2 (версия 3.4.10) | LGPL-3.0 или новее с исключением о линковке; тексты — `Cygwin-CYGWIN_LICENSE.txt`, `Cygwin-COPYING.LIB.txt` и `Cygwin-COPYING.txt` в папке `licenses` | https://cygwin.com |
| tg-ws-proxy-rs (valnesfjord) | Прокси для Telegram Desktop в режимах «Zapret» и «Гибрид»; порт программы tg-ws-proxy (Flowseal, MIT) | MIT | https://github.com/valnesfjord/tg-ws-proxy-rs |
| flag-icons | Флаги стран в списке серверов | MIT | https://github.com/lipis/flag-icons |
| Press Start 2P (The Press Start 2P Project Authors; пакет @fontsource/press-start-2p) | Пиксельный шрифт темы «Блоки», вшит в `kvt.exe`: только латиница и кириллица, без изменений | SIL OFL 1.1; текст — `PressStart2P-OFL.txt` в папке `licenses` | https://github.com/google/fonts/tree/main/ofl/pressstart2p |
| DB-IP Country Lite | Страна сервера по IP-адресу, если в названии нет флага; база вшита в `kvt.exe` (`presets/dbip-country.bin`, источник и SHA-256 — `presets/dbip-country.txt`) | CC BY 4.0, https://creativecommons.org/licenses/by/4.0/ ; изменения: перепакована в компактный формат; IP Geolocation by DB-IP | https://db-ip.com |
| rqrr (по мотивам quirc) | Чтение QR-кода с картинки при добавлении подписки | (MIT или Apache-2.0) и ISC | https://github.com/WanzenBug/rqrr |
| Tauri | Окно приложения и трей | MIT / Apache-2.0 | https://github.com/tauri-apps/tauri |
| Svelte | Интерфейс | MIT | https://github.com/sveltejs/svelte |
| Списки itdoginfo (podkop) | Маршрутизация: что открывать через VPN | по условиям репозитория | https://github.com/itdoginfo/allow-domains |
| Списки runetfreedom | Маршрутизация: полный реестр блокировок | по условиям репозитория | https://github.com/runetfreedom/russia-v2ray-rules-dat |

Ядра, Wintun, zapret и прокси для Telegram KVT берёт из релизов авторов по
зафиксированным SHA-256 (`scripts/fetch-cores.ps1`, `scripts/fetch-zapret.ps1`,
`scripts/fetch-tgproxy.ps1`) и не изменяет; более новую версию прокси для Telegram
пользователь может поставить из окна — тоже из релизов автора, без изменений; ядро для AmneziaWG — готовая сборка
форка sing-box-lx, а не релиз самого sing-box. Списки
маршрутизации служба загружает сама и в установщик они не входят.

Библиотеки Rust и JavaScript, из которых собраны `kvt.exe` и `kvt-service.exe`, —
под MIT, Apache-2.0, BSD, ISC, Zlib, Unicode-3.0 и MPL-2.0; полный список с версиями —
в `Cargo.lock` и `app/package-lock.json` исходников.
