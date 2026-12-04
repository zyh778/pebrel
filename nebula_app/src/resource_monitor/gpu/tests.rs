use super::*;

const CARD: &str = "0, GPU-one, 18, 1084, 24564, 34, 22.12, 450.00, NVIDIA GeForce RTX 4090";

/// 多卡和名称中的逗号保留；单位明确换算为字节。
#[test]
fn parses_multiple_devices_and_optional_sensors() {
    let text = format!(
        "{CARD}\n1, GPU-two, N/A, N/A, 8192, [Not Supported], N/A, 200, \"NVIDIA, second GPU\"\n"
    );
    let devices = parse(&text).unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(
        devices[0].memory,
        Some(Usage { used: 1084 * 1024 * 1024, total: 24564 * 1024 * 1024 })
    );
    assert_eq!(devices[0].utilization, Some(18.0));
    assert_eq!(devices[0].temperature, Some(34.0));
    assert_eq!(devices[0].power, Some(22.12));
    assert_eq!(devices[1].utilization, None);
    assert_eq!(devices[1].memory, None);
    assert_eq!(devices[1].temperature, None);
    assert_eq!(devices[1].name, "NVIDIA, second GPU");
}

/// 实测零值与缺测不同；没有设备和没有工具也必须分开表达。
#[test]
fn zero_unknown_and_empty_are_distinct() {
    let devices = parse(&CARD.replace(", 18,", ", 0,")).unwrap();
    assert_eq!(devices[0].utilization, Some(0.0));
    assert_eq!(parse("PEBREL_GPU_NO_TOOL"), Err(Error::MissingTool));
    assert_eq!(parse("PEBREL_GPU_NO_DEVICES").unwrap(), vec![]);
    assert!(parse("").unwrap().is_empty());
}

/// 权限、驱动、无设备、缺少工具与超时使用明确状态，不能全部归为临时不可读。
#[test]
fn query_failures_preserve_their_actionable_reason() {
    for code in [4, 9, 12, 13, 15] {
        assert_eq!(parse(&format!("PEBREL_GPU_ERROR_{code}\r\n")), Err(query_error(code)));
    }
    assert_eq!(parse("PEBREL_GPU_ERROR_4"), Err(Error::PermissionDenied));
    assert_eq!(parse("PEBREL_GPU_ERROR_9"), Err(Error::DriverUnavailable));
    assert_eq!(parse("PEBREL_GPU_TIMEOUT"), Err(Error::TimedOut));
    assert_eq!(parse("PEBREL_GPU_QUERY_FAILED"), Err(Error::Unavailable));
    assert_eq!(parse("PEBREL_GPU_ERROR_invalid"), Err(Error::InvalidOutput));
}

/// Windows 的 SSH PATH 缺少工具时，PowerShell 与 CMD 中转都能从驱动目录找到它。
#[cfg(windows)]
#[test]
fn native_windows_gpu_query_does_not_require_the_tool_in_path() {
    crate::ssh_session::runtime().unwrap().block_on(async {
        let script =
            format!("function global:Get-Command {{ return $null }}\n{}", windows_script());
        for through_cmd in [false, true] {
            let shell = if through_cmd {
                std::path::PathBuf::from(std::env::var_os("ComSpec").unwrap())
            } else {
                std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                    .join("System32/WindowsPowerShell/v1.0/powershell.exe")
            };
            let mut command = tokio::process::Command::new(shell);
            if through_cmd {
                let script = super::super::remote_probe::windows_command(&script);
                assert!(script.len() < 8100);
                command.args(["/D", "/S", "/C", &script]);
            } else {
                command.args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-EncodedCommand",
                    &crate::ssh_session::encode_powershell_script(&script),
                ]);
            }
            command
                .env_remove("PSModulePath")
                .creation_flags(crate::platform::process::CREATE_NO_WINDOW);
            // 使用生产环境的 Windows 预算，保留超时失败，覆盖启动两层 Shell 的路径。
            let result = sample_command(command, WINDOWS_BUDGET).await;
            match result {
                Ok(devices) => println!(
                    "native Windows GPU query (cmd={through_cmd}): {} devices",
                    devices.len()
                ),
                Err(Error::MissingTool | Error::DriverUnavailable | Error::PermissionDenied) => {
                    println!(
                        "native Windows GPU query (cmd={through_cmd}): hardware or driver access unavailable"
                    );
                },
                Err(error) => {
                    panic!(
                        "Windows GPU query (cmd={through_cmd}) did not produce a recognized result: {error:?}"
                    )
                },
            }
        }
    });
}

