# 2.4.0 只交付 x64 macOS：托管 arm64 runner 抢不到机器

## Status

Implemented for the 2.4.0 release window; restore the full matrix when the arm64 macOS
pool serves jobs again.

## Context

发布 v2.4.0 需要一轮全绿的原生矩阵。`macos-26`（GitHub 托管 arm64 macOS）连续三天
拿不到 runner：12-03 的两轮在排队约 40 分钟后取消，12-04 的两轮在排队 15 分 01 秒后
取消，`runner_name` 为空、已执行步骤为 0；同批 `macos-26-intel` 秒级拿到机器并跑完。
12-01 的 2.3.0 发布里 `macos-26` 还是正常的（runner `GitHub Actions 1000000345`），
所以这是容量/供给问题，不是矩阵写错或脚本错误。

`release.yml` 的 publish 门是 `needs.native-tests.result == 'success'`，而 macOS arm64 的
DMG 也由同一个 `macos-26` 标签构建；也就是说只要拿不到 arm64 机器，这个版本既过不了
门，也产不出 arm64 包。

## Evidence

- 本仓库 run 47311386227：attempt 1 `09:58:18Z → 10:13:19Z`，attempt 2
  `10:44:32Z → 10:59:33Z`，两次都是 `cancelled`、零步骤、无 runner。
- 12-03 的 run 47066378113 与 47066378176 同样是 `macos-26` 排队后取消。
- 公开同类事件：[actions/runner#4833](https://github.com/actions/runner/issues/4833)
  记录的正是「15 分钟拿不到 runner 即 `cancelled`、无日志」；报告者把标签换成
  `macos-15` 也失败，说明换标签不解决供给。
- 本地契约测试与 `validate_notes`/`validate_changelog` 在改动后全部通过。

## Decision

- `scripts/ci_plan.py` 的 `PLATFORMS` 暂时移除 `macos-26`，原生矩阵与必需的 check
  名称随之少一项；注释里写明恢复条件。
- `.github/workflows/release.yml` 的 macOS 构建矩阵只保留 `macos-26-intel`。
- `scripts/stable_release.py` 的 `expected_asset_names` 对 2.4.0 不再要求
  `macos-arm64-preview.dmg`（沿用 1.9.0/1.9.1 版本特例的写法），其余版本不变。
- 发布说明与 CHANGELOG 的 2.4.0 资产清单同步去掉 arm64 DMG，并明确写出原因与
  Rosetta 2 替代路径。

## Rejected alternatives

- 继续等：12-03 起连续失败，发布窗口内不可控。
- 把矩阵标签换成 `macos-15`：公开报告里同样抢不到机器，而且要改 workflow、重跑全矩阵。
- 绕过 `release.yml` 手工发 Release：会跳过仓库自己的验证链（资产哈希、产物校验、
  tag/commit 一致性），代价高于少一个架构。

## Consequences

- 2.4.0 的 macOS 只有 x64 DMG；Apple Silicon 用户需要 Rosetta 2。
- 依赖「`Tests (macos-26)`」作为必需检查的分支保护需要维护者确认；如果它仍在必需
  列表里，PR 会一直等一个不会出现的检查。
- 这次改动只影响发布窗口；产品代码未变。

## Validation

- `python3 -m unittest scripts.tests.test_ci_plan scripts.tests.test_stable_release
  scripts.tests.test_ci_native_tests`：57 项全通过。
- `validate_notes('docs/release-notes/v2.4.0.md', '2.4.0')` 与
  `validate_changelog('CHANGELOG.md', '2.4.0')` 通过；资产清单 13 项，无 arm64 DMG。
- 发布后的真实验证属于 `release.yml` 的 aggregate/publish 步骤，本轮尚未执行。

## Supersedes

None

## Revisit when

`macos-26` 能稳定拿到 runner：把平台放回 `PLATFORMS`、恢复 `release.yml` 的 arm64
矩阵项、删除 `stable_release.py` 的 2.4.0 特例、恢复发布说明与 CHANGELOG 的 arm64
资产行，并删除对应回归用例。
