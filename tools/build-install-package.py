#!/usr/bin/env python3
"""Build the AF-B21 `.6` install package from the pinned `.5` baseline.

The package is assembled from the committed baseline package plus a locally
built release `af-bridge`:

* `bin/af-bridge` is replaced by the freshly built binary;
* `bin/af-launch`, the editor/runtime assets and the original trial projects
  stay byte-identical to the pinned baseline;
* both docs carry the AF-B21 addendum;
* `agentflow-package.json` is regenerated with the new version, revision and
  resource digests.

Only the Python standard library is used. No symlinks, duplicate members or
absolute paths are accepted. The output is content-equivalent to the delivered
`.6` package; the archive hash can differ because the bridge binary and file
timestamps depend on the build host.

Usage (from the repository root):

    cargo build --locked --release -p af-composition --bin af-bridge
    python3 -I tools/build-install-package.py

Defaults:
    baseline  engineering/packages/agentflow-boundary-closure-5-install.tar.gz
    bridge    target/release/af-bridge
    staging   build/install-staging-6
    output    build/agentflow-boundary-closure-6-install.tar.gz
    report    build/install-build-report.json

The staging and output paths must not exist; remove `build/` artifacts between
runs. `build/` is ignored by git.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import tarfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent.parent
BASELINE_SHA256 = "8e5e6cff4238259f63dde33a452dfb2d2cf9d8df99880dcc71a975264848b5c9"
BASELINE_VERSION = "0.39.0-experimental.2-boundary-closure.5"
BASELINE_LAUNCH_SHA256 = "eac9f845d86640da1e435fb6ba3aa4011fa3373c951df5aa57822c52558cfbba"
VERSION = "0.39.0-experimental.2-boundary-closure.6"
REVISION = "AF-B21-Durable-Failure-Commit-Fix"
ADDENDUM = """

## AF-B21-Durable-Failure-Commit-Fix

版本 0.39.0-experimental.2-boundary-closure.6 仅关闭独立持久连续性试用发现的
AF-B21（P1）父协作失败终态提交缺陷。不改变 workspace0019、
reference-reducer-closure@4、13 Opcode、22 Journal Event、11 Runtime Command、
5 Internal Decision、14 Hash 域、正式 ABI、AFIDL 与 Golden：

1. 子 Run 发生合法预算拒绝后，父协作在内存中已进入 failed，子 Run 终态、
   Reservation 结算、共享 Profile 预算与拒绝事实均已提交，但 `advance` 的
   业务失败分支直接返回，跳过了权威 ControlSnapshot 提交。于是
   `agent.orchestration.durable.status` 仍读取旧的 running 快照，
   `agent.orchestration.instance.inspect` 却显示 failed；重复 advance 只报告
   `orchestration_instance_terminal`，只有显式 Hibernate 才补写 failed 并释放
   Owner。
2. 修复在既有 `advance` 业务失败分支中，先按当前 Owner/Fence 通过现有
   `persist_durable_control_snapshot` 提交父协作终态，再返回原始失败响应。
   不改变预算准入、实际消费计量、Reservation 结算、子 Run 执行、取消/Hibernate
   或接管合同；不把全部 RPC 错误转换为 failed，注入故障、输入校验、终态拒绝与
   状态冲突路径保持原语义。
3. 若终态提交本身失败，返回真实提交错误并进入 `CommitBlocked`，不会伪造
   failed 快照、不会释放 Owner、不会重复业务调用或重复结算；随后只能通过既有
   合法恢复/提交机制收束。

