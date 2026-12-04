//! NVIDIA 只读采样；同一本机/SSH 查询协议，缺测不伪装为零占用。

use std::collections::BTreeSet;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt as _;

use super::Usage;

const BUDGET: Duration = Duration::from_secs(3);
// Windows 还要启动 CMD 和 PowerShell。首次识别时另外保留 POSIX 探测的预算。
const WINDOWS_BUDGET: Duration = Duration::from_secs(6);
const WINDOWS_INITIAL_BUDGET: Duration = BUDGET.saturating_add(WINDOWS_BUDGET);
const OUTPUT_LIMIT: usize = 64 * 1024;
// 型号放在末列，含逗号的名称不会扰乱前面的数值字段。
const QUERY: &str = "--query-gpu=index,uuid,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,power.limit,name";
const FORMAT: &str = "--format=csv,noheader,nounits";

/// UUID 保持每块卡的历史归属，不能用可能变化的枚举顺序串接曲线。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Device {
    pub index: u32,
    pub uuid: String,
    pub name: String,
    pub utilization: Option<f32>,
    pub memory: Option<Usage>,
    pub temperature: Option<f32>,
    pub power: Option<f32>,
    pub power_limit: Option<f32>,
}

/// UI 使用可翻译的错误类型，不回显驱动或远端的原始输出。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Error {
    MissingTool,
    PermissionDenied,
    DriverUnavailable,
    Unavailable,
    TimedOut,
    InvalidOutput,
}

/// 取消时显式移交回收任务；不能只发 kill 后把僵尸进程留给下一次查询。
struct QueryChild(Option<tokio::process::Child>);

impl Drop for QueryChild {
    /// 子进程正常退出时已经回收，未退出时先终止再由既有 runtime 等待回收。
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else { return };
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = child.start_kill();
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
    }
}

/// 一次查询只启动一个短命进程；取消 Future、超时和过量输出都回收该进程。
pub(crate) async fn sample_local() -> Result<Vec<Device>, Error> {
    let mut command = tokio::process::Command::new("nvidia-smi");
    command.args([QUERY, FORMAT]).env("LC_ALL", "C");
    crate::platform::process::hidden_tokio_command(&mut command);
    sample_command(command, BUDGET).await
}

/// 远端采集器随面板任务存活，缓存已成功的执行方式，不缓存 GPU 数值。
#[derive(Default)]
pub(crate) struct RemoteSampler {
    probe: super::remote_probe::Probe,
}

impl RemoteSampler {
    /// Windows 与 POSIX 都复用已认证连接，使用各自的有界预算；取消只关闭本次查询通道。
    pub async fn read(&mut self, destination: &str) -> Result<Vec<Device>, Error> {
        let unix = remote_script();
        let windows = windows_script();
        let text = self
            .probe
            .read(
                destination,
                super::remote_probe::Query {
                    unix: &unix,
                    windows: &windows,
                    fallback_marker: "PEBREL_GPU_NO_TOOL",
                    budget: BUDGET,
                    windows_budget: WINDOWS_BUDGET,
                    windows_initial_budget: WINDOWS_INITIAL_BUDGET,
                    limit: OUTPUT_LIMIT,
                },
            )
            .await
            .map_err(|error| match error {
                super::remote_probe::Error::TimedOut => Error::TimedOut,
                super::remote_probe::Error::Unavailable(_) => Error::Unavailable,
            })?;
        parse(&text)
    }
}

/// 只插入编译期查询参数；系统路径由远端 Windows 本机 API 查找。
fn windows_script() -> String {
    format!("$pebrelArguments = @('{QUERY}', '{FORMAT}')\n{}", include_str!("gpu/windows.ps1"))
}

/// 探测脚本仅含固定查询参数，主机名、路径和终端内容不会插入命令。
fn remote_script() -> String {
    format!(
        r#"LC_ALL=C
export LC_ALL
if ! command -v nvidia-smi >/dev/null 2>&1; then
    printf 'PEBREL_GPU_NO_TOOL\n'
    exit 0
fi
output=$(nvidia-smi '{QUERY}' '{FORMAT}' 2>/dev/null)
status=$?
case "$status" in
    0) printf '%s\n' "$output" ;;
    6) printf 'PEBREL_GPU_NO_DEVICES\n' ;;
    *) printf 'PEBREL_GPU_ERROR_%s\n' "$status" ;;
esac
"#
    )
}

