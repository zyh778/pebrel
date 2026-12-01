use super::*;
use base64::Engine as _;

/// SSH exec 只暴露编码参数，目录与 shell 名称不能突破 PowerShell 字面量。
#[test]
fn windows_bootstrap_quotes_literal_directories_and_rejects_invalid_shells() {
    assert_eq!(
        initial_directory(Some("/C:/Users/ztzmsgml's 项目 #100%")),
        "Set-Location -LiteralPath 'C:/Users/ztzmsgml''s 项目 #100%'\n"
    );
    assert_eq!(initial_directory(Some(r"D:\")), "Set-Location -LiteralPath 'D:/'\n");
    for path in ["C:relative", "relative", "C:/bad\rwhoami", "C:/bad\u{1b}path"] {
        assert!(initial_directory(Some(path)).is_empty(), "accepted {path:?}");
    }
    for shell in ["cmd.exe", r"C:\Program Files\PowerShell\7\pwsh.exe", "powershell.exe"] {
        let command = bootstrap(shell, Some("/C:/Users/ztzmsgml's 项目")).unwrap();
        assert!(command.contains(" -EncodedCommand "));
        if shell.ends_with("cmd.exe") {
            assert!(command.starts_with("powershell.exe -NoLogo -NoProfile -EncodedCommand "));
        } else {
            assert!(command.starts_with("& '"));
            assert!(
                !command.contains("-NoProfile"),
                "the selected PowerShell loads its own profile"
            );
        }
        assert!(!command.contains("项目"));
    }
    for shell in ["bash", "cmd.exe;whoami", "pwsh.exe\nwhoami", "shell.ps1"] {
        assert!(bootstrap(shell, None).is_none());
    }
}

/// 编码遵循 PowerShell 的 UTF-16LE 合同，中文和非 BMP 字符不能失真。
#[test]
fn encoded_script_round_trips_utf16() {
    let script = "Write-Output '目录 🦀'";
    let bytes = base64::engine::general_purpose::STANDARD.decode(encode_script(script)).unwrap();
    let words: Vec<u16> =
        bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    assert_eq!(String::from_utf16(&words).unwrap(), script);
}

/// 真实启动编码调度器和 CMD，验证初始目录与 cd 后的标题来自当前进程。
#[cfg(windows)]
#[test]
fn native_cmd_bootstrap_reports_initial_and_changed_directory() {
    use std::io::Write as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    let directory = tempfile::tempdir().unwrap();
    let root = directory
        .path()
        .canonicalize()
        .map(|p| {
            let s = p.to_string_lossy();
            std::path::PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
        })
        .unwrap_or_else(|_| directory.path().to_path_buf());
    let first = root.join("项目 空格 ' #100%");
    let second = root.join("next");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let shell = std::env::var("ComSpec").unwrap();
    let command = bootstrap(&shell, first.to_str()).unwrap();
    let mut child = Command::new("powershell.exe")
        .args(command.split_ascii_whitespace().skip(1))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(0x08000000)
        .spawn()
        .unwrap();
    let input = format!("chcp 65001 >nul\r\ncd /d \"{}\"\r\nexit\r\n", second.display());
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8_lossy(&output.stdout);
    for path in [&first, &second] {
        assert!(
            stdout.contains(&format!("\u{1b}]2;NEBULA|{}||", path.display())),
            "CMD did not report {path:?}: {stdout:?}"
        );
    }
}

/// 用真实 Windows PowerShell 和可用的 pwsh 执行集成，验证 cd 后的 OSC 而非文本形状。
#[cfg(windows)]
#[test]
fn native_powershell_prompt_reports_changed_directory_and_preserves_user_prompt() {
    use nebula_terminal::osc_cwd::{CwdSniffer, OscEvent};
    use std::os::windows::process::CommandExt as _;

    let directory = tempfile::tempdir().unwrap();
    let root = directory
        .path()
        .canonicalize()
        .map(|p| {
            let s = p.to_string_lossy();
            std::path::PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
        })
        .unwrap_or_else(|_| directory.path().to_path_buf());
    let first = root.join("项目 空格 ' #100%");
    let second = root.join("next");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let quote = |path: &std::path::Path| path.to_string_lossy().replace('\'', "''");
    let script = format!(
        r#"
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
function global:prompt {{ 'USER-PROMPT: {{0}} {{1}}' -f $global:?, $global:LASTEXITCODE }}
function global:PSConsoleHostReadLine {{ 'echo test' }}
{PROMPT}
Set-Location -LiteralPath '{}'
$global:LASTEXITCODE = 17
Write-Error 'expected failure' -ErrorAction Ignore
$rendered = prompt
[Console]::Write($rendered)
if ($global:LASTEXITCODE -ne 17) {{ exit 88 }}
function global:prompt {{ 'VENV-PROMPT> ' }}
if ((PSConsoleHostReadLine) -ne 'echo test') {{ exit 89 }}
Set-Location -LiteralPath '{}'
[Console]::Write((prompt))
if ((PSConsoleHostReadLine) -ne 'echo test') {{ exit 89 }}
"#,
        quote(&first),
        quote(&second)
    );
    let mut shells = vec![
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32/WindowsPowerShell/v1.0/powershell.exe"),
    ];
    if let Some(pwsh) = std::env::var_os("PEBREL_TEST_POWERSHELL") {
        shells.push(pwsh.into());
    }
    for shell in shells {
        let output = std::process::Command::new(&shell)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
                &encode_script(&script),
            ])
            .creation_flags(0x08000000)
            .output()
            .unwrap();
        assert!(output.status.success(), "{shell:?}: {}", String::from_utf8_lossy(&output.stderr));
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("USER-PROMPT: False 17"), "{shell:?}: {stdout:?}");
        assert!(stdout.contains("VENV-PROMPT> "), "replacement prompt must remain visible");
        let events = CwdSniffer::default().feed(stdout.as_bytes());
        let cwd: Vec<_> = events
            .iter()
            .filter_map(
                |(_, event)| {
                    if let OscEvent::Cwd(path) = event { Some(path.clone()) } else { None }
                },
            )
            .collect();
        assert_eq!(
            cwd,
            [&first, &second].map(|path| path.to_string_lossy().replace('\\', "/")),
            "{shell:?}: {stdout:?}"
        );
        assert!(
            events.iter().any(|(_, event)| *event == OscEvent::CommandDone { exit_code: Some(17) })
        );
        assert!(events.iter().any(|(_, event)| *event == OscEvent::CommandStart));
    }
}