历史安装包与历史交付归档保留不变。Windows 仍为 blocked，发布准入仍为
RELEASE_BLOCKED。
"""


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def display(path: Path) -> str:
    try:
        return str(path.relative_to(ROOT))
    except ValueError:
        return str(path)


def resolve(value: str) -> Path:
    path = Path(value)
    return path if path.is_absolute() else ROOT / path


def relative_name(name: str) -> str:
    pure = PurePosixPath(name)
    if pure.is_absolute() or "\\" in name:
        raise ValueError(f"illegal path: {name!r}")
    parts = [part for part in pure.parts if part != "."]
    if not parts or any(part in ("", "..") for part in parts):
        raise ValueError(f"illegal path: {name!r}")
    return "/".join(parts)


def actual_files(staging: Path) -> dict[str, Path]:
    files: dict[str, Path] = {}
    for path in staging.rglob("*"):
        relative = relative_name(path.relative_to(staging).as_posix())
        if path.is_symlink():
            raise ValueError(f"symlink refused: {relative}")
        if path.is_file():
            if relative in files:
                raise ValueError(f"duplicate resource: {relative}")
            files[relative] = path
        elif not path.is_dir():
            raise ValueError(f"non-regular resource refused: {relative}")
    return files


def extract_baseline(archive_path: Path, staging: Path) -> None:
    seen = set()
    with tarfile.open(archive_path, "r:gz") as archive:
        for member in archive.getmembers():
            if member.name in (".", "./") and member.is_dir():
                continue
            name = relative_name(member.name)
            if name in seen:
                raise ValueError(f"duplicate archive member: {name}")
            seen.add(name)
            if not member.isfile():
                raise ValueError(f"non-regular archive member refused: {name}")
            source = archive.extractfile(member)
            if source is None:
                raise ValueError(f"unable to read member: {name}")
            target = staging / name
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("wb") as out:
                shutil.copyfileobj(source, out)
            target.chmod(member.mode & 0o777)


def resource_rows(files: dict[str, Path]) -> list[dict]:
    return [
        {"path": name, "sha256": digest(path), "bytes": path.stat().st_size}
        for name, path in sorted(files.items())
        if name != "agentflow-package.json"
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--baseline",
        default="engineering/packages/agentflow-boundary-closure-5-install.tar.gz",
    )
    parser.add_argument("--bridge", default="target/release/af-bridge")
    parser.add_argument("--staging", default="build/install-staging-6")
    parser.add_argument(
        "--output", default="build/agentflow-boundary-closure-6-install.tar.gz"
    )
    parser.add_argument("--report", default="build/install-build-report.json")
    args = parser.parse_args()

    baseline = resolve(args.baseline)
    bridge = resolve(args.bridge)
    staging = resolve(args.staging)
    output = resolve(args.output)
    report_path = resolve(args.report)

    if digest(baseline) != BASELINE_SHA256:
        raise SystemExit(
            "baseline install digest differs from the pinned .5 baseline: "
            f"{digest(baseline)} != {BASELINE_SHA256}"
        )
    if staging.exists() or output.exists():
        raise SystemExit(
            "refusing to overwrite staging or output; remove the existing path first"
        )
    if not bridge.is_file():
        raise SystemExit(
            f"required bridge binary missing: {bridge}\n"
            "run: cargo build --locked --release -p af-composition --bin af-bridge"
        )

    staging.mkdir(parents=True)
    extract_baseline(baseline, staging)
    baseline_files = actual_files(staging)
    baseline_digests = {name: digest(path) for name, path in baseline_files.items()}
    baseline_manifest = json.loads(
        baseline_files["agentflow-package.json"].read_text(encoding="utf-8")
    )
    if len(baseline_manifest["resources"]) != 51:
        raise SystemExit("baseline resource contract is not 51 entries")
    if baseline_manifest["package_version"] != BASELINE_VERSION:
        raise SystemExit("baseline package version mismatch")
    frozen = {
        name: baseline_digests[name]
        for name in baseline_files
        if name != "bin/af-bridge"
        and not name.startswith("docs/")
        and name != "agentflow-package.json"
    }

    shutil.copyfile(bridge, staging / "bin/af-bridge")
    (staging / "bin/af-bridge").chmod(0o755)
    for name in ("docs/快速入门.md", "docs/技术说明.md"):
        path = staging / name
        path.write_text(
            path.read_text(encoding="utf-8").rstrip() + ADDENDUM, encoding="utf-8"
        )

    final_files = actual_files(staging)
    if set(final_files) != set(baseline_files):
        raise SystemExit("revised package member set changed unexpectedly")
    for name, expected in frozen.items():
        if digest(final_files[name]) != expected:
            raise SystemExit(f"frozen asset changed: {name}")
    if digest(staging / "bin/af-launch") != BASELINE_LAUNCH_SHA256:
        raise SystemExit("af-launch bytes drifted from the pinned baseline")

    rows = resource_rows(final_files)
    manifest = dict(baseline_manifest)
    manifest["package_version"] = VERSION
    manifest["revision"] = REVISION
    manifest["resources"] = rows
    (staging / "agentflow-package.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )

    allowed_changes = {
        "agentflow-package.json",
        "bin/af-bridge",
        "docs/快速入门.md",
        "docs/技术说明.md",
    }
    changed = sorted(
        name
        for name, path in final_files.items()
        if name not in baseline_digests or digest(path) != baseline_digests[name]
    )
    if set(changed) != allowed_changes:
        raise SystemExit(f"unexpected changed member set: {changed}")

    output.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(output, "x:gz") as archive:
        for relative in sorted(final_files):
            archive.add(final_files[relative], arcname=f"./{relative}", recursive=False)
    report = {
        "ok": True,
        "baseline_archive": display(baseline),
        "baseline_sha256": BASELINE_SHA256,
        "revised_archive": display(output),
        "revised_sha256": digest(output),
        "package_version": VERSION,
        "revision": REVISION,
        "resources": len(rows),
        "archive_file_members": len(final_files),
        "changed_members": changed,
        "frozen_assets_byte_identical": True,
        "af_bridge_sha256": digest(staging / "bin/af-bridge"),
        "af_launch_sha256": digest(staging / "bin/af-launch"),
    }
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text(
        json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
