# Скачивает ядра (Xray, sing-box, sing-box для AmneziaWG) и Wintun для разработки.
# Списки маршрутизации скачивает служба: kvt-service update-rules --dir <каталог>.
# Версии и SHA-256 зафиксированы: при несовпадении хэша скрипт останавливается.
#
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-cores.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\fetch-cores.ps1 -Dest target\release\cores

param(
    [string]$Dest = (Join-Path $PSScriptRoot '..\target\debug\cores')
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$packages = @(
    @{
        # v26.10.29 отозван авторами: в v26.10.31 по умолчанию выключен MPTCP.
        Name     = 'Xray v26.10.31'
        Id       = 'xray'
        Version  = '26.10.31'
        Url      = 'https://github.com/XTLS/Xray-core/releases/download/v26.10.31/Xray-windows-64.zip'
        Sha256   = '2e04a9995a6f2ad1b28c0bb25c708ecb2695e43a1c9c7889c4b6ac2b48cf7a6a'
        Files    = @{ 'xray.exe' = 'xray.exe' }
        Licenses = @{ 'LICENSE' = 'Xray-LICENSE.txt' }
    },
    @{
        Name     = 'sing-box 1.14.4'
        Id       = 'sing-box'
        Version  = '1.14.4'
        Url      = 'https://github.com/SagerNet/sing-box/releases/download/v1.14.4/sing-box-1.14.4-windows-amd64.zip'
        Sha256   = '99185d75d314a07dbba4a130c8ad986cbeb629a07927975636b341ca61f991df'
        Files    = @{ 'sing-box-1.14.4-windows-amd64\sing-box.exe' = 'sing-box.exe' }
        Licenses = @{ 'sing-box-1.14.4-windows-amd64\LICENSE' = 'sing-box-LICENSE.txt' }
    },
    @{
        # Форк Leadaxe/sing-box-lx (тот же sing-box 1.14.4 + AmneziaWG): запускается только для
        # серверов AmneziaWG, у остальных — официальный sing-box выше (в форке подменены sing-tun,
        # gvisor и utls). Один сопровождающий — следим за выпусками и обновляем вручную.
        # libcronet.dll из архива не берём: он нужен только naive-выходу, которого у нас нет.
        Name     = 'sing-box-lx 1.14.4-lx.35 (AmneziaWG)'
        Id       = 'sing-box-awg'
        Version  = '1.14.4-lx.35'
        Url      = 'https://github.com/Leadaxe/sing-box-lx/releases/download/v1.14.4-lx.35/sing-box-1.14.4-lx.35-windows-amd64.zip'
        Sha256   = '3645e69677f69a69358860bb971dacece75758258f53ad8bdff659e0413f92d7'
        Files    = @{ 'sing-box-1.14.4-lx.35-windows-amd64\sing-box.exe' = 'sing-box-awg.exe' }
        Licenses = @{ 'sing-box-1.14.4-lx.35-windows-amd64\LICENSE' = 'sing-box-lx-LICENSE.txt' }
    }
)

# Wintun нужен Xray для TUN на Windows.
$wintun = @{
    Version = '0.14.1'
    Url    = 'https://www.wintun.net/builds/wintun-0.14.1.zip'
    Sha256 = '07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51'
}

# Каждый архив — в своём пустом временном каталоге, отдельно от скриптов.
$work = Join-Path ([IO.Path]::GetTempPath()) ("kvt-fetch-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $work | Out-Null
New-Item -ItemType Directory -Force $Dest | Out-Null
# Тексты лицензий ядер — в установщик (папка licenses рядом с kvt.exe).
$licenses = Join-Path $Dest 'licenses'
New-Item -ItemType Directory -Force $licenses | Out-Null
# Версии для «О программе» (cores\versions.json).
$versions = [ordered]@{}
# Манифест закреплённых версий для вкладки «Компоненты» (presets/components.json):
# по нему KVT проверяет целостность файлов и восстанавливает отсутствующие.
$manifestComponents = @()

function Get-Verified([string]$Url, [string]$Expected, [string]$OutFile) {
    Invoke-WebRequest -Uri $Url -OutFile $OutFile -UseBasicParsing -TimeoutSec 120
    $actual = (Get-FileHash -Algorithm SHA256 $OutFile).Hash.ToLowerInvariant()
    if ($actual -ne $Expected.ToLowerInvariant()) {
        throw "SHA-256 не совпал для $Url`n  ожидался: $Expected`n  получен:  $actual"
    }
}

# Подлинный wintun.dll: действительная подпись WireGuard LLC и 64-битный PE (AMD64).
function Test-WintunDll([string]$Path) {
    $sig = Get-AuthenticodeSignature $Path
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch '^CN=WireGuard LLC,') {
        return $false
    }
    $bytes = [IO.File]::ReadAllBytes($Path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3C)
    return [BitConverter]::ToUInt16($bytes, $pe + 4) -eq 0x8664
}

try {
    foreach ($p in $packages) {
        Write-Host "-> $($p.Name)"
        $dir = Join-Path $work ([guid]::NewGuid())
        New-Item -ItemType Directory $dir | Out-Null
        $zip = Join-Path $dir 'package.zip'
        Get-Verified $p.Url $p.Sha256 $zip
        $unpacked = Join-Path $dir 'unpacked'
        Expand-Archive -Path $zip -DestinationPath $unpacked
        $files = @()
        foreach ($entry in $p.Files.GetEnumerator()) {
            $out = Join-Path $Dest $entry.Value
            Copy-Item -Force (Join-Path $unpacked $entry.Key) $out
            $files += @{ src = $entry.Key; dest = $entry.Value; sha256 = (Get-FileHash -Algorithm SHA256 $out).Hash.ToLowerInvariant() }
        }
        foreach ($entry in $p.Licenses.GetEnumerator()) {
            $out = Join-Path $licenses $entry.Value
            Copy-Item -Force (Join-Path $unpacked $entry.Key) $out
            $files += @{ src = $entry.Key; dest = "licenses/$($entry.Value)"; sha256 = (Get-FileHash -Algorithm SHA256 $out).Hash.ToLowerInvariant() }
        }
        $manifestComponents += @{
            id       = $p.Id
            version  = $p.Version
            zipUrl   = $p.Url
            zipSha256 = $p.Sha256.ToLowerInvariant()
            files    = $files
        }
        $versions[$p.Id] = $p.Version
    }

    Write-Host '-> Wintun 0.14.1'
    $wintunOut = Join-Path $Dest 'wintun.dll'
    try {
        $dir = Join-Path $work 'wintun'
        New-Item -ItemType Directory $dir | Out-Null
        Get-Verified $wintun.Url $wintun.Sha256 (Join-Path $dir 'wintun.zip')
        Expand-Archive -Path (Join-Path $dir 'wintun.zip') -DestinationPath (Join-Path $dir 'unpacked')
        Copy-Item -Force (Join-Path $dir 'unpacked\wintun\bin\amd64\wintun.dll') $wintunOut
        Copy-Item -Force (Join-Path $dir 'unpacked\wintun\LICENSE.txt') (Join-Path $licenses 'Wintun-LICENSE.txt')
    }
    catch {
        # wintun.net из России часто «замерзает» после первых ~16 КБ.
        Write-Warning "wintun.net недоступен: $($_.Exception.Message)"
        Write-Warning 'Ищу уже установленную копию с подписью WireGuard LLC...'
        $found = @($env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:LOCALAPPDATA) |
            Where-Object { $_ -and (Test-Path $_) } |
            ForEach-Object { Get-ChildItem -Path $_ -Filter wintun.dll -Recurse -Depth 4 -ErrorAction SilentlyContinue } |
            Where-Object { Test-WintunDll $_.FullName } |
            Select-Object -First 1
        if (-not $found) {
            throw "Не удалось получить wintun.dll. Скачайте $($wintun.Url) через VPN и положите bin\amd64\wintun.dll в $Dest"
        }
        Write-Host "   взят $($found.FullName)"
        Copy-Item -Force $found.FullName $wintunOut
    }
    if (-not (Test-WintunDll $wintunOut)) { throw 'wintun.dll не прошёл проверку подписи' }
    $versions['wintun'] = $wintun.Version
    # В манифест — хэш файла, который реально лёг в $Dest (при недоступности wintun.net
    # файл берётся уже установленной подписанной копии).
    $manifestComponents += @{
        id        = 'wintun'
        version   = $wintun.Version
        zipUrl    = $wintun.Url
        zipSha256 = $wintun.Sha256.ToLowerInvariant()
        files     = @(
            @{ src = 'wintun/bin/amd64/wintun.dll'; dest = 'wintun.dll'; sha256 = (Get-FileHash -Algorithm SHA256 $wintunOut).Hash.ToLowerInvariant() },
            @{ src = 'wintun/LICENSE.txt'; dest = 'licenses/Wintun-LICENSE.txt'; sha256 = (Get-FileHash -Algorithm SHA256 (Join-Path $licenses 'Wintun-LICENSE.txt')).Hash.ToLowerInvariant() }
        )
    }
    # Без BOM: Set-Content -Encoding UTF8 в PowerShell 5.1 его добавляет, а JSON-разбор KVT — нет.
    [IO.File]::WriteAllText((Join-Path $Dest 'versions.json'), ($versions | ConvertTo-Json), (New-Object Text.UTF8Encoding $false))

    # Манифест компонентов — в репозиторий (вшивается в kvt-service при сборке).
    $manifest = [ordered]@{
        _comment   = 'Закреплённые версии ядер и Wintun для вкладки «Компоненты»: сверка целостности и восстановление без переустановки KVT (только до этих версий, свежих KVT не ставит). Пишет scripts/fetch-cores.ps1 при смене версий; тест kvt-core сверяет манифест с файлами в target\debug\cores. src — путь в архиве, dest — относительно каталога cores.'
        components = $manifestComponents
    }
    [IO.File]::WriteAllText((Join-Path $PSScriptRoot '..\presets\components.json'), ($manifest | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding $false))
    Write-Host 'Манифест компонентов обновлён: presets\components.json'

    Write-Host "Готово: $((Resolve-Path $Dest).Path)"
    Write-Host "Списки для тестов: cargo run -p kvt-service -- update-rules --dir target\debug\cores\rules"
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
