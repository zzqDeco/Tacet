param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$BinaryPath,
    [Parameter(Mandatory = $true)][string]$OutDir
)

$ErrorActionPreference = "Stop"

$RootDir = Resolve-Path (Join-Path $PSScriptRoot "..")
$StageName = "Tacet-$Version-windows-x86_64"
$TempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("tacet-win-pkg-" + [System.Guid]::NewGuid().ToString("N"))
$StageDir = Join-Path $TempRoot $StageName

try {
    New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

    $TargetExe = Join-Path $StageDir "tacet.exe"
    Copy-Item -LiteralPath $BinaryPath -Destination $TargetExe

    # Optional Authenticode signing when WINDOWS_PFX_PATH and WINDOWS_PFX_PASSWORD are configured
    if ($env:WINDOWS_PFX_PATH -and $env:WINDOWS_PFX_PASSWORD) {
        $SignTool = Get-Command signtool.exe -ErrorAction SilentlyContinue
        if (-not $SignTool) {
            throw "WINDOWS_PFX_PATH is set but signtool.exe was not found on PATH."
        }
        Write-Host "Signing $TargetExe with Authenticode certificate..."
        & $SignTool.Source sign /f $env:WINDOWS_PFX_PATH /p $env:WINDOWS_PFX_PASSWORD `
            /fd SHA256 /tr "http://timestamp.digicert.com" /td SHA256 $TargetExe
        if ($LASTEXITCODE -ne 0) {
            throw "signtool.exe failed with exit code $LASTEXITCODE"
        }
    }

    Copy-Item -LiteralPath (Join-Path $RootDir "README.md") -Destination $StageDir
    Copy-Item -LiteralPath (Join-Path $RootDir "LICENSE") -Destination $StageDir
    Copy-Item -LiteralPath (Join-Path $RootDir "assets\fonts\OFL-Bravura.txt") -Destination $StageDir
    Copy-Item -LiteralPath (Join-Path $RootDir "assets\fonts\OFL-Petaluma.txt") -Destination $StageDir

    $ZipName = "$StageName.zip"
    $ZipPath = Join-Path (Resolve-Path $OutDir) $ZipName
    if (Test-Path $ZipPath) {
        Remove-Item -LiteralPath $ZipPath -Force
    }
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath

    $Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $ZipPath).Hash.ToLowerInvariant()
    Set-Content -LiteralPath (Join-Path $OutDir "SHA256SUMS-windows.txt") -Value "$Hash  $ZipName" -Encoding Ascii
    Write-Host "Packaged $ZipPath"
}
finally {
    if (Test-Path $TempRoot) {
        Remove-Item -LiteralPath $TempRoot -Recurse -Force
    }
}
