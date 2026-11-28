//! 通过认证连接探测 Windows 登录 shell；集成只作用于本次 PTY，不写远端配置。

use crate::ssh_session::encode_powershell_script as encode_script;
use std::time::Duration;

use crate::ssh_session::{SharedSession, exec};

const BUDGET: Duration = Duration::from_secs(3);
const PROMPT: &str = include_str!("windows_prompt.ps1");
const PROBE: &str = r#"
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { exit 1 }
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$shell = (Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\OpenSSH' -Name DefaultShell -ErrorAction SilentlyContinue).DefaultShell
if (-not $shell) { $shell = $env:ComSpec }
@{ shell = $shell } | ConvertTo-Json -Compress
"#;

/// 无论客户端系统和 AI hook 设置如何，都通过有界 exec 验证 Windows 服务端。
pub(in crate::ssh_session) async fn prepare(
    session: &SharedSession,
    cwd: Option<&str>,
) -> Option<String> {
    let result = async {
        let channel = session.channel_open_session().await?;
        let output = exec::capture(
            channel,
            &encoded_command(PROBE, true),
            &[],
            BUDGET,
            "Windows shell probe",
        )
        .await?;
        let shell = output.lines().find_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).ok()?;
            value.get("shell")?.as_str().map(str::to_owned)
        });
        Ok::<_, crate::ssh_session::SessionError>(shell.and_then(|shell| bootstrap(&shell, cwd)))
    };
    match tokio::time::timeout(BUDGET, result).await {
        Ok(Ok(command)) => command,
        _ => None,
    }
}

/// 探测关闭 Profile 和交互；启动调度器只关闭自身 Profile，子 shell 照常加载。
fn encoded_command(script: &str, probe: bool) -> String {
    let interactive = if probe { " -NonInteractive" } else { "" };
    format!(
        "powershell.exe -NoLogo -NoProfile{interactive} -EncodedCommand {}",
        encode_script(script)
    )
}

/// 将来自 SFTP 的盘符根还原为 Windows shell 路径，拒绝相对路径与控制字符。
fn initial_directory(cwd: Option<&str>) -> String {
    let Some(path) =
        cwd.filter(|path| path.len() <= 16 * 1024).and_then(crate::ssh_sftp::absolute_remote_path)
    else {
        return String::new();
    };
    let path = crate::ssh_sftp::remote_shell_path(&path);
    format!("Set-Location -LiteralPath '{}'\n", path.replace('\'', "''"))
}

/// 保留服务端所选 shell：CMD 用原生 PROMPT 上报，PowerShell 包装用户 prompt。
fn bootstrap(shell: &str, cwd: Option<&str>) -> Option<String> {
    if shell.chars().any(char::is_control) {
        return None;
    }
    let name = shell.rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let shell = shell.replace('\'', "''");
    let script = match name.as_str() {
        "cmd" | "cmd.exe" => format!(
            "{}\n$env:PROMPT = '$E]2;NEBULA|$P||$E\\$E]133;A$E\\' + $(if ($env:PROMPT) {{ $env:PROMPT }} else {{ '$P$G' }})\n& '{shell}' /D /Q /K\nexit $LASTEXITCODE",
            initial_directory(cwd),
        ),
        "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe" => {
            let prompt = encode_script(&format!("{}\n{PROMPT}", initial_directory(cwd)));
            // 默认登录 shell 已是 PowerShell，可直接调用选定的解释器，省去常驻调度进程。
            return Some(format!("& '{shell}' -NoLogo -NoExit -EncodedCommand {prompt}"));
        },
        _ => return None,
    };
    Some(encoded_command(&script, false))
}

#[cfg(test)]
mod tests;
