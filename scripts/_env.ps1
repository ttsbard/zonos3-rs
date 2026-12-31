#requires -Version 5.1
<#
.SYNOPSIS
    Shared environment helpers for zonos3-rs scripts. Dot-source this file.

.DESCRIPTION
    New-SanitizedEnv returns an ordered, case-insensitively deduplicated copy
    of the process environment without the broken GIT_CONFIG_* overrides.
    Import-MSVCEnv overlays the VS x64 developer environment onto it.
    Get-RustupToolchainPath finds the stable x86_64-pc-windows-msvc toolchain via
    rustup which and verifies rustc -vV host; it returns the toolchain bin
    directory (prepended to the child PATH) and its cargo.exe.
    ConvertTo-NativeArgument quotes one argument per MSVCRT rules; it is the
    Windows PowerShell 5.1 fallback used by Start-WithEnv, which has no
    ProcessStartInfo.ArgumentList under .NET Framework.
    Restore-CargoTestSeparator re-inserts the '--' separator that PowerShell's
    parameter binding strips from $args on cargo test invocations.
    Start-WithEnv runs a command with exactly that environment, so child
    processes (cmake, MSBuild, cl, link, cargo's build scripts) never see the
    case-duplicate proxy variables that crash MSBuild's ProcessStartInfo
    (MSB6001 "Element has already been added").
#>

function New-SanitizedEnv {
    $map = [ordered] @{}
    foreach ($entry in [Environment]::GetEnvironmentVariables('Process').GetEnumerator()) {
        $name = [string] $entry.Key
        if ($name -like 'GIT_CONFIG_*') { continue }
        $existing = @($map.Keys) | Where-Object { $_ -ieq $name }
        foreach ($e in $existing) { $map.Remove($e) }
        $map[$name] = [string] $entry.Value
    }
    return $map
}

function Import-MSVCEnv([System.Collections.Specialized.OrderedDictionary] $Map) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $vswhere)) { throw "vswhere.exe not found at $vswhere" }
    $vsPath = & $vswhere -latest -products '*' `
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -property installationPath
    if (-not $vsPath) { throw 'No Visual Studio installation with the VC++ x64 toolset found' }
    $devCmd = Join-Path $vsPath 'Common7\Tools\VsDevCmd.bat'
    if (-not (Test-Path $devCmd)) { throw "VsDevCmd.bat not found at $devCmd" }
    Write-Verbose "Importing MSVC environment from $devCmd"
    cmd /c "`"$devCmd`" -arch=x64 -host_arch=x64 >NUL 2>&1 && set" | ForEach-Object {
        if ($_ -match '^([^=]+)=(.*)$') {
            $name = $matches[1]
            # cmd inherits this shell's environment; keep the leaked
            # GIT_CONFIG_* overrides out of the imported overlay too.
            if ($name -like 'GIT_CONFIG_*') { return }
            $existing = @($Map.Keys) | Where-Object { $_ -ieq $name }
            foreach ($e in $existing) { $Map.Remove($e) }
            $Map[$name] = $matches[2]
        }
    }
}

function Get-RustupToolchainPath {
    # Find rustup.exe
    $rustup = Get-Command rustup -ErrorAction SilentlyContinue
    if (-not $rustup) { throw "rustup.exe not found in PATH" }
    $rustupPath = $rustup.Source

    # Get the stable x86_64-pc-windows-msvc toolchain rustc path via rustup which
    $whichResult = & $rustupPath which --toolchain stable-x86_64-pc-windows-msvc rustc 2>$null
    if (-not $whichResult) {
        # Try without explicit toolchain name (default stable)
        $whichResult = & $rustupPath which rustc 2>$null
        if (-not $whichResult) { throw "rustup which rustc failed" }
    }
    # rustup which returns the full path to rustc.exe; we need the toolchain bin directory
    $rustcPath = $whichResult.Trim()
    if (-not (Test-Path $rustcPath)) { throw "rustc not found at $rustcPath" }
    $toolchainBin = Split-Path $rustcPath -Parent
    # Verify this is the x86_64-pc-windows-msvc host
    $rustcInfo = & $rustcPath -vV
    $hostLines = ($rustcInfo | Where-Object { $_ -match '^host:' })
    if (-not $hostLines -or $hostLines -notmatch 'x86_64-pc-windows-msvc') {
        throw "Expected x86_64-pc-windows-msvc host, got: $hostLines"
    }
    $toolchainCargo = Join-Path $toolchainBin 'cargo.exe'
    if (-not (Test-Path $toolchainCargo)) { throw "cargo.exe not found at $toolchainCargo" }
    return [PSCustomObject]@{
        ToolchainBin   = $toolchainBin
        ToolchainCargo = $toolchainCargo
    }
}