/// 坏帧不能成为合法图表，包括 NaN、越界、溢出、重复身份和驱动错误文本。
#[test]
fn rejects_invalid_fields_and_unbounded_output() {
    for text in [
        CARD.replace(", 18,", ", NaN,"),
        CARD.replace(", 18,", ", 101,"),
        CARD.replace(", 18,", ", -1,"),
        CARD.replace(", 1084,", ", 18446744073709551615,"),
        CARD.replace(", 1084,", ", 99999,"),
        CARD.replace("GPU-one", "N/A"),
        CARD.replace("NVIDIA GeForce RTX 4090", ""),
        format!("{CARD}\n{CARD}"),
        CARD.repeat(1024),
        "NVIDIA-SMI has failed".into(),
        "0, GPU-one, 0".into(),
    ] {
        assert_eq!(parse(&text), Err(Error::InvalidOutput), "accepted {text:.120}");
    }
}

/// 进程启动失败有独立结果，不要求测试环境安装驱动。
#[test]
fn missing_local_executable_is_reported() {
    crate::ssh_session::runtime().unwrap().block_on(async {
        let command = tokio::process::Command::new("pebrel-test-missing-nvidia-smi");
        assert_eq!(sample_command(command, BUDGET).await, Err(Error::MissingTool));
    });
}

/// 用真实 shell 跑同一份 SSH 脚本，验证工具发现和无设备退出码。
#[cfg(unix)]
#[test]
fn remote_script_distinguishes_no_tool_no_device_and_driver_failure() {
    use std::os::unix::fs::PermissionsExt as _;
    crate::ssh_session::runtime().unwrap().block_on(async {
        let directory = tempfile::tempdir().unwrap();
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", &remote_script()]).env("PATH", directory.path());
        assert_eq!(sample_command(command, BUDGET).await, Err(Error::MissingTool));
        let tool = directory.path().join("nvidia-smi");
        for (output, status, expected) in [
            (CARD, 0, parse(CARD)),
            ("No devices were found", 6, Ok(vec![])),
            ("driver failure", 9, Err(Error::DriverUnavailable)),
        ] {
            std::fs::write(&tool, format!("#!/bin/sh\nprintf '%s\\n' '{output}'\nexit {status}\n"))
                .unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
            let mut command = tokio::process::Command::new("/bin/sh");
            command.args(["-c", &remote_script()]).env("PATH", directory.path());
            assert_eq!(sample_command(command, BUDGET).await, expected);
        }
    });
}

/// 超时与取消都应回收查询进程；输出超限也不等待卡住的程序。
#[cfg(target_os = "linux")]
#[test]
fn timeout_cancellation_and_output_limit_reap_owned_processes() {
    crate::ssh_session::runtime().unwrap().block_on(async {
        let mut slow = tokio::process::Command::new("/bin/sleep");
        slow.arg("20");
        assert_eq!(sample_command(slow, Duration::from_millis(80)).await, Err(Error::TimedOut));
        let directory = tempfile::tempdir().unwrap();
        let pid_path = directory.path().join("pid");
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", "echo $$ > \"$1\"; exec /bin/sleep 20", "probe"]).arg(&pid_path);
        let task = tokio::spawn(sample_command(command, BUDGET));
        for _ in 0..100 {
            if pid_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let pid = std::fs::read_to_string(pid_path).unwrap();
        let proc = std::path::PathBuf::from(format!("/proc/{}", pid.trim()));
        assert!(proc.exists());
        task.abort();
        let _ = task.await;
        for _ in 0..100 {
            if !proc.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!proc.exists(), "cancelled GPU query must not leave a process");
        let mut command = tokio::process::Command::new("/usr/bin/yes");
        command.arg("0123456789");
        assert_eq!(sample_command(command, BUDGET).await, Err(Error::InvalidOutput));
    });
}
