# AgentFlow

**AgentFlow** 是一个用于编排 Agent 与工具工作流的实验性项目。它提供可视化工作流编辑器、工作流校验与编译能力，以及基于日志的运行和回放组件，帮助开发者构建、运行并检查有界工作流。

> **项目状态：实验阶段。** 当前安装包仅提供 Linux x86-64 实验版；正式发布验收仍处于阻塞状态，Windows 兼容性尚未验证，全工作区回归未运行。请勿将实验版作为生产环境或安全沙箱使用。具体范围和限制见 [Release 说明](https://github.com/ymj68520/agentflow/releases/tag/v0.39.0-experimental.2-boundary-closure.1)。

## 可以做什么

- **可视化编排**：在画布上组织输入、输出、Agent、工具和控制节点，编辑连接与参数，并导入或导出工作流文档。
- **验证与编译**：检查工作流结构和连接，将组合文档转换为语义表示，再交由编译器处理。
- **运行与观察**：通过本地运行桥操作工作流，查看执行状态、日志、输出和运行记录，并在支持的场景中进行回放。
- **构建 Agent 工作流**：组合工具调用、条件分支、有界循环与可复用模块；部分场景支持持久化及恢复。
- **离线体验和模型接入**：提供无需模型密钥的离线示例；真实模型调用需要单独配置、凭据和适用的授权，能力及支持范围以对应实现和文档为准。

下面展示工作流在项目中的基本路径；每一步的具体能力和限制取决于使用的编辑器、工作流类型和运行方式。

```mermaid
flowchart LR
    A["可视化编辑 / 工作流文档"] --> B["结构与连接校验"]
    B --> C["语义表示与编译"]
    C --> D["本地运行时"]
    D --> E["结果与运行记录"]
    E --> F["检查与回放"]
```

## 界面与运行截图

以下是项目开发和验收过程中实际捕获的 Studio 页面，展示不同阶段的界面和示例运行；界面细节可能与当前实验安装包不同。

**工作流编排**：在画布上查看节点、控制结构和文档级预算设置。截图来自 Round 36 的 Studio 工作流编辑器。

![Round 36 Studio 工作流编辑器，画布中显示多个工作流节点和预算设置](docs/readme-images/studio-workflow-editor.png)

**Agent 任务运行**：在交互页面选择已保存的 Agent、提交示例任务，并查看成功状态和输出。截图来自 Round 38 安装包验收。

![Round 38 Studio 交互页面，显示一次成功的 Agent 任务和输出](docs/readme-images/studio-agent-run.png)

**持久协作：暂停与恢复**：在运行管理页面查看协作任务的状态。下面两张截图来自 DFIR-01A-Final 安装包的同一演示实例：先进入 `hibernated` 状态，再恢复并到达 `succeeded`，Owner Generation 从 1 变为 2。这是特定测试场景的结果，不代表所有持久化工作流都已完成验收。

![DFIR-01A-Final Studio 持久协作进入暂停状态，Owner Generation 为 1](docs/readme-images/studio-durable-hibernated.png)

![DFIR-01A-Final Studio 持久协作恢复后完成，Owner Generation 为 2](docs/readme-images/studio-durable-restored.png)

### 早期演示原型

以下截图来自仓库中较早的 **`af-demo` 演示原型**，用于展示工作流概念；它们不是当前 Composition Editor / Studio 的界面截图，也不代表演示执行器具备完整运行时能力。

**条件分支**：根据输入选择不同的任务分支，底部展示执行过程与最终输出。

![历史 af-demo 原型中的条件分支工作流和执行结果](docs/demo/screenshots/case-b.jpg)

**离线 Agent Loop**：在限定次数内执行确定性示例，并查看输出。该示例不调用真实大模型。

![历史 af-demo 原型中的有界离线 Agent Loop 和执行结果](docs/demo/screenshots/case-c.jpg)

更多关于这一原型的说明见 [演示文档](crates/af-demo/README.md)。

## 快速开始：Linux 实验安装包

当前实验版面向 **Linux x86-64、内核 ≥ 5.15、glibc ≥ 2.39**。从 [Release 页面](https://github.com/ymj68520/agentflow/releases/tag/v0.39.0-experimental.2-boundary-closure.1) 下载 `agentflow-boundary-closure-install.tar.gz`，然后在包含该文件的目录中执行：

```bash
# 校验下载文件；正确时输出 OK
printf '%s  %s\n' \
  'cd97ee1117e08a4c7554c3640b4934d9db3a88d381c1d1e24c929aa97d54eb80' \
  'agentflow-boundary-closure-install.tar.gz' | sha256sum -c - && \
  mkdir agentflow-install && \
  tar -xzf agentflow-boundary-closure-install.tar.gz -C agentflow-install && \
  cd agentflow-install && \
  bin/af-launch
```

在浏览器中打开启动器打印的 `studio_url`，按提示输入访问令牌。安装包内的快速入门沿用了旧文件名；请使用本 Release 附件的实际文件名。完成后按界面提示正常关闭服务。

该安装包是在既有安装包基础上更新构建的；发布记录没有将完整源码树与二进制作加密绑定，Release 标签仅标识相关源码快照。验收范围及其他限制请以 [Release 说明](https://github.com/ymj68520/agentflow/releases/tag/v0.39.0-experimental.2-boundary-closure.1)为准。

## 从源码体验编辑器

克隆或打开仓库后，可直接在浏览器中打开 [`crates/af-composition/editor/index.html`](crates/af-composition/editor/index.html)。静态模式无需构建或启动服务，可用于编辑工作流；执行工作流需要另行启动本地运行桥。

可选的 bridge 启动示例（在仓库根目录执行；离线构建要求锁定依赖已经缓存在指定 Cargo 目录中）：

```bash
TOKEN="$(head -c 24 /dev/urandom | base64)"
CARGO_HOME="$PWD/../cache/cargo-linux-primary-v1" \
CARGO_TARGET_DIR="$PWD/../build/linux-primary-v1" \
  cargo build --locked --offline -j 1 -p af-composition --bin af-bridge

../build/linux-primary-v1/debug/af-bridge \
  --studio --port 8731 --token "$TOKEN" --projects "$HOME/agentflow-studio"
```

在浏览器打开程序打印的 `studio_url`，并在 Studio 面板输入 `TOKEN` 的值。桥接服务绑定本机回环地址，API 请求需要令牌；请勿将令牌提交到仓库。编辑器的本地预检查仅供提示，Rust 侧验证才是权威结果。完整操作和命令见 [Composition Editor 文档](crates/af-composition/editor/README.md)。

源码工作区在 `Cargo.toml` 中声明 Rust 1.85；部分代码使用了较新稳定版本的 API，实际构建前请检查工具链与项目环境要求。开发与验证应遵循 [AGENTS.md](AGENTS.md) 中的 Linux 工作区、资源和依赖规则。

### 从源码构建实验安装包

仓库在 `engineering/packages/` 保存了固定的 `.5` 基线安装包；结合本地构建的
`af-bridge` 可以组装出版本 `.6` 的安装包（版本、修订、资源集合和运行合同
一致；由于 bridge 在本机重新编译，归档 SHA-256 不一定与正式交付逐字节相同）：

```bash
cargo build --locked --release -p af-composition --bin af-bridge
rm -rf build/install-staging-6 build/agentflow-boundary-closure-6-install.tar.gz
python3 -I tools/build-install-package.py
python3 -I tools/audit-install-package.py
```

输出位于 `build/agentflow-boundary-closure-6-install.tar.gz`。基线来源、冻结
资源合同和完整说明见 [`engineering/packages/README.md`](engineering/packages/README.md)。

## 项目结构

| 路径 | 内容 |
| --- | --- |
| [`crates/af-composition/`](crates/af-composition/) | 工作流组合、Agent 与工具编排、编辑器和本地 bridge |
| [`crates/af-compiler/`](crates/af-compiler/) | 从语义表示到执行计划的编译组件 |
| [`crates/af-reference-interpreter/`](crates/af-reference-interpreter/) | 参考执行和回放相关组件 |
| [`crates/af-durability/`](crates/af-durability/) | 日志、检查点、恢复等持久化组件 |
| [`crates/af-spec/`](crates/af-spec/) | 规范注册表、检查器和运行时契约工具 |
| [`crates/af-demo/`](crates/af-demo/) | 独立的本地可视化演示原型 |
| [`spec/`](spec/) | 规范、表格和一致性测试语料 |
| [`docs/`](docs/) | 架构、实现记录和演示说明 |
| [`tools/`](tools/) | 开发、验证与证据处理工具 |

## 文档与开发

- [Composition Editor：编辑器、运行桥和 CLI](crates/af-composition/editor/README.md)
- [演示原型与操作说明](crates/af-demo/README.md)
- [演示模型配置说明](crates/af-demo/README-models.md)
- [架构规格](docs/agent-workflow-architecture-SPEC-consolidated-2026-10-25.md)
- [Linux 开发与验证规则](AGENTS.md)
- [实验版下载与已知限制](https://github.com/ymj68520/agentflow/releases/tag/v0.39.0-experimental.2-boundary-closure.1)

工作区清单声明项目许可证为 `Apache-2.0`；仓库当前没有根目录 `LICENSE` 文件。使用前请根据实际分发内容核对许可信息。
