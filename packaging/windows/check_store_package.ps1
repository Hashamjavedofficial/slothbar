# Installs the package from packaging/windows/store.py, starts it and removes it again.
#
# It is for a machine that is thrown away: it needs administrator rights, and for the time of the
# check the computer trusts a new test certificate. Run it with Windows PowerShell, not PowerShell 7.
# The test program comes from: cargo test --release --package slothbar-platform --lib --no-run
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..\..").Path

$failed = 0

# Goes on after a failure, so that one run shows everything that is wrong.
function Check($what, $passed) {
    if ($passed) { Write-Host "passed: $what"; return }
    Write-Host "FAILED: $what"
    $script:failed++
}

function Wait-For($condition) {
    foreach ($attempt in 1..100) {
        if (& $condition) { return $true }
        Start-Sleep -Milliseconds 200
    }
    $false
}

$package = Get-ChildItem "$root\target\store\*-store.msix"
Check "there is one package" (@($package).Count -eq 1)
if (Get-AppxPackage SlothBar.Test) { throw "The test package is installed already" }
$plain = "$env:LOCALAPPDATA\SlothBar"
if (Test-Path $plain) { throw "SlothBar has data here, and this check would not notice a change to it" }

$work = Join-Path ([IO.Path]::GetTempPath()) "slothbar-store-check"
New-Item -ItemType Directory $work -Force | Out-Null
$signed = "$work\signed.msix"
Copy-Item $package.FullName $signed -Force
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
$certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=SlothBar Test" `
    -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddDays(1)
try {
    Export-Certificate -Cert $certificate -FilePath "$work\test.cer" | Out-Null
    Import-Certificate "$work\test.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
    & $signtool.FullName sign /q /fd SHA256 /sha1 $certificate.Thumbprint $signed
    Check "the copy for this check is signed" ($LASTEXITCODE -eq 0)

    Add-AppxPackage $signed
    $installed = Get-AppxPackage SlothBar.Test
    Check "installs for the current user" ($null -ne $installed)
    $family = $installed.PackageFamilyName
    $data = "$env:LOCALAPPDATA\Packages\$family\LocalState"
    $programs = (Get-ChildItem $installed.InstallLocation -Filter *.exe).Name
    Check "has two programs and no helper: $programs" `
        (@($programs).Count -eq 2 -and $programs -contains "slothbar.exe" -and $programs -contains "slothbar-cli.exe")

    $version = & "$env:LOCALAPPDATA\Microsoft\WindowsApps\slothbar-cli.exe" --version
    Check "the command line tool runs by its name: $version" ("$version" -like "slothbar-cli *")

    Start-Process "shell:AppsFolder\$family!SlothBar"
    Check "starts from Start" (Wait-For { Get-Process slothbar -ErrorAction SilentlyContinue })
    Check "keeps its history in the package's folder" (Wait-For { Test-Path "$data\history.db" })
    Start-Sleep -Seconds 5
    Check "is still running" ($null -ne (Get-Process slothbar -ErrorAction SilentlyContinue))
    Check "leaves the folder of the other version alone" (-not (Test-Path $plain))
    Get-ChildItem $data | Format-Table Name, Length | Out-Host

    # Runs a program inside the package, as Windows runs SlothBar from Start.
    function Invoke-Inside($program, $arguments) {
        $result = "$work\result.txt"
        Remove-Item $result, "$result.code" -ErrorAction SilentlyContinue
        $script = "$work\inside.cmd"
        Set-Content $script -Encoding Ascii -Value @(
            "@`"$program`" $arguments > `"$result`" 2>&1", "@(echo %ERRORLEVEL%)> `"$result.code`"")
        # Without PreventBreakaway, a program that cmd starts would be outside the package.
        Invoke-CommandInDesktopPackage -PackageFamilyName $family -AppId SlothBar -PreventBreakaway `
            -Command cmd.exe -Args "/c `"$script`"" | Out-Null
        if (-not (Wait-For { (Test-Path "$result.code") -and (Get-Content "$result.code") })) { throw "$program did not end" }
        Get-Content $result | Out-Host
        [int](Get-Content "$result.code")
    }

    # Windows knows the task only after the first start, so this comes last.
    $test = Get-ChildItem "$root\target\release" -Recurse -Filter "slothbar_platform-*.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
    $code = Invoke-Inside $test.FullName "--ignored the_task_can_be_turned_on_and_off"
    Check "starting at sign-in can be turned on and off" ($code -eq 0 -and (Select-String "1 passed" "$work\result.txt" -Quiet))

    Stop-Process -Name slothbar -ErrorAction SilentlyContinue
    Remove-AppxPackage $installed.PackageFullName
    Check "is removed with its data" (Wait-For { -not (Test-Path $data) })
}
finally {
    Get-Process slothbar -ErrorAction SilentlyContinue | Stop-Process
    Get-AppxPackage SlothBar.Test | Remove-AppxPackage
    Get-ChildItem Cert:\LocalMachine\TrustedPeople, Cert:\CurrentUser\My |
        Where-Object Thumbprint -eq $certificate.Thumbprint | Remove-Item
}
if ($failed) { throw "$failed checks failed" }
