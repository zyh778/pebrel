//! 算法开发与系统诊断模板及其内置分类；分类只用于界面导航，不写入用户分组。
use super::{CommandPlatform, SavedCommand, UiLanguage};
use crate::i18n::Message;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Category {
    Algorithm,
    Conda,
    Gpu,
    System,
    DiskNetwork,
    Docker,
    Git,
}

impl Category {
    pub(crate) const ALL: [Self; 7] = [
        Self::Algorithm,
        Self::Conda,
        Self::Gpu,
        Self::System,
        Self::DiskNetwork,
        Self::Docker,
        Self::Git,
    ];

    /// 虚拟分类目录使用独立命名空间，不与用户的持久化分组混用。
    pub(crate) fn group_id(self) -> &'static str {
        match self {
            Self::Algorithm => "builtin-category:algorithm",
            Self::Conda => "builtin-category:conda",
            Self::Gpu => "builtin-category:gpu",
            Self::System => "builtin-category:system",
            Self::DiskNetwork => "builtin-category:disk_network",
            Self::Docker => "builtin-category:docker",
            Self::Git => "builtin-category:git",
        }
    }

    /// 仅解析本次注册的目录，未知字符串不能成为有效的内置分类。
    pub(crate) fn from_group_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|category| category.group_id() == id)
    }

    /// 分类标题使用静态词典；缺少翻译的语言沿用统一英文回退。
    pub(crate) fn name(self, language: UiLanguage) -> &'static str {
        language.text(match self {
            Self::Algorithm => Message::CommandsCategoryAlgorithm,
            Self::Conda => Message::CommandsCategoryConda,
            Self::Gpu => Message::CommandsCategoryGpu,
            Self::System => Message::CommandsCategorySystem,
            Self::DiskNetwork => Message::CommandsCategoryDiskNetwork,
            Self::Docker => Message::CommandsCategoryDocker,
            Self::Git => Message::CommandsCategoryGit,
        })
    }

    /// 稳定命令 ID 的前缀定义用途，不改变既有命令的用户分组或删除记录。
    pub(crate) fn for_command(id: &str) -> Option<Self> {
        match id.strip_prefix("builtin:")?.split('_').next()? {
            "python" | "pip" | "uv" => Some(Self::Algorithm),
            "conda" => Some(Self::Conda),
            "gpu" => Some(Self::Gpu),
            "monitor" => Some(Self::System),
            "disk" | "network" => Some(Self::DiskNetwork),
            "docker" | "compose" => Some(Self::Docker),
            "git" => Some(Self::Git),
            _ => None,
        }
    }
}

type Recipe = (&'static str, Message, &'static str);

