# 参数由应用固定的只读查询提供，不执行用户输入，也不要求远端修改 PATH。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$env:LC_ALL = 'C'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { exit 1 }

$tool = $null
$application = Get-Command nvidia-smi.exe -CommandType Application -ErrorAction SilentlyContinue
if ($application) { $tool = @($application)[0].Source }
if (-not $tool) {
    # SSH 服务进程的 PATH 可能早于驱动安装；同时查找驱动的标准目录。
    foreach ($root in @($env:SystemRoot, ${env:ProgramFiles}, ${env:ProgramW6432})) {
        if (-not $root) { continue }
        foreach ($relative in @('System32\nvidia-smi.exe', 'NVIDIA Corporation\NVSMI\nvidia-smi.exe')) {
            $candidate = [IO.Path]::Combine($root, $relative)
            if ([IO.File]::Exists($candidate)) { $tool = $candidate; break }
        }
        if ($tool) { break }
    }
}
if (-not $tool) { [Console]::WriteLine('PEBREL_GPU_NO_TOOL'); exit 0 }

$process = New-Object Diagnostics.Process
$started = $false
try {
    # 直接启动选定程序，避开 cmd 的路径/空格转义与 PowerShell 的原生 stderr 处理差异。
    $process.StartInfo.FileName = $tool
    $process.StartInfo.Arguments = $pebrelArguments -join ' '
    $process.StartInfo.UseShellExecute = $false
    $process.StartInfo.CreateNoWindow = $true
    $process.StartInfo.RedirectStandardOutput = $true
    $process.StartInfo.RedirectStandardError = $true
    $process.StartInfo.StandardOutputEncoding = New-Object Text.UTF8Encoding($false)
    $started = $process.Start()
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(2000)) {
        [Console]::WriteLine('PEBREL_GPU_TIMEOUT')
    } elseif ($process.ExitCode -eq 0) {
        [Console]::Write($stdout.GetAwaiter().GetResult())
    } elseif ($process.ExitCode -eq 6) {
        [Console]::WriteLine('PEBREL_GPU_NO_DEVICES')
    } else {
        [Console]::WriteLine("PEBREL_GPU_ERROR_$($process.ExitCode)")
    }
} catch {
    if ($_.Exception.NativeErrorCode -eq 5 -or $_.Exception -is [UnauthorizedAccessException]) {
        [Console]::WriteLine('PEBREL_GPU_ERROR_4')
    } else {
        [Console]::WriteLine('PEBREL_GPU_QUERY_FAILED')
    }
} finally {
    # 超时后回收本次查询的子进程，不遗留下一轮采样仍在运行的 nvidia-smi。
    if ($started -and -not $process.HasExited) {
        try { $process.Kill(); $null = $process.WaitForExit(500) } catch { }
    }
    $process.Dispose()
}
