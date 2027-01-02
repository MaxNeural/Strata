param(
    [switch]$Test, [switch]$OnlineTest, [switch]$Previews, [switch]$VerifyAll,
    [string]$OutputDirectory=$PSScriptRoot,
    [string]$UpdateBaseUrl='',
    [string]$ToolchainRoot=$env:STRATA_TOOLCHAIN_ROOT,
    [ValidateSet('survey','observe','fixtures','roundtrip','tray_survey','topology','latency','ding_entry','edit_focus','edit_focus_direct','edit_unhosted','edit_basic','interactive','motion','client_motion','frame_checks::inspect_frames','frame_checks::caption_cycle','frame_checks::inspect_overlay','capture_checks::bounded_copies','capture_checks::idle_and_toggle','mounted_checks::slide_checks::slide','mounted_checks::slide_checks::rail_cache','mounted_checks::surfaces::paint_budget','mounted_checks::slide_checks::real_slide','mounted_checks::slide_checks::work_visibility','mounted_checks::slide_checks::rail_preview','mounted_checks::pinning','mounted_checks::acceptance::cycles','mounted_checks::acceptance::resize_lifecycle','mounted_checks::displays::switch_screens','mounted_checks::displays::real_screens','mounted_checks::displays::real_no_badges','mounted_checks::background','mounted_checks::recover','mounted_checks::stale_rails','mounted_checks::real_pinning','mounted_checks::passive','mounted_checks::edges::mounted_edges','mounted_checks::rail_scale','mounted_checks::ding_portrait','mounted_checks::pointer_drag','mounted_checks::work_header::controls','frame_checks::work_header_hits','frame_checks::work_drag','replay','upgrade::local_package_rollback')][string]$ClientCheck,
    [ValidateSet('weixin','wecom','ding')][string[]]$Clients
)
$ErrorActionPreference = 'Stop'
$savedEnv = @{}
foreach ($name in 'Path','CARGO_HOME','RUSTUP_HOME','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','FW_WINDRES','STRATA_UPDATE_BASE_URL') {
    $savedEnv[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
Push-Location $PSScriptRoot
try {
    # Prefer normal PATH tools. An optional portable toolchain can supply
    # cargo/bin, rustup and an llvm-mingw*/bin directory together.
    if ($ToolchainRoot) {
        $root = (Resolve-Path -LiteralPath $ToolchainRoot).Path
        $env:CARGO_HOME = Join-Path $root 'cargo'
        $env:RUSTUP_HOME = Join-Path $root 'rustup'
        if (!(Test-Path -LiteralPath "$env:CARGO_HOME\bin\cargo.exe" -PathType Leaf)) {
            throw 'ToolchainRoot must contain cargo\bin\cargo.exe and rustup.'
        }
        $llvm = Get-ChildItem -LiteralPath $root -Directory -Filter 'llvm-mingw*' |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'bin\x86_64-w64-mingw32-windres.exe') } |
            Sort-Object Name -Descending | Select-Object -First 1
        if (!$llvm) { throw 'Missing llvm-mingw*/bin/x86_64-w64-mingw32-windres.exe in ToolchainRoot.' }
        $env:Path = "$env:CARGO_HOME\bin;$($llvm.FullName)\bin;$env:Path"
        $env:FW_WINDRES = Join-Path $llvm.FullName 'bin\x86_64-w64-mingw32-windres.exe'
    }
    if (!(Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue)) {
        throw 'Install Rust for x86_64-pc-windows-gnu and add cargo/bin to PATH, or set -ToolchainRoot.'
    }
    if (!$env:FW_WINDRES) {
        foreach ($name in 'x86_64-w64-mingw32-windres.exe','llvm-windres.exe','windres.exe') {
            $windres = Get-Command $name -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($windres) { $env:FW_WINDRES = $windres.Source; break }
        }
    }
    if (!$env:FW_WINDRES -or !(Test-Path -LiteralPath $env:FW_WINDRES -PathType Leaf)) {
        throw 'Add the LLVM-MinGW bin directory to PATH or set FW_WINDRES to the full path of windres.exe.'
    }
    # GNU ld can misread non-ASCII output paths when Cargo mixes separators.
    # Keep each checkout's intermediate files separate. Final files still
    # go to OutputDirectory, including paths with spaces and Chinese text.
    if (!$env:CARGO_TARGET_DIR -and $PSScriptRoot -match '[^\x00-\x7f]') {
        $temp = [IO.Path]::GetTempPath()
        if ($temp -notmatch '[^\x00-\x7f]') {
            $sha = [Security.Cryptography.SHA256]::Create()
            try {
                $id = [BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($PSScriptRoot))).Replace('-', '').Substring(0, 16)
            } finally { $sha.Dispose() }
            $env:CARGO_TARGET_DIR = Join-Path $temp "Strata-Cargo-$id"
            Write-Output "Cargo build directory: $env:CARGO_TARGET_DIR"
        } else {
            Write-Warning 'If GNU ld fails on this path, set CARGO_TARGET_DIR to a writable ASCII-only path.'
        }
    }
    # Keep local home directories out of panic locations in public binaries.
    # Use encoded arguments so paths containing spaces remain a single flag.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    $flags = @()
    if ($env:CARGO_ENCODED_RUSTFLAGS) {
        $flags += $env:CARGO_ENCODED_RUSTFLAGS -split [char]31
    } elseif ($env:RUSTFLAGS) {
        $flags += $env:RUSTFLAGS.Trim() -split '\s+'
    } elseif ((rustc -vV) -contains 'host: x86_64-pc-windows-gnu') {
        $flags += @('-C', 'link-self-contained=yes')
    }
    $flags += "--remap-path-prefix=$cargoHome\registry=cargo-registry"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31

    # Only an explicit argument can enable a publishing endpoint. Never use
    # a stale value inherited from an unrelated build or operator session.
    if ($UpdateBaseUrl) {
        $env:STRATA_UPDATE_BASE_URL = $UpdateBaseUrl
    } else {
        $env:STRATA_UPDATE_BASE_URL = $null
        if ($OnlineTest) { throw 'Provide -UpdateBaseUrl with your Strata HTTPS directory for -OnlineTest.' }
    }
    if ($ClientCheck) {
        # roundtrip, interactive, client_motion and ding_entry explicitly request tests with installed clients.
        if ($ClientCheck -in 'roundtrip','interactive','client_motion','frame_checks::caption_cycle','mounted_checks::slide_checks::real_slide','mounted_checks::real_pinning','mounted_checks::displays::real_screens','mounted_checks::displays::real_no_badges' -and (-not $Clients)) {
            throw 'Specify the target platforms with -Clients weixin,wecom,ding'
        }
        $previous = $env:FW_LIVE_CLIENTS
        try {
            $env:FW_LIVE_CLIENTS = ($Clients -join ',').ToLowerInvariant()
            $case = $ClientCheck.ToLowerInvariant()
            $arguments = @('--exact','--test-threads=1','--nocapture')
            if ($case -eq 'fixtures') {
                $case = 'validate_harness_on_three_owned_windows'
            } else {
                $arguments += '--ignored'
            }
            $testName = switch ($case) {
                'replay' { 'budget::tests::replay_incident' }
                'upgrade::local_package_rollback' {
                    foreach ($name in 'STRATA_PREVIOUS_EXE','STRATA_NEXT_EXE','STRATA_PREVIOUS_SHA','STRATA_NEXT_SHA') {
                        if (![Environment]::GetEnvironmentVariable($name, 'Process')) {
                            throw "Set $name before testing the packages. See docs/TESTING.md."
                        }
                    }
                    $case
                }
                default { "live::$case" }
            }
            cargo test --release --locked --features live-check $testName -- @arguments
            if ($LASTEXITCODE) { throw "Client check failed ($case)" }
        } finally { $env:FW_LIVE_CLIENTS = $previous }
        return
    }
    if ($VerifyAll) {
        cargo fmt --all -- --check
        if ($LASTEXITCODE) { throw "Formatting check failed" }
        cargo clippy --all-targets --locked -- -D warnings
        if ($LASTEXITCODE) { throw "Clippy failed" }
        cargo test --release --locked -- --include-ignored --skip releases::release_live --test-threads=1 --show-output
        if ($LASTEXITCODE) { throw "Full tests failed" }
    }
    if ($Test -and -not $VerifyAll) {
        cargo test --release --locked -- --test-threads=1
        if ($LASTEXITCODE) { throw "Tests failed" }
    }
    if ($Previews -and -not $VerifyAll) {
        cargo test --release --locked tests::render_panels -- --ignored --test-threads=1
        if ($LASTEXITCODE) { throw "Preview rendering failed" }
    }
    if ($OnlineTest) {
        cargo test --release --locked releases::release_live -- --exact --ignored --test-threads=1
        if ($LASTEXITCODE) { throw "Release connectivity test failed" }
    }
    $artifacts = cargo build --locked --release --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw "Build failed" }
    $binary = $artifacts | ForEach-Object { ConvertFrom-Json -InputObject $_ } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -ceq 'Strata' -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
    if (!$binary -or (Get-Item -LiteralPath $binary).VersionInfo.ProductName -ne 'Strata') {
        throw "Rust product resource missing"
    }
    $probe = Start-Process -FilePath (Resolve-Path -LiteralPath $binary).Path -ArgumentList '--self-test' -WindowStyle Hidden -PassThru
    if (-not $probe.WaitForExit(15000)) { throw "Diagnostic timed out" }
    if ($probe.ExitCode -ne 0) { throw "Diagnostic failed ($($probe.ExitCode))" }
    Write-Output 'EXE native UI self-test passed'
    # Build beside an active older host so verification never terminates an
    # existing session or overwrites a running executable.
    if (-not (Test-Path -LiteralPath $OutputDirectory -PathType Container)) {
        New-Item -ItemType Directory -Path $OutputDirectory -ErrorAction Stop | Out-Null
    }
    $out = Join-Path (Resolve-Path -LiteralPath $OutputDirectory).Path 'Strata.exe'
    if ($binary -ne $out) { Copy-Item -LiteralPath $binary -Destination $out -Force }
    $hash = (Get-FileHash -LiteralPath $out -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne (Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash) {
        throw "Deployed executable differs from the tested build"
    }
    Set-Content -LiteralPath "$out.sha256" -Value "$hash  Strata.exe" -Encoding ascii
    Write-Output "$out   SHA-256 $hash"
} finally {
    foreach ($name in $savedEnv.Keys) {
        [Environment]::SetEnvironmentVariable($name, $savedEnv[$name], 'Process')
    }
    Pop-Location
}