/// 管道读取和退出等待共享时限；上限检查在等待子进程退出之前进行。
async fn sample_command(
    mut command: tokio::process::Command,
    budget: Duration,
) -> Result<Vec<Device>, Error> {
    tokio::time::timeout(budget, async {
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    Error::MissingTool
                } else if error.kind() == std::io::ErrorKind::PermissionDenied {
                    Error::PermissionDenied
                } else {
                    Error::Unavailable
                }
            })?;
        let mut owner = QueryChild(Some(child));
        let child = owner.0.as_mut().ok_or(Error::Unavailable)?;
        let mut output = Vec::new();
        child
            .stdout
            .take()
            .ok_or(Error::Unavailable)?
            .take(OUTPUT_LIMIT as u64 + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| Error::Unavailable)?;
        if output.len() > OUTPUT_LIMIT {
            return Err(Error::InvalidOutput);
        }
        let status = child.wait().await.map_err(|_| Error::Unavailable)?;
        if status.code() == Some(6) {
            return Ok(Vec::new());
        }
        if !status.success() {
            return Err(status.code().map(query_error).unwrap_or(Error::Unavailable));
        }
        parse(std::str::from_utf8(&output).map_err(|_| Error::InvalidOutput)?)
    })
    .await
    .map_err(|_| Error::TimedOut)?
}

/// 不支持的字段保持 None；无穷、越界和格式损坏应拒绝整帧。
fn number(value: &str, maximum: f32) -> Result<Option<f32>, Error> {
    if matches!(value, "N/A" | "[N/A]" | "[Not Supported]" | "[Not Found]") {
        return Ok(None);
    }
    let number: f32 = value.parse().map_err(|_| Error::InvalidOutput)?;
    if !number.is_finite() || !(0.0..=maximum).contains(&number) {
        return Err(Error::InvalidOutput);
    }
    Ok(Some(number))
}

/// 显存由 MiB 转字节时显式检查溢出，避免截断或饱和后显示错误容量。
fn memory(value: &str) -> Result<Option<u64>, Error> {
    if number(value, f32::MAX)?.is_none() {
        return Ok(None);
    }
    value
        .parse::<u64>()
        .ok()
        .and_then(|mib| mib.checked_mul(1024 * 1024))
        .map(Some)
        .ok_or(Error::InvalidOutput)
}

/// NVIDIA 文档中的退出码同时用于本机和远端采集，避免两套错误含义。
fn query_error(code: i32) -> Error {
    match code {
        4 => Error::PermissionDenied,
        9 | 12 | 13 => Error::DriverUnavailable,
        _ => Error::Unavailable,
    }
}

/// 有界 CSV 只接收完整设备记录；重复 UUID/索引和多余协议文本均不能混入图表。
fn parse(text: &str) -> Result<Vec<Device>, Error> {
    if text.len() > OUTPUT_LIMIT {
        return Err(Error::InvalidOutput);
    }
    match text.trim() {
        "PEBREL_GPU_NO_TOOL" => return Err(Error::MissingTool),
        "PEBREL_GPU_NO_DEVICES" | "" => return Ok(Vec::new()),
        "PEBREL_GPU_TIMEOUT" => return Err(Error::TimedOut),
        "PEBREL_GPU_QUERY_FAILED" => return Err(Error::Unavailable),
        _ => {},
    }
    if let Some(code) = text.trim().strip_prefix("PEBREL_GPU_ERROR_") {
        return Err(query_error(code.parse().map_err(|_| Error::InvalidOutput)?));
    }
    let mut devices = Vec::new();
    let mut uuids = BTreeSet::new();
    let mut indices = BTreeSet::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if devices.len() >= 128 {
            return Err(Error::InvalidOutput);
        }
        let fields: Vec<_> = line.splitn(9, ',').map(str::trim).collect();
        if fields.len() != 9 {
            return Err(Error::InvalidOutput);
        }
        let index: u32 = fields[0].parse().map_err(|_| Error::InvalidOutput)?;
        let uuid = fields[1];
        let name = fields[8].trim_matches('"').replace("\"\"", "\"");
        if !uuid.starts_with("GPU-")
            || uuid.len() > 128
            || uuid.chars().any(char::is_control)
            || name.is_empty()
            || name.len() > 512
            || name.chars().any(char::is_control)
            || !uuids.insert(uuid.to_owned())
            || !indices.insert(index)
        {
            return Err(Error::InvalidOutput);
        }
        let memory = match (memory(fields[3])?, memory(fields[4])?) {
            (Some(used), Some(total)) if total > 0 && used <= total => Some(Usage { used, total }),
            (Some(_), Some(_)) => return Err(Error::InvalidOutput),
            _ => None,
        };
        devices.push(Device {
            index,
            uuid: uuid.to_owned(),
            name,
            utilization: number(fields[2], 100.0)?,
            memory,
            temperature: number(fields[5], 1000.0)?,
            power: number(fields[6], 100_000.0)?,
            power_limit: number(fields[7], 100_000.0)?,
        });
    }
    Ok(devices)
}

#[cfg(test)]
mod tests;
