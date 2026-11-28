# 固定只读脚本；不加载 Profile，不接受终端文本或主机名作为代码。
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { exit 1 }

try {
    # CIM 类和属性名不依赖系统显示语言；CPU 使用已计算的百分比，避免伪造 Linux ticks。
    $cpu = @(Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'" -Property PercentProcessorTime)
    $os = Get-CimInstance Win32_OperatingSystem -Property TotalVisibleMemorySize,FreePhysicalMemory
    if ($cpu.Count -ne 1 -or $null -eq $cpu[0].PercentProcessorTime -or
        $null -eq $os.TotalVisibleMemorySize -or $null -eq $os.FreePhysicalMemory) {
        throw 'Missing required resource counters'
    }
    $memoryTotal = [UInt64]$os.TotalVisibleMemorySize * 1024
    $memoryFree = [UInt64]$os.FreePhysicalMemory * 1024

    # 页面文件由实际分配与使用量计算，不把 Windows 提交上限冒充交换空间。
    [UInt64]$swapTotal = 0
    [UInt64]$swapUsed = 0
    foreach ($page in @(Get-CimInstance Win32_PageFileUsage -Property AllocatedBaseSize,CurrentUsage)) {
        if ($null -eq $page.AllocatedBaseSize -or $null -eq $page.CurrentUsage) { throw 'Missing pagefile counters' }
        $swapTotal += [UInt64]$page.AllocatedBaseSize * 1048576
        $swapUsed += [UInt64]$page.CurrentUsage * 1048576
    }

    # .NET 直接读网卡累计字节；稳定接口 ID 使重置、增删和差分沿用共享规则。
    $network = @(foreach ($adapter in [Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces()) {
        if ($adapter.NetworkInterfaceType -eq [Net.NetworkInformation.NetworkInterfaceType]::Loopback -or
            $adapter.OperationalStatus -ne [Net.NetworkInformation.OperationalStatus]::Up) { continue }
        try {
            $statistics = $adapter.GetIPStatistics()
            if ($statistics.BytesReceived -lt 0 -or $statistics.BytesSent -lt 0) { continue }
            @{ name = $adapter.Id; received = [UInt64]$statistics.BytesReceived; transmitted = [UInt64]$statistics.BytesSent }
        } catch { }
    })

    # 仅枚举本地固定盘，跳过未就绪卷和无权读取的卷，不阻塞在网络共享上。
    $disks = @(foreach ($drive in [IO.DriveInfo]::GetDrives()) {
        if ($drive.DriveType -ne [IO.DriveType]::Fixed) { continue }
        try {
            if ($drive.IsReady -and $drive.TotalSize -gt 0) {
                @{ mount = $drive.Name; used = [UInt64]($drive.TotalSize - $drive.AvailableFreeSpace); total = [UInt64]$drive.TotalSize }
            }
        } catch { }
    })
    $frame = @{
        cpu_percent = [double]$cpu[0].PercentProcessorTime
        memory = @{ used = [UInt64]($memoryTotal - $memoryFree); total = $memoryTotal }
        swap = @{ used = $swapUsed; total = $swapTotal }
        network = $network
        disks = $disks
    }
    [Console]::WriteLine('PEBREL_RESOURCE_WINDOWS_V1')
    [Console]::WriteLine(($frame | ConvertTo-Json -Depth 4 -Compress))
} catch {
    # 只传固定错误类别，避免将带私有路径的 PowerShell 错误混入采样协议。
    if ($_.CategoryInfo.Category -in @('PermissionDenied', 'SecurityError') -or
        $_.Exception -is [UnauthorizedAccessException] -or
        $_.Exception.HResult -in @(-2147024891, -2147217405)) {
        [Console]::WriteLine('PEBREL_RESOURCE_PERMISSION_DENIED')
    } elseif ($_.Exception -is [Management.Automation.CommandNotFoundException] -or
        $_.Exception.HResult -eq -2147217392) {
        [Console]::WriteLine('PEBREL_RESOURCE_UNSUPPORTED')
    } else {
        [Console]::WriteLine('PEBREL_RESOURCE_QUERY_FAILED')
    }
}
