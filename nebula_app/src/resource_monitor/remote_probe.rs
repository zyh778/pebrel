//! 监控查询只复用已认证连接；采集方式随面板采样器存活，避免每帧重新探测。

use std::time::Duration;

#[derive(Clone, Copy)]
enum Platform {
    Posix,
    Windows,
}

/// 两类监控共用传输与取消规则，采集命令和预算仍由对应领域定义。
pub(super) struct Query<'a> {
    pub unix: &'a str,
    pub windows: &'a str,
    pub fallback_marker: &'a str,
    pub budget: Duration,
    pub windows_budget: Duration,
    pub windows_initial_budget: Duration,
    pub limit: usize,
}

#[derive(Debug)]
pub(super) enum Error {
    TimedOut,
    Unavailable(String),
}

#[derive(Default)]
pub(super) struct Probe {
    platform: Option<Platform>,
}

impl Probe {
    /// 健康 Linux 查询维持单次 exec；Windows 仅在首次失败后切换到固定 PowerShell 查询。
    pub fn read<'a>(
        &'a mut self,
        destination: &'a str,
        query: Query<'a>,
    ) -> impl Future<Output = Result<String, Error>> + Send + 'a {
        async move {
            let budget = match self.platform {
                None => query.windows_initial_budget,
                Some(Platform::Windows) => query.windows_budget,
                Some(Platform::Posix) => query.budget,
            };
            let result = tokio::time::timeout(budget, self.read_inner(destination, &query)).await;
            let result = match result {
                Ok(result) => result,
                Err(_) => Err(Error::TimedOut),
            };
            if result.is_err() {
                // 连接重建或执行环境变化后允许重新识别，不保留失效的系统判断。
                self.platform = None;
            }
            result
        }
    }

    /// 缺少工具/不支持的平台标记也允许尝试 Windows；失败时保留原来可识别的状态。
    async fn read_inner(&mut self, destination: &str, query: &Query<'_>) -> Result<String, Error> {
        match self.platform {
            Some(Platform::Posix) => {
                return collect(destination, query, Platform::Posix, query.budget).await;
            },
            Some(Platform::Windows) => {
                return collect(destination, query, Platform::Windows, query.windows_budget).await;
            },
            None => {},
        }
        let started = tokio::time::Instant::now();
        let unix = collect(destination, query, Platform::Posix, query.budget).await;
        if unix.as_ref().is_ok_and(|text| text.trim() != query.fallback_marker) {
            self.platform = Some(Platform::Posix);
            return unix;
        }
        let remaining = query.windows_initial_budget.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return unix;
        }
        match collect(destination, query, Platform::Windows, remaining).await {
            Ok(text) => {
                self.platform = Some(Platform::Windows);
                Ok(text)
            },
            Err(Error::TimedOut) => Err(Error::TimedOut),
            Err(Error::Unavailable(message)) if message == "completion_output_limit" => {
                Err(Error::Unavailable(message))
            },
            Err(error) => match unix {
                Ok(text) => {
                    self.platform = Some(Platform::Posix);
                    Ok(text)
                },
                Err(Error::TimedOut) => Err(Error::TimedOut),
                Err(_) => Err(error),
            },
        }
    }
}

/// 查询通过独立的有界 SSH channel 执行，永不写入交互终端或触发重新认证。
async fn collect(
    destination: &str,
    query: &Query<'_>,
    platform: Platform,
    budget: Duration,
) -> Result<String, Error> {
    let command;
    let (program, input) = match platform {
        Platform::Posix => ("sh -s", query.unix.as_bytes()),
        Platform::Windows => {
            command = windows_command(query.windows);
            (command.as_str(), &[][..])
        },
    };
    crate::ssh_session::exec_capture_connected(destination, program, input, budget, query.limit)
        .await
        .map_err(|error| {
            let message = error.to_string();
            if matches!(message.as_str(), "connected_probe_timeout" | "completion_query_timeout") {
                Error::TimedOut
            } else {
                Error::Unavailable(message)
            }
        })
}

/// 仅压缩这两份无 here-string 的固定采集模板，避免 CMD 的 8191 字符命令行限制。
/// 保留代码换行，源码中的中文注释和可读排版不受影响，也不处理用户输入脚本。
pub(super) fn windows_command(script: &str) -> String {
    let compact = script
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand {}",
        crate::ssh_session::encode_powershell_script(&compact),
    )
}
