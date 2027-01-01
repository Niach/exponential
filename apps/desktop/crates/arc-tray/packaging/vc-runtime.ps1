# Microsoft's Visual C++ runtime for ARC-Setup.exe: the four files the speech
# libraries need, which a new Windows doesn't have (arc.nsi puts them beside
# exponential.exe). All four x64 and of one version, the newest on this
# machine; it stops unless each is there and signed by Microsoft.
#   vc-runtime.ps1 <dir they are copied to>
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$found = & $vswhere -products '*' -property installationPath |
  ForEach-Object { Get-ChildItem -Directory "$_\VC\Redist\MSVC" -ErrorAction SilentlyContinue } |
  # Beside the versions lies "v143", with the installers.
  Where-Object Name -match '^\d+(\.\d+)+$' |
  Sort-Object { [version]$_.Name } -Descending
if (-not $found) { throw 'no redistributable files of Visual Studio on this machine' }
$from = $found[0].FullName
Write-Host "Visual C++ runtime $($found[0].Name)"
$files = [ordered]@{ 'msvcp140.dll' = 'CRT'; 'vcruntime140.dll' = 'CRT'; 'vcruntime140_1.dll' = 'CRT'; 'vcomp140.dll' = 'OpenMP' }
foreach ($name in $files.Keys) {
  $file = @(Get-Item "$from\x64\Microsoft.VC*.$($files[$name])\$name" -ErrorAction SilentlyContinue)
  if ($file.Count -ne 1) { throw "${name}: $($file.Count) in $from\x64" }
  # The copy is what gets packed, so the copy is what is checked.
  $copy = Join-Path $Out $name
  Copy-Item $file[0].FullName $copy
  $signed = Get-AuthenticodeSignature $copy
  # One field per line.
  $fields = if ($signed.SignerCertificate) { $signed.SignerCertificate.SubjectName.Format($true) -split '\r?\n' }
  if ($signed.Status -ne 'Valid' -or $fields -cnotcontains 'O=Microsoft Corporation') {
    throw "$name is not signed by Microsoft: $($signed.Status) $($signed.SignerCertificate.Subject)"
  }
  $bytes = [IO.File]::ReadAllBytes((Resolve-Path $copy))
  if ([BitConverter]::ToUInt16($bytes, [BitConverter]::ToInt32($bytes, 0x3c) + 4) -ne 0x8664) { throw "$name is not x64" }
  Write-Host "$name $($file[0].VersionInfo.FileVersion), signed by Microsoft"
}
