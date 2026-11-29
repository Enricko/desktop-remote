# Menyusun isi GitHub Release: "Apa yang baru" dari CHANGELOG.md + panduan ID/EN.
# Pemakaian: ./release-notes.ps1 -Tag v0.3.1 -Out release_body.md
param(
    [Parameter(Mandatory = $true)][string]$Tag,
    [string]$Out = "release_body.md"
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "../..")
$lines = Get-Content (Join-Path $root "CHANGELOG.md") -Encoding UTF8

# Ambil bagian "## <tag>" sampai "## " berikutnya
$section = New-Object System.Collections.Generic.List[string]
$inside = $false
foreach ($l in $lines) {
    if ($l -match '^## ') {
        if ($inside) { break }
        $inside = ($l.Trim() -eq "## $Tag")
        continue
    }
    if ($inside) { $section.Add($l) }
}
if ($section.Count -eq 0) {
    throw "CHANGELOG.md tidak punya bagian '## $Tag'. Tambahkan catatan perubahan sebelum merilis."
}

$changes = ($section -join "`n").Trim()
# Bendera emoji dibuat dari kode Unicode agar skrip tetap ASCII (aman di PowerShell 5.1 & 7)
$flagId = [char]::ConvertFromUtf32(0x1F1EE) + [char]::ConvertFromUtf32(0x1F1E9)
$flagEn = [char]::ConvertFromUtf32(0x1F1EC) + [char]::ConvertFromUtf32(0x1F1E7)
$changes = $changes -replace '(?m)^### Indonesia\s*$', "### $flagId Apa yang baru" -replace '(?m)^### English\s*$', "### $flagEn What's new"
$guide = Get-Content (Join-Path $root ".github/RELEASE_GUIDE.md") -Raw -Encoding UTF8

$body = "$changes`n`n$guide"
$utf8 = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText((Join-Path (Get-Location) $Out), $body, $utf8)
Write-Host "Catatan rilis $Tag ditulis ke $Out"
