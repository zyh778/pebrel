# Native Linux ARM64 release packages alongside x64

## Status

Accepted (2026-11-30).

## Context

Stable releases already ship native `x64` and `arm64` installers/archives on Windows (`.exe`, `.zip`) and macOS (`.dmg`), plus multi-ABI Android packages, while Linux release packaging in `scripts/package-linux.sh`, `scripts/stable_release.py`, and `.github/workflows/release.yml` only produced `x86_64` (`linux-x64`) `.AppImage`, `.deb`, and `.tar.gz` artifacts. Users running ARM64 Linux desktops and servers need native `arm64` `.deb`, `.AppImage`, and `.tar.gz` assets verified to the same standard.

## Evidence

- `.github/workflows/android-release.yml` already runs native `aarch64` Linux workloads on GitHub-hosted `ubuntu-24.04-arm` runners.
- Pinned `linuxdeploy` release `1-alpha-20251107-1` publishes an official `linuxdeploy-aarch64.AppImage` binary alongside `linuxdeploy-x86_64.AppImage`.
- [`scripts/stable_release.py`](../../../scripts/stable_release.py) gates new platform assets by `version_parts` so historical release manifests (`< 2.3.0`) remain byte-for-byte reproducible in unit tests.

## Decision

1. Parameterize [`scripts/package-linux.sh`](../../../scripts/package-linux.sh) by host `uname -m`:
   - `x86_64`: ELF `Advanced Micro Devices X86-64`, `ARCH=x86_64`, Debian `Architecture: amd64`, stable asset suffix `linux-x64`, `GLIBC <= 2.35` (built on `ubuntu-22.04`).
   - `aarch64`: ELF `AArch64`, `ARCH=aarch64`, Debian `Architecture: arm64`, stable asset suffix `linux-arm64`, `GLIBC <= 2.39` (built on `ubuntu-24.04-arm`).
2. Extend [`scripts/stable_release.py`](../../../scripts/stable_release.py) `expected_asset_names` for `version_parts >= (2, 3, 0)` to require `Pebrel-v{version}-linux-arm64-preview.{AppImage,deb,tar.gz}`, keeping all `< 2.3.0` manifests unchanged.
3. Convert the `linux` job in [`.github/workflows/release.yml`](../../../.github/workflows/release.yml) into a two-architecture native matrix (`ubuntu-22.04` for `x86_64` and `ubuntu-24.04-arm` for `aarch64`) with pinned SHA-256 verification for both `linuxdeploy` binaries and full X11/Wayland/Debian conformance checks verified in `aggregate` (`linux_arm64=True`).

## Rejected alternatives

- Cross-compiling `aarch64-unknown-linux-gnu` from an `x86_64` container without native execution: rejected because `dpkg-shlibdeps`, `linuxdeploy`, and headless X11/Wayland `.AppImage`/`.deb` conformance require executing the real `aarch64` binary against target shared libraries.
- Changing historical `expected_asset_names` unconditionally: rejected because existing release verification tests lock historical asset counts for `< 2.3.0`.

## Consequences

- Starting with `2.3.0`, every stable GitHub Release publishes verified `x64` and `arm64` packages across Windows (`.exe`, `.zip`), Linux (`.AppImage`, `.deb`, `.tar.gz`), and macOS (`.dmg`), plus Android `.apk` and `relay-manual.tar.gz`.
- Linux `arm64` packages target Ubuntu 24.04 (`GLIBC_2.39` ceiling) because `ubuntu-24.04-arm` is the earliest official GitHub-hosted ARM64 Linux runner image.

## Validation

- `bash -n scripts/package-linux.sh` and `python3 -m unittest scripts.tests.test_stable_release`.
- Native release packaging and conformance verification in `.github/workflows/release.yml`.

## Supersedes

None.

## Revisit when

- GitHub Actions introduces an older-glibc ARM64 runner or containerized sysroot build is needed for pre-24.04 ARM64 distributions.
