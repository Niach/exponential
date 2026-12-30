# Exponential CLI installer for Windows (#EXP-2808), the counterpart of
# install.sh: served at https://exponential.at/install.ps1
#
#   irm https://exponential.at/install.ps1 | iex
#
# Installs the latest `cli-v*` release for the signed-in user (no
# administrator): exponential.exe, its launcher and the second name `arcd` in
# %LOCALAPPDATA%\Programs\Exponential CLI, checksum-verified and on the
# user's PATH; then signs in and starts the daemon at sign-in.
#
# Environment (as install.sh): EXP_INSTANCE, EXP_INSTALL_TOKEN, EXP_TOKEN,
# EXP_DEVICE_LABEL, EXP_NO_DAEMON=1, EXP_NO_AUTOUPDATE=1, EXP_INSTALL_DIR,
# EXP_ARC=1 (only answer your ARC: no Exponential account).

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'Niach/exponential'
    $target = 'x86_64-pc-windows-msvc'
    $dir = if ($env:EXP_INSTALL_DIR) { $env:EXP_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\Exponential CLI' }
    $bin = Join-Path $dir 'exponential.exe'

    # Windows on ARM runs x64 programs itself.
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'Exponential needs 64-bit Windows.' }

    # Native commands set $LASTEXITCODE and never throw.
    function Invoke-Exponential { & $bin @args; if ($LASTEXITCODE -ne 0) { throw "exponential $($args[0]) failed" } }

    Write-Host 'Looking up the latest CLI release...'
    $downloads = "https://github.com/$repo/releases/download"
    # Our own server names it. api.github.com allows 60 requests an hour per network,
    # too few for an office. GitHub's `releases/latest` is the desktop app's release.
    $version = $null
    try {
        $latest = [string](Invoke-RestMethod 'https://app.exponential.at/api/version' -UseBasicParsing -TimeoutSec 15).cli.latest
        if ($latest -match '\A[0-9]+(\.[0-9]+)+\z') {
            Invoke-WebRequest "$downloads/cli-v$latest/exponential-$target.exe" -Method Head -UseBasicParsing | Out-Null
            $version = $latest
        }
    } catch { }
    if (-not $version) {
        try {
            $releases = Invoke-RestMethod "https://api.github.com/repos/$repo/releases?per_page=100" -UseBasicParsing
        } catch {
            throw 'Could not look up the latest version: asked app.exponential.at and api.github.com, got no usable answer. Nothing was installed. Check your connection and try again later.'
        }
        $release = $releases | Where-Object {
            $_.tag_name -like 'cli-v*' -and -not $_.draft -and ($_.assets.name -contains "exponential-$target.exe")
        } | Sort-Object { [version]($_.tag_name -replace '^cli-v', '') } -Descending | Select-Object -First 1
        if (-not $release) { throw "No release for Windows found on github.com/$repo." }
        $version = $release.tag_name -replace '^cli-v', ''
    }
    Write-Host "Installing exponential $version"

    $tmp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        $base = "$downloads/cli-v$version"
        Invoke-WebRequest "$base/SHA256SUMS.txt" -OutFile "$tmp\SHA256SUMS.txt" -UseBasicParsing
        $files = [ordered]@{ "exponential-$target.exe" = 'exponential.exe'; "exponential-service-$target.exe" = 'exponential-service.exe' }
        foreach ($asset in $files.Keys) {
            Invoke-WebRequest "$base/$asset" -OutFile "$tmp\$asset" -UseBasicParsing
            $line = Get-Content "$tmp\SHA256SUMS.txt" | Where-Object { $_ -match "^([0-9a-fA-F]{64})\s+\*?$([regex]::Escape($asset))$" }
            if (-not $line) { throw "SHA256SUMS.txt does not list $asset." }
            if ((Get-FileHash "$tmp\$asset" -Algorithm SHA256).Hash -ne ($line -split '\s+')[0]) { throw "The checksum of $asset is wrong." }
        }
        New-Item -ItemType Directory $dir -Force | Out-Null
        Get-ChildItem $dir -Filter '*.old-*' | Remove-Item -ErrorAction SilentlyContinue
        foreach ($asset in $files.Keys) {
            $to = Join-Path $dir $files[$asset]
            # A running program can be renamed, not overwritten.
            if (Test-Path $to) { Move-Item $to "$to.old-$([Guid]::NewGuid().ToString('N').Substring(0, 8))" }
            Move-Item "$tmp\$asset" $to
        }
    } finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
    Set-Content (Join-Path $dir 'arcd.cmd') "@`"%~dp0exponential.exe`" __arcd %*" -Encoding ASCII
    Write-Host "Installed $bin"

    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($path -split ';') -notcontains $dir) {
        [Environment]::SetEnvironmentVariable('Path', (@($path, $dir) | Where-Object { $_ }) -join ';', 'User')
    }
    if (($env:Path -split ';') -notcontains $dir) { $env:Path = "$env:Path;$dir" }

    $auto = if ($env:EXP_NO_AUTOUPDATE -eq '1') { 'off' } else { 'on' }
    & $bin update --auto $auto | Out-Null
    if ($LASTEXITCODE -ne 0) { Write-Warning "Auto-update is not set. Later: exponential update --auto $auto" }

    if ($env:EXP_ARC -eq '1') {
        if (-not ((& $bin backends list 2>$null) -match '\sarc\s')) { Invoke-Exponential arc pair }
        if ($env:EXP_NO_DAEMON -ne '1') { Invoke-Exponential arc install }
        & $bin arc doctor
        return
    }

    $instance = if ($env:EXP_INSTANCE) { $env:EXP_INSTANCE.TrimEnd('/') } else { 'https://app.exponential.at' }
    if ($instance -notmatch '^https?://') { $instance = "https://$instance" }
    $tokens = $env:EXP_INSTALL_TOKEN -or $env:EXP_TOKEN
    if ($tokens -or -not ((& $bin whoami 2>$null) | Where-Object { $_.EndsWith(" on $instance") })) { Invoke-Exponential login }

    if ($env:EXP_NO_DAEMON -ne '1') {
        if ($env:EXP_DEVICE_LABEL) { Invoke-Exponential daemon install --label $env:EXP_DEVICE_LABEL } else { Invoke-Exponential daemon install }
    }
    Write-Host ''
    Write-Host "Exponential CLI $version is set up."
    & $bin doctor
}
