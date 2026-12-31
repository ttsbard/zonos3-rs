#requires -Version 5.1
<#
.SYNOPSIS
    Cargo wrapper for zonos3-rs: builds the sanitized MSVC x64 environment
    (see scripts/_env.ps1), resolves the rustup stable x86_64-pc-windows-msvc
    toolchain, then forwards every argument verbatim (including '--' and
    quoted arguments with spaces) to that toolchain's cargo.

.EXAMPLE
    .\scripts\cargo.ps1 test --workspace
    .\scripts\cargo.ps1 test -p zonos3 --release --test smoke -- --ignored --nocapture
#>
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '_env.ps1')

$envMap = New-SanitizedEnv
Import-MSVCEnv $envMap

# Resolve the rustup stable x86_64-pc-windows-msvc toolchain once: its
# cargo.exe runs the child, and its bin directory is prepended to the child
# PATH by Start-WithEnv (nested cargo/CMake inherit it).
$toolchain = Get-RustupToolchainPath
$cargoPath = $toolchain.ToolchainCargo

# PowerShell strips the first '--' (end-of-parameters marker) before $args
# reaches this script; without it cargo test rejects libtest flags
# (e.g. "unexpected argument '--ignored' found"). Restore the separator
# unless one survived binding.
$finalArgs = Restore-CargoTestSeparator -Arguments @($args)

exit (Start-WithEnv -FilePath $cargoPath -Arguments $finalArgs -Env $envMap -PrependToPath $toolchain.ToolchainBin -WorkingDirectory (Get-Location).ProviderPath)