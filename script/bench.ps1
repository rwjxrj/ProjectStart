param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\projectstart.exe'),
    [int]$Runs = 10
)

$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
$src = Join-Path $PSScriptRoot '..\src'
$files = Get-ChildItem $src -Recurse -Filter *.rs
$lines = ($files | ForEach-Object { (Get-Content $_.FullName).Count } | Measure-Object -Sum).Sum
$item = Get-Item $Exe
"exe  : $Exe ($($item.Length) bytes, $($item.LastWriteTime.ToString('s')))"
"src  : $($files.Count) files, $lines lines"

function Measure-Cli([string]$label, [string[]]$cliArgs) {
    $times = for ($i = 1; $i -le $Runs; $i++) {
        $sw = [Diagnostics.Stopwatch]::StartNew()
        & $Exe @cliArgs *> $null
        $sw.Stop()
        if ($LASTEXITCODE -ne 0) { throw "$label 退出码 $LASTEXITCODE" }
        $sw.Elapsed.TotalMilliseconds
    }
    $m = $times | Measure-Object -Average -Minimum -Maximum
    "{0,-7}: avg={1:N2}ms min={2:N2}ms max={3:N2}ms (n={4})" -f $label, $m.Average, $m.Minimum, $m.Maximum, $Runs
}

Measure-Cli 'version' @('--version')
Measure-Cli 'status' @('status')