// 各平台共用的环境、算法和开发模板；示例文件与环境名由用户运行前确认。
const COMMON: &[Recipe] = &[
    ("conda_list", Message::CommandsBuiltinCondaList, "conda env list"),
    ("conda_activate", Message::CommandsBuiltinCondaActivate, "conda activate dev"),
    ("conda_deactivate", Message::CommandsBuiltinCondaDeactivate, "conda deactivate"),
    ("conda_packages", Message::CommandsBuiltinCondaPackages, "conda list"),
    (
        "conda_install",
        Message::CommandsBuiltinCondaInstall,
        "conda install numpy scipy pandas scikit-learn matplotlib tqdm",
    ),
    ("conda_clone", Message::CommandsBuiltinCondaClone, "conda create -n dev_clone --clone dev"),
    ("conda_run", Message::CommandsBuiltinCondaRun, "conda run -n dev python --version"),
    (
        "python_info",
        Message::CommandsBuiltinPythonInfo,
        "python -c \"import sys; print(sys.executable); print(sys.version)\"",
    ),
    ("python_packages", Message::CommandsBuiltinPythonPackages, "python -m pip list"),
    (
        "python_dependencies_check",
        Message::CommandsBuiltinPythonDependenciesCheck,
        "python -m pip check",
    ),
    (
        "pip_install",
        Message::CommandsBuiltinPipInstall,
        "python -m pip install -r requirements.txt",
    ),
    (
        "python_science_versions",
        Message::CommandsBuiltinPythonScienceVersions,
        "python -c \"import numpy, scipy, pandas, sklearn; print(numpy.__version__, scipy.__version__, pandas.__version__, sklearn.__version__)\"",
    ),
    (
        "python_profile",
        Message::CommandsBuiltinPythonProfile,
        "python -m cProfile -s cumulative train.py",
    ),
    (
        "python_timeit",
        Message::CommandsBuiltinPythonTimeit,
        "python -m timeit \"sum(range(10000))\"",
    ),
    ("python_test", Message::CommandsBuiltinPythonTest, "python -m pytest -q"),
    (
        "gpu_torch_check",
        Message::CommandsBuiltinGpuTorchCheck,
        "python -c \"import torch; print(torch.__version__); print(torch.version.cuda); print(torch.cuda.is_available()); print(torch.cuda.device_count())\"",
    ),
    ("gpu_torch_env", Message::CommandsBuiltinGpuTorchEnv, "python -m torch.utils.collect_env"),
    (
        "gpu_bottleneck",
        Message::CommandsBuiltinGpuBottleneck,
        "python -m torch.utils.bottleneck train.py",
    ),
    ("docker_ps", Message::CommandsBuiltinDockerPs, "docker ps -a"),
    ("docker_images", Message::CommandsBuiltinDockerImages, "docker images"),
    ("git_status", Message::CommandsBuiltinGitStatus, "git status --short --branch"),
    ("git_diff", Message::CommandsBuiltinGitDiff, "git diff"),
    ("git_log", Message::CommandsBuiltinGitLog, "git log --oneline --graph --decorate -20"),
    // Git 工作流模板只填入输入框；路径、分支与提交占位值由用户确认后执行。
    ("git_diff_staged", Message::CommandsBuiltinGitDiffStaged, "git diff --cached"),
    ("git_diff_stat", Message::CommandsBuiltinGitDiffStat, "git diff --stat"),
    ("git_show", Message::CommandsBuiltinGitShow, "git show --stat HEAD"),
    ("git_stage_file", Message::CommandsBuiltinGitStageFile, "git add -- path/to/file"),
    ("git_stage_patch", Message::CommandsBuiltinGitStagePatch, "git add --patch"),
    ("git_unstage", Message::CommandsBuiltinGitUnstage, "git restore --staged -- path/to/file"),
    ("git_commit", Message::CommandsBuiltinGitCommit, "git commit -m \"Describe the change\""),
    ("git_branches", Message::CommandsBuiltinGitBranches, "git branch -avv"),
    ("git_branch", Message::CommandsBuiltinGitBranch, "git switch -c feature/my-feature"),
    ("git_switch", Message::CommandsBuiltinGitSwitch, "git switch main"),
    (
        "git_track_branch",
        Message::CommandsBuiltinGitTrackBranch,
        "git switch --track origin/feature/my-feature",
    ),
    ("git_merge", Message::CommandsBuiltinGitMerge, "git merge --no-ff feature/my-feature"),
    ("git_rebase", Message::CommandsBuiltinGitRebase, "git rebase main"),
    ("git_conflicts", Message::CommandsBuiltinGitConflicts, "git diff --name-only --diff-filter=U"),
    ("git_remote", Message::CommandsBuiltinGitRemote, "git remote -v"),
    ("git_fetch", Message::CommandsBuiltinGitFetch, "git fetch --prune origin"),
    ("git_pull", Message::CommandsBuiltinGitPull, "git pull --ff-only"),
    ("git_push", Message::CommandsBuiltinGitPush, "git push -u origin HEAD"),
    ("git_stash", Message::CommandsBuiltinGitStash, "git stash push -u -m \"work in progress\""),
    ("git_stash_list", Message::CommandsBuiltinGitStashList, "git stash list"),
    (
        "git_stash_show",
        Message::CommandsBuiltinGitStashShow,
        "git stash show --patch \"stash@{0}\"",
    ),
    ("git_stash_apply", Message::CommandsBuiltinGitStashApply, "git stash apply \"stash@{0}\""),
    ("git_reflog", Message::CommandsBuiltinGitReflog, "git reflog --date=local -20"),
    ("git_blame", Message::CommandsBuiltinGitBlame, "git blame -- path/to/file"),
    ("git_cherry_pick", Message::CommandsBuiltinGitCherryPick, "git cherry-pick commit_hash"),
    ("git_revert", Message::CommandsBuiltinGitRevert, "git revert commit_hash"),
    ("git_tags", Message::CommandsBuiltinGitTags, "git tag --list"),
    ("git_worktrees", Message::CommandsBuiltinGitWorktrees, "git worktree list"),
    (
        "git_worktree_add",
        Message::CommandsBuiltinGitWorktreeAdd,
        "git worktree add -b feature/my-feature ../project-feature",
    ),
    ("git_repo_root", Message::CommandsBuiltinGitRepoRoot, "git rev-parse --show-toplevel"),
    ("git_ignore", Message::CommandsBuiltinGitIgnore, "git check-ignore -v -- path/to/file"),
    (
        "git_clone",
        Message::CommandsBuiltinGitClone,
        "git clone https://github.com/owner/repository.git",
    ),
    ("git_init", Message::CommandsBuiltinGitInit, "git init"),
];

const POSIX: &[Recipe] = &[
    ("monitor_cpu", Message::CommandsBuiltinMonitorCpu, "top"),
    ("monitor_memory", Message::CommandsBuiltinMonitorMemory, "free -h"),
    (
        "monitor_processes",
        Message::CommandsBuiltinMonitorProcesses,
        "ps -eo pid,ppid,pcpu,pmem,etime,comm --sort=-pcpu",
    ),
    ("monitor_system", Message::CommandsBuiltinMonitorSystem, "uname -a"),
    ("monitor_vmstat", Message::CommandsBuiltinMonitorVmstat, "vmstat 1"),
    ("disk_usage", Message::CommandsBuiltinDiskUsage, "df -h"),
    ("disk_directory", Message::CommandsBuiltinDiskDirectory, "du -sh ."),
    ("network_listen", Message::CommandsBuiltinNetworkListen, "ss -lntup"),
    ("network_addresses", Message::CommandsBuiltinNetworkAddresses, "ip -br address"),
    ("network_ping", Message::CommandsBuiltinNetworkPing, "ping -c 4 example.com"),
];

