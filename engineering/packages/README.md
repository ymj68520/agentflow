# 安装包基线与构建输入

本目录保存可复现实验安装包的**固定基线**。构建脚本只读取这里的基线包，
不会从开发工作区的临时目录或历史归档中取文件。

## 固定基线

| 文件 | 版本 | SHA-256 |
| --- | --- | --- |
| `agentflow-boundary-closure-5-install.tar.gz` | `0.39.0-experimental.2-boundary-closure.5` | `8e5e6cff4238259f63dde33a452dfb2d2cf9d8df99880dcc71a975264848b5c9` |

基线包内包含冻结的 `bin/af-launch`、editor/runtime 资源、配置、安装文档和
原始项目资产。`.6` 构建只替换 `bin/af-bridge`、追加 AF-B21 文档附录并重新
生成 `agentflow-package.json`；其余资源保持字节一致。

## 从源码构建 `.6` 安装包

前置条件与源码构建相同：Linux x86-64、Rust stable（workspace 声明 1.85，
建议使用当前 stable）、`cc`/gcc（`ring` 构建需要）、首次构建可访问
crates.io 或可用镜像。

```bash
# 1. 构建受影响的产品二进制
cargo build --locked --release -p af-composition --bin af-bridge

# 2. 清理上一次的构建目录（build/ 已被 .gitignore 忽略）
rm -rf build/install-staging-6 build/agentflow-boundary-closure-6-install.tar.gz

# 3. 组装并生成资源清单
python3 -I tools/build-install-package.py

# 4. 独立校验包内资源、版本、冻结 launcher 与文档附录
python3 -I tools/audit-install-package.py
```

默认输出：

- `build/agentflow-boundary-closure-6-install.tar.gz`
- `build/install-build-report.json`
- `build/install-package-audit.json`

## 说明

- 构建脚本校验基线 SHA-256、51 项资源合同、冻结的 `bin/af-launch` 字节和
  仅允许变化的四个成员（`agentflow-package.json`、`bin/af-bridge`、两份
  docs）。任何其他资源变化都会被拒绝。
- 由于 `bin/af-bridge` 是在本机重新编译的，输出归档的 SHA-256 与正式交付
  的 `.6` 包**不一定逐字节相同**；版本、修订、资源集合和运行合同一致。
- 若需要正式交付的精确归档，请使用交付归档中的
  `install/agentflow-boundary-closure-6-install.tar.gz`（SHA-256
  `4128cdd0c1f687d3a5ff4d9e0a2350e157978ee8c1dabdad0edf8755ab4aba69`）。
- 基线包是发布输入，不应在普通功能开发中修改；更新基线需要单独评审并
  同步更新 `tools/build-install-package.py` 中的版本、修订和校验值。
