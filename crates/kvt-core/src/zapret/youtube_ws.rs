//! YouTube WS — отдельный профиль Flowseal 2.x для загрузки видео (googlevideo): сервер
//! получает маленькое окно TCP (`wssize`) и шлёт видео мелкими пакетами, которые DPI не
//! режет. Видео грузится надёжнее, но медленнее — тем медленнее, чем дальше узел GGC.
//!
//! У Flowseal режим задаёт `service.bat` и подставляет в стратегии через
//! `%YoutubeWSOptions%` (общие параметры) и `%YoutubeWSProfile%` (профиль перед
//! остальными). `service.bat` KVT не запускает, поэтому тексты режимов — здесь, из
//! `service.bat` Flowseal 2.0.0, с каталогом Lua через `%LUA%`. Тест прогоняет их через
//! тот же белый список, что и стратегии.

use serde::{Deserialize, Serialize};

/// Маркеры в `.bat` Flowseal, на место которых встают параметры режима.
pub(super) const OPTIONS_MARKER: &str = "%YoutubeWSOptions%";
pub(super) const PROFILE_MARKER: &str = "%YoutubeWSProfile%";

/// Режим YouTube WS. По умолчанию — `ws-disorder`, как у Flowseal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum YoutubeWs {
    /// Профиля нет, видео идёт по общим правилам стратегии.
    Off,
    /// `ws-fake`: фейк перед ClientHello и разбиение на две части.
    Fake,
    /// `ws-disorder`: ClientHello частями в обратном порядке.
    #[default]
    Disorder,
    /// `ws-disorder2`: то же, но больше частей.
    Disorder2,
}

impl YoutubeWs {
    /// Действия над ClientHello googlevideo и необязательные общие параметры режима.
    fn mode(self) -> Option<(&'static [&'static str], &'static [&'static str])> {
        match self {
            YoutubeWs::Off => None,
            YoutubeWs::Fake => Some((
                &[
                    "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5",
                    "--lua-desync=multidisorder:pos=1,midsld:ip_id=zero",
                ],
                &["--blob=gz:0x00000000"],
            )),
            YoutubeWs::Disorder => Some((
                &["--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero"],
                &[],
            )),
            YoutubeWs::Disorder2 => Some((
                &["--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero"],
                &[],
            )),
        }
    }

    /// Общие параметры (`%YoutubeWSOptions%`): пустые ACK для `wssize`, кэш имён по IP
    /// и скрипты Lua режима.
    pub(super) fn options(self) -> Vec<String> {
        let Some((_, extra)) = self.mode() else {
            return Vec::new();
        };
        [
            "--wf-tcp-empty=1",
            "--ipcache-hostname=1",
            "--lua-init=@%LUA%wssize-compensate.lua",
            "--lua-init=@%LUA%wssize-retry.lua",
        ]
        .iter()
        .chain(extra)
        .map(|s| (*s).to_owned())
        .collect()
    }

    /// Профиль (`%YoutubeWSProfile%`) вместе с завершающим `--new`.
    pub(super) fn profile(self) -> Vec<String> {
        let Some((actions, _)) = self.mode() else {
            return Vec::new();
        };
        [
            "--name=GooglevideoWS",
            "--filter-tcp=443",
            "--hostlist-domains=googlevideo.com",
            "--payload=all",
            "--in-range=-s1",
            "--lua-desync=wssize_first_retry",
            "--lua-desync=wssize_compensate",
            "--in-range=x",
            "--lua-desync=wssize:wsize=1:scale=1",
            "--payload=tls_client_hello",
        ]
        .iter()
        .chain(actions)
        .chain(&["--new"])
        .map(|s| (*s).to_owned())
        .collect()
    }
}
