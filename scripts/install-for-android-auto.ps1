<#
.SYNOPSIS
    Install the phone app so Android Auto lists it in a real car.

.DESCRIPTION
    Android Auto admits an app built on the Car App Library only when Play
    owns it, or when Android recorded Play as its installer and the phone's
    own package installer started the install. `adb install -i
    com.android.vending` is not enough: the shell is recorded as the
    initiator, and Android Auto ignores the name. See docs/ANDROID.md.

    This script copies the APK to the phone's Downloads, opens the phone's
    package installer on it with Play named as the installer, waits for you
    to tap Install or Update on the phone, checks the record Android Auto
    reads, then removes the copy. App data is kept on an update.

.PARAMETER Serial
    The phone's adb serial (`adb devices`). Optional when exactly one device
    is attached.

.PARAMETER Apk
    The APK to install. Defaults to the Preview build.

.EXAMPLE
    scripts/install-for-android-auto.ps1 -Serial adb-55310DLAQ00220-sjQMX1._adb-tls-connect._tcp
    scripts/install-for-android-auto.ps1 -Apk target\WTFault.apk
#>
param(
    [string]$Serial,
    [string]$Apk
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Apk) { $Apk = Join-Path $root 'target\WTFault-Preview.apk' }
if (-not (Test-Path $Apk)) { throw "No APK at $Apk. Build it with scripts/build-android.ps1." }
$package = if ((Split-Path -Leaf $Apk) -match 'Preview') { 'com.wtfault.scanner.preview' } else { 'com.wtfault.scanner' }

if (-not $Serial) {
    $devices = @(adb devices | Select-Object -Skip 1 | Where-Object { $_ -match '\tdevice$' } |
        ForEach-Object { ($_ -split "`t")[0] })
    if ($devices.Count -ne 1) { throw "Pass -Serial: $($devices.Count) devices are attached." }
    $Serial = $devices[0]
}
function Invoke-Phone { adb -s $Serial shell @args }

function Get-InstallRecord {
    Invoke-Phone dumpsys package $package |
        Select-String 'lastUpdateTime=|installerPackageName=|initiatingPackageName=' |
        ForEach-Object { $_.Line.Trim() }
}

$before = Get-InstallRecord | Where-Object { $_ -like 'lastUpdateTime=*' }
$name = 'wtfault-android-auto.apk'
$onPhone = "/sdcard/Download/$name"

Write-Host "Copying $(Split-Path -Leaf $Apk) to the phone..."
adb -s $Serial push $Apk $onPhone | Out-Null
if ($LASTEXITCODE -ne 0) { throw "adb push failed." }

try {
    # The installer reads the APK through the media store, so find its row.
    # The backslashes keep the quotes through the phone's shell.
    $id = $null
    foreach ($attempt in 1..20) {
        $row = Invoke-Phone content query --uri content://media/external/file --projection _id --where "_display_name=\'$name\'"
        if ("$row" -match '_id=(\d+)') { $id = $Matches[1]; break }
        Start-Sleep -Milliseconds 500
    }
    if (-not $id) { throw "The phone's media store never listed $onPhone." }

    Invoke-Phone am start -a android.intent.action.INSTALL_PACKAGE `
        -d "content://media/external/file/$id" -t application/vnd.android.package-archive -f 0x1 `
        --es android.intent.extra.INSTALLER_PACKAGE_NAME com.android.vending `
        --ez android.intent.extra.NOT_UNKNOWN_SOURCE true | Out-Null

    Write-Host "On the phone: tap Install (or Update). Waiting up to 3 minutes..."
    $deadline = (Get-Date).AddMinutes(3)
    do {
        Start-Sleep -Seconds 3
        $record = @(Get-InstallRecord)
        $updated = $record | Where-Object { $_ -like 'lastUpdateTime=*' }
    } while ($updated -eq $before -and (Get-Date) -lt $deadline)
    if ($updated -eq $before) { throw "Nothing was installed. Was the prompt on the phone declined?" }
} finally {
    Invoke-Phone rm -f $onPhone | Out-Null
}

$record | ForEach-Object { Write-Host "  $_" }
if (-not ($record -contains 'installerPackageName=com.android.vending' -and
          $record -contains 'initiatingPackageName=com.google.android.packageinstaller')) {
    throw "Installed, but not with the record Android Auto admits (see above)."
}

# Android Auto caches what it has checked; restarting it makes it look again.
Invoke-Phone am force-stop com.google.android.projection.gearhead | Out-Null
Write-Host "Done. $package is installed the way Android Auto admits it."
