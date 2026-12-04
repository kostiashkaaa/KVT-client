# Скачивает комплект zapret (Flowseal/zapret-discord-youtube) для разработки.
# Версия и SHA-256 зафиксированы: при несовпадении хэша скрипт останавливается.
# .bat-файлы кладутся как данные: KVT их не запускает, а берёт из них аргументы winws2.
# Скрипты lua\ — код (winws2 выполняет их от SYSTEM), их хэши сверяются, как у программ.
#
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-zapret.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-zapret.ps1 -Dest target\release\zapret

param(
    [string]$Dest = (Join-Path $PSScriptRoot '..\target\debug\zapret')
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$version = '2.0.0'
$archive = @{
    Url    = "https://github.com/Flowseal/zapret-discord-youtube/releases/download/$version/zapret-discord-youtube-$version.zip"
    Sha256 = 'd684dd566ff286a4c4fc5615e06455058859f01e98142e2853468a9509ac3d70'
}
# В архиве нет файла лицензии — берём его из репозитория по тегу релиза.
$license = @{
    Url    = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/$version/LICENSE.txt"
    Sha256 = 'fe3983a1e91206ad1a530bcfae01fad207020cb61882edd62c1e3cb5f8d5d430'
}
# Тексты лицензий библиотек из комплекта, по тегам, а не по ветке: zapret2 v1.0.7
# (winws2.exe и zapret-*.lua; MIT), WinDivert 2.2.2 (драйвер 2.2 из комплекта, dll —
# пересборка zapret2; LGPL-3.0 или GPL-2.0) и Cygwin 3.4.10, как cygwin1.dll (LGPL-3.0+
# с исключением о линковке). Кладутся в licenses\, build-release.ps1 переносит их в папку
# лицензий установщика.
$dependencyLicenses = @(
    @{
        Name   = 'zapret2-LICENSE.txt'
        Url    = 'https://raw.githubusercontent.com/bol-van/zapret2/v1.0.7/docs/LICENSE.txt'
        Sha256 = 'd089978dd77d53cb6aa5dff51cfdbff617e52dd44af1ac44a6df02c6644f17d5'
    },
    @{
        Name   = 'WinDivert-LICENSE.txt'
        Url    = 'https://raw.githubusercontent.com/basil00/WinDivert/v2.2.2/LICENSE'
        Sha256 = '14a0cb5214d536e4fdae6aa3f5696f981eeda106cd026e9794bba489ee79d628'
    },
    @{
        Name   = 'Cygwin-CYGWIN_LICENSE.txt'
        Url    = 'https://raw.githubusercontent.com/cygwin/cygwin/cygwin-3.4.10/winsup/CYGWIN_LICENSE'
        Sha256 = '794433752103cf4bbb4a84a1bdb8fbc150abb1762704bb35fecc9f7f820be984'
    },
    @{
        Name   = 'Cygwin-COPYING.LIB.txt'
        Url    = 'https://raw.githubusercontent.com/cygwin/cygwin/cygwin-3.4.10/winsup/COPYING.LIB'
        Sha256 = 'da7eabb7bafdf7d3ae5e9f223aa5bdc1eece45ac569dc21b3b037520b4464768'
    },
    @{
        Name   = 'Cygwin-COPYING.txt'
        Url    = 'https://raw.githubusercontent.com/cygwin/cygwin/cygwin-3.4.10/winsup/COPYING'
        Sha256 = '8ceb4b9ee5adedde47b31e975c1d90c73ad27b6b165a1dcd80c7c545eb65b903'
    }
)
# Те же хэши проверяет служба перед запуском (kvt_core::zapret::BINARY_HASHES).
$binaries = @{
    'winws2.exe'      = '9f25492575ff7c3f9e0d6211daac85704c309a0ca695423f0276d9ebde3156aa'
    'WinDivert.dll'   = '16abd6a029e65557c6a309bea7b13bf81fff4e193567582e1cddbf6719f323e0'
    'WinDivert64.sys' = '8da085332782708d8767bcace5327a6ec7283c17cfb85e40b03cd2323a90ddc2'
    'cygwin1.dll'     = '103104a52e5293ce418944725df19e2bf81ad9269b9a120d71d39028e821499b'
}
# И скриптов Lua (kvt_core::zapret::LUA_HASHES).
$scripts = @{
    'zapret-lib.lua'        = '030c92f6b42d98348c4f7d2ffa1a27af6743baa0bb38fa45cc0a08d6b02ea150'
    'zapret-antidpi.lua'    = 'e4e07321921e8f28d2e93844d51674eddff19901d04f8f659ae06d589edd7ce7'
    'blobs.lua'             = '7442f8f32d4d72ef6b24b754f02c9dbba2e40b0c609865350178a21ac984b18e'
    'quic-upgrade.lua'      = '3442b4a6a2cf17231750ea679a46f3f555a664f53b8fbf7d1b4cfb9b6d23c6b1'
    'wssize-compensate.lua' = 'c35f447284eca0c3f17ac8520e004ef88230a74be3863e5dd6ece2d9a8e7b02a'
    'wssize-retry.lua'      = 'e4b9c19ce54f1ff5a6e8cd775147fc6e43d8bfeb6f1865210ee67a264a67608e'
}

function Get-Verified([string]$Url, [string]$Expected, [string]$OutFile) {
    Invoke-WebRequest -Uri $Url -OutFile $OutFile -UseBasicParsing -TimeoutSec 120
    $actual = (Get-FileHash -Algorithm SHA256 $OutFile).Hash.ToLowerInvariant()
    if ($actual -ne $Expected.ToLowerInvariant()) {
        throw "SHA-256 не совпал для $Url`n  ожидался: $Expected`n  получен:  $actual"
    }
}

# Архив — в своём пустом временном каталоге, отдельно от скриптов.
$work = Join-Path ([IO.Path]::GetTempPath()) ("kvt-zapret-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $work | Out-Null

try {
    Write-Host "zapret-discord-youtube $version"
    $zip = Join-Path $work 'zapret.zip'
    Get-Verified $archive.Url $archive.Sha256 $zip
    $unpacked = Join-Path $work 'x'
    Expand-Archive -Path $zip -DestinationPath $unpacked -Force
    $root = Join-Path $unpacked "zapret-discord-youtube-$version"

    # Каталоги — заново: от прежней линии не должно остаться winws.exe и старых стратегий.
    foreach ($sub in 'bin', 'lists', 'lua', 'strategies') {
        $dir = Join-Path $Dest $sub
        if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
        New-Item -ItemType Directory -Force $dir | Out-Null
    }
    Copy-Item (Join-Path $root 'bin\*') (Join-Path $Dest 'bin') -Force
    Copy-Item (Join-Path $root 'lists\*') (Join-Path $Dest 'lists') -Force
    Copy-Item (Join-Path $root 'lua\*.lua') (Join-Path $Dest 'lua') -Force
    Get-ChildItem $root -Filter 'general*.bat' | Copy-Item -Destination (Join-Path $Dest 'strategies') -Force

    foreach ($name in $binaries.Keys) {
        $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $Dest "bin\$name")).Hash.ToLowerInvariant()
        if ($actual -ne $binaries[$name]) {
            throw "SHA-256 не совпал для $name"
        }
    }
    foreach ($name in $scripts.Keys) {
        $actual = (Get-FileHash -Algorithm SHA256 (Join-Path $Dest "lua\$name")).Hash.ToLowerInvariant()
        if ($actual -ne $scripts[$name]) {
            throw "SHA-256 не совпал для $name"
        }
    }

    Get-Verified $license.Url $license.Sha256 (Join-Path $Dest 'LICENSE.txt')
    $licensesDir = Join-Path $Dest 'licenses'
    New-Item -ItemType Directory -Force $licensesDir | Out-Null
    foreach ($l in $dependencyLicenses) {
        Get-Verified $l.Url $l.Sha256 (Join-Path $licensesDir $l.Name)
    }
    Set-Content -Path (Join-Path $Dest 'VERSION') -Value $version -Encoding ASCII
    $count = (Get-ChildItem (Join-Path $Dest 'strategies') -Filter '*.bat').Count
    Write-Host "  готово: $count стратегий -> $Dest"
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
