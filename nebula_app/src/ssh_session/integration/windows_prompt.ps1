# 只补 SSH 协议标记，保留用户 Profile 已安装的 prompt 与 PSReadLine。
$global:PebrelRemotePreviousPrompt = (Get-Command prompt -CommandType Function).ScriptBlock
function global:prompt {
    # 在任何调用改变状态前，保存上条命令的两个状态通道。
    $previousSuccess = $global:?
    $previousExit = $global:LASTEXITCODE
    $visible = ''
    try {
        $ErrorActionPreference = 'SilentlyContinue'
        $global:LASTEXITCODE = $previousExit
        if (-not $previousSuccess) { Write-Error '' -ErrorAction Ignore }
        $visible = & $global:PebrelRemotePreviousPrompt
    } finally {
        $global:LASTEXITCODE = $previousExit
    }
    # 只报告真实文件系统目录；URI 负责转义空格、百分号、中文和井号。
    $location = Get-Location
    $escape = [char]27
    $bell = [char]7
    $status = if ($previousSuccess) { 0 } elseif ($previousExit) { $previousExit } else { 1 }
    [Console]::Write("$escape]133;D;$status$bell")
    if ($location.Provider.Name -eq 'FileSystem') {
        $uri = [Uri]::new($location.ProviderPath).AbsoluteUri
        [Console]::Write("$escape]7;$uri$bell")
    }
    [Console]::Write("$escape]133;A$bell")
    $global:LASTEXITCODE = $previousExit
    $visible
}

# 只有 PSReadLine 确实存在时才包一层；无编辑器的 SSH shell 仍可报告目录。
$global:PebrelRemotePromptWrapper = (Get-Command prompt -CommandType Function).ScriptBlock
if (Test-Path Function:PSConsoleHostReadLine) {
    $global:PebrelRemotePreviousReadLine = (Get-Command PSConsoleHostReadLine).ScriptBlock
    function global:PSConsoleHostReadLine {
        # venv 等工具会替换 prompt；保留新提示符，并在下一次读行前恢复协议层。
        $currentPrompt = (Get-Command prompt -CommandType Function).ScriptBlock
        if ($currentPrompt -ne $global:PebrelRemotePromptWrapper) {
            $global:PebrelRemotePreviousPrompt = $currentPrompt
            Set-Item Function:global:prompt -Value $global:PebrelRemotePromptWrapper
        }
        $line = & $global:PebrelRemotePreviousReadLine
        [Console]::Write("$([char]27)]133;C$([char]7)")
        $line
    }
}