const MAC: &[Recipe] = &[
    ("monitor_cpu", Message::CommandsBuiltinMonitorCpu, "top -o cpu"),
    ("monitor_memory", Message::CommandsBuiltinMonitorMemory, "vm_stat"),
    ("monitor_processes", Message::CommandsBuiltinMonitorProcesses, "ps aux"),
    ("monitor_system", Message::CommandsBuiltinMonitorSystem, "sw_vers"),
    ("monitor_vmstat", Message::CommandsBuiltinMonitorVmstat, "vm_stat 1"),
    ("disk_usage", Message::CommandsBuiltinDiskUsage, "df -h"),
    ("disk_directory", Message::CommandsBuiltinDiskDirectory, "du -sh ."),
    ("network_listen", Message::CommandsBuiltinNetworkListen, "lsof -nP -iTCP -sTCP:LISTEN"),
    ("network_addresses", Message::CommandsBuiltinNetworkAddresses, "ifconfig -a"),
    ("network_ping", Message::CommandsBuiltinNetworkPing, "ping -c 4 example.com"),
];

const WINDOWS: &[Recipe] = &[
    (
        "monitor_cpu",
        Message::CommandsBuiltinMonitorCpu,
        "powershell -NoProfile -Command \"Get-Process | Sort-Object CPU -Descending | Select-Object -First 15 Id,ProcessName,CPU,WorkingSet\"",
    ),
    (
        "monitor_memory",
        Message::CommandsBuiltinMonitorMemory,
        "powershell -NoProfile -Command \"Get-CimInstance Win32_OperatingSystem | Select-Object TotalVisibleMemorySize,FreePhysicalMemory\"",
    ),
    ("monitor_processes", Message::CommandsBuiltinMonitorProcesses, "tasklist"),
    ("monitor_system", Message::CommandsBuiltinMonitorSystem, "systeminfo"),
    (
        "disk_usage",
        Message::CommandsBuiltinDiskUsage,
        "powershell -NoProfile -Command \"Get-PSDrive -PSProvider FileSystem\"",
    ),
    (
        "disk_directory",
        Message::CommandsBuiltinDiskDirectory,
        "powershell -NoProfile -Command \"Get-ChildItem -File -Recurse | Measure-Object -Property Length -Sum\"",
    ),
    (
        "network_listen",
        Message::CommandsBuiltinNetworkListen,
        "powershell -NoProfile -Command \"Get-NetTCPConnection -State Listen | Select-Object LocalAddress,LocalPort,OwningProcess\"",
    ),
    ("network_addresses", Message::CommandsBuiltinNetworkAddresses, "ipconfig"),
    ("network_ping", Message::CommandsBuiltinNetworkPing, "ping -n 4 example.com"),
];

// NVIDIA 工具不在 macOS 展示；进程采样与多卡训练模板仅提供给 Linux。
const NVIDIA: &[Recipe] = &[
    ("gpu_status", Message::CommandsBuiltinGpuStatus, "nvidia-smi"),
    ("gpu_watch", Message::CommandsBuiltinGpuWatch, "nvidia-smi -l 1"),
    (
        "gpu_metrics",
        Message::CommandsBuiltinGpuMetrics,
        "nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu --format=csv -l 1",
    ),
    ("gpu_nvcc", Message::CommandsBuiltinGpuNvcc, "nvcc --version"),
];

const LINUX_TRAINING: &[Recipe] = &[
    ("gpu_processes", Message::CommandsBuiltinGpuProcesses, "nvidia-smi pmon -s um -d 1"),
    (
        "gpu_distributed",
        Message::CommandsBuiltinGpuDistributed,
        "torchrun --standalone --nnodes=1 --nproc-per-node=2 train.py",
    ),
];

/// 按目标终端的平台生成模板，所有新命令都只插入，不自动按 Enter 执行。
pub(super) fn commands(language: UiLanguage, platform: CommandPlatform) -> Vec<SavedCommand> {
    let native = match platform {
        CommandPlatform::Windows => WINDOWS,
        CommandPlatform::Mac => MAC,
        CommandPlatform::Posix => POSIX,
    };
    COMMON
        .iter()
        .chain(native)
        .chain(if platform == CommandPlatform::Mac { &[][..] } else { NVIDIA })
        .chain(if platform == CommandPlatform::Posix { LINUX_TRAINING } else { &[][..] })
        .map(|(id, name, command)| SavedCommand {
            id: format!("builtin:{id}"),
            name: language.text(*name).into(),
            command: (*command).into(),
            append_enter: false,
        })
        .collect()
}