function ConvertTo-NativeArgument([string] $Argument) {
    # Quote one argument per the MSVCRT / CommandLineToArgvW rules used by
    # CreateProcess consumers: empty strings stay visible, spaces/quotes keep
    # the argument as a single argv entry, and a literal '--' passes through
    # untouched (no whitespace or quotes -> returned as-is).
    if ($Argument -eq '') { return '""' }
    if ($Argument -notmatch '[\s"]') { return $Argument }
    $escaped = $Argument -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Restore-CargoTestSeparator {
    # PowerShell parameter binding consumes the first '--' (end-of-parameters
    # marker) before $args reaches the wrapper, so
    # `cargo.ps1 test ... -- --ignored --nocapture` forwards '--ignored' to
    # cargo itself, which rejects it with "unexpected argument '--ignored'
    # found". If the command is `cargo test` (or its `t` alias) and a
    # libtest-only flag appears with no separator left in the arguments,
    # re-insert '--' before the first such flag; never duplicate one that
    # survived binding (e.g. a doubled '--').
    param([Parameter()] [string[]] $Arguments = @())
    if ($Arguments.Count -eq 0) { return $Arguments }
    if ($Arguments[0] -ne 'test' -and $Arguments[0] -ne 't') { return $Arguments }
    if ($Arguments -contains '--') { return $Arguments }
    # Flags accepted by the libtest binary but never by `cargo test` itself.
    $libtestOnly = @(
        'ignored', 'include-ignored', 'nocapture', 'show-output', 'test-threads',
        'skip', 'exact', 'format', 'logfile', 'list', 'report-time', 'ensure-time',
        'shuffle', 'shuffle-seed', 'force-run-in-process', 'exclude-should-panic',
        'noop-timeout'
    )
    for ($i = 1; $i -lt $Arguments.Count; $i++) {
        $arg = $Arguments[$i]
        if (-not ($arg -like '--*')) { continue }
        $name = $arg -replace '^--([^=]+).*$', '$1'
        if ($libtestOnly -icontains $name) {
            $restored = @($Arguments[0..($i - 1)]) + '--' + @($Arguments[$i..($Arguments.Count - 1)])
            Write-Verbose "Re-inserting '--' before '$arg' (stripped by PowerShell parameter binding)"
            return $restored
        }
    }
    return $Arguments
}

function Start-WithEnv {
    param(
        [Parameter(Mandatory = $true)] [string] $FilePath,
        [Parameter()] [string[]] $Arguments = @(),
        [Parameter(Mandatory = $true)] [System.Collections.Specialized.OrderedDictionary] $Env,
        [Parameter()] [string] $WorkingDirectory = (Get-Location).ProviderPath,
        [Parameter()] [string] $PrependToPath
    )
    # Prepend rustup toolchain bin to PATH for child process (including nested cargo/CMake)
    if (-not $PrependToPath) { $PrependToPath = (Get-RustupToolchainPath).ToolchainBin }
    $existingPath = if ($Env.Contains('PATH')) { $Env['PATH'] } elseif ($Env.Contains('Path')) { $Env['Path'] } else { '' }
    $Env['PATH'] = "$PrependToPath;$existingPath"

    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $FilePath
    if ($null -ne $psi.PSObject.Properties['ArgumentList']) {
        # PowerShell 7 / .NET Core: ArgumentList passes each argument verbatim.
        foreach ($arg in $Arguments) { [void] $psi.ArgumentList.Add([string] $arg) }
    } else {
        # Windows PowerShell 5.1 / .NET Framework has no ArgumentList; build an
        # explicitly quoted command line so spaces, quotes and '--' are not lost.
        $psi.Arguments = ($Arguments | ForEach-Object { ConvertTo-NativeArgument $_ }) -join ' '
    }
    $psi.UseShellExecute = $false
    $psi.WorkingDirectory = $WorkingDirectory
    $psi.Environment.Clear()
    foreach ($key in $Env.Keys) { $psi.Environment[[string] $key] = [string] $Env[$key] }
    $process = [System.Diagnostics.Process]::Start($psi)
    $process.WaitForExit()
    return $process.ExitCode
}
