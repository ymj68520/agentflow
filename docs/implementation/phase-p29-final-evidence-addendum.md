# P29 最终证据补遗：三份 Manifest 摘要的完整可复现对账

> 文档编号：AF-PHASE-P29-FINAL-EVIDENCE-ADDENDUM@1
> 日期：2026-11-09（P30 §1.3 要求产出）
> 纪律：零 commit/push/merge；HEAD 保持 `af141eaa3b3c45cb7aad2b683792efc5c7927cc327`；INTERNAL DRAFT / RELEASE_BLOCKED。
> 单机纪律：本补遗仅基于当前 Linux 工作区（rustc 1.96.1）重算，不再产生 fwq 双机章节。

## 1. 为什么需要本补遗

P30 §1.3 指出 P29 生命周期内存在三个不同时点的清单摘要：

1. 交付包内的 `p29-terminal-manifest.txt`；
2. 阶段内引用的聚合 `ac3df2c1…`；
3. 最终交付摘要引用的聚合 `add2e490…`。

本补遗给出三者的文件集合、生成时点、聚合算法、自引用口径与本机可复现结果。结论先行：**三个摘要均可在当前工作区复现，不存在需要编造的丢失摘要**；`ac3df2c1…` 与 `add2e490…` 的差异完全由清单文件自身的入集口径解释。

## 2. 聚合算法（唯一权威）

工具：`tools/workspace-manifest-md5.py`（P24 起登记，stdlib only、只读、不调用任何突变 git 命令）。

- 输入集合：`git status --porcelain=v1 -uall -z` 的完整路径集（tracked-modified + 未跟踪目录全部展开），排除任意层级的 `target/`；
- 每行：`<md5>  <status>  <path>`，按 path 排序；
- 聚合 MD5 = 完整 manifest 文本（行间 `\n`、末行带尾换行）的 MD5；
- `--manifest` 落盘文件只含逐文件行，不含 stdout 的 generator/aggregate 头。当快照文件自身不在输入集合时，快照文件的 `md5sum` 与其生成时刻的聚合值恒等（P28 补遗 §2 已登记该构造恒等关系）。

## 3. 三份摘要的逐项对账

### 3.1 交付快照 `p29-terminal-manifest.txt`

| 项 | 值 |
|---|---|
| 路径 | `docs/implementation/evidence/p29-terminal-manifest.txt` |
| 行数 | 692（tracked_modified 17 + untracked 675） |
| 生成时点（文件 mtime） | 2026-11-09 21:51:18 +0800 |
| 是否包含自身 | 否（`grep -c p29-terminal-manifest` = 0） |
| 快照文件 MD5 | `ac3df2c16e3d70d906865306c350391c` |
| 快照文件 SHA-256 | `f7f36ea5e5cd95330d66034cb757be913d04befea3801ac1649e7f97df7df2bc` |

### 3.2 阶段内摘要 `ac3df2c1…`

`ac3df2c16e3d70d906865306c350391c` 即上表快照文件自身的 MD5。按 §2 的恒等关系，它等于 **692 路径集合在快照生成时刻的聚合 MD5**。P30 本机复算命令：

```bash
md5sum docs/implementation/evidence/p29-terminal-manifest.txt
# ac3df2c16e3d70d906865306c350391c
```

因此该摘要不是不可复现的历史消息，而是可由入库快照直接重算的聚合。全仓 grep 确认在本补遗之前没有任何入库文档记录过该值，它此前只存在于阶段沟通消息中。

### 3.3 最终摘要 `add2e490…`

P30 开局在当前工作区重算：

```bash
python3 tools/workspace-manifest-md5.py --manifest /tmp/p30-baseline-manifest.txt
# aggregate_md5: add2e490a6a5b2060f10ba90a6a6ed81
# total_paths: 693 (17 modified + 676 untracked)
md5sum /tmp/p30-baseline-manifest.txt
# add2e490a6a5b2060f10ba90a6a6ed81
```

与 692 行快照的路径集合逐行 diff，唯一差异为：

```text
494a495
> docs/implementation/evidence/p29-terminal-manifest.txt
```

即：快照落盘后自身成为未跟踪文件并进入后续 porcelain 集合，使路径数 692 → 693、聚合 `ac3df2c1…` → `add2e490…`。剔除该自引用行后，其余 692 行与入库快照 **逐字节相同（空 diff）**。

### 3.4 交付包对账

`~/projects/agentflow-p29-deliverables.tar.gz` 内 `p29-deliverables/07-evidence/p29-terminal-manifest.txt` 与仓库副本 `diff` 为空；包内 `MANIFEST.sha256` 记录的 SHA-256 与 §3.1 一致。

## 4. 无法复现项的诚实声明

- 三份摘要本身均已复现，无需要编造的完整摘要。
- 历史沟通消息中除上述两个聚合哈希之外的措辞性结论，不在仓库证据范围内，本补遗不反向重构。
- P29 阶段 fwq 双机验收的原始会话输出未入库；入库的双机结论以 P29 报告与本补遗引用的快照为准，P30 起按 §1.4 不再更新双机证据。

## 5. P30 起的自引用纪律

为避免聚合随证据文件落盘反复变化，P30 采用以下口径：

1. 终态清单先以 `--manifest` 写入仓库外规范路径（`/tmp`），其 `md5sum` 即无自引用聚合；
2. 证据副本如需入库，在阶段报告中同时登记「库外规范聚合」与「入库后聚合」两个值，并显式列出新增的自引用路径；
3. `docs/implementation/evidence/p30-logs/` 位于仓库内，其内容参与后续 porcelain 集合，终态报告必须把该目录作为已知集合成员披露，不得隐藏口径差异。

## 6. P30 开局基线重算证据（2026-11-09）

| 项 | 现场结果 | 日志 |
|---|---|---|
| HEAD / branch | `af141eaa3b3c45cb7aad2b683792efc5c7927cc327` / `linux/linux-primary-migration` | git 命令留痕 |
| rustc / cargo / python | 1.96.1 / 1.96.1 / 3.12.3 | `p30-logs/01-*` 之前的会话记录 |
| Cargo.lock 内容 MD5 | `bb48df4897a17ca3d2281e303f6250f0`（与 P29 一致） | `md5sum Cargo.lock` |
| 五份历史 corpus MD5 | a83a56ce / ca8537c4 / 89d8ed86 / 463621ce / 60c84654 全部不变 | 逐文件 md5sum |
| `cargo fmt --all -- --check` | exit 0 | `p30-logs/01-fmt.log` |
| 21 个历史 spec-check | 21/21 EXIT=0 | `p30-logs/03-gates-p29-baseline.log` |
| release probe | release-surface probe: PASS（72 负例） | `p30-logs/04-release-probe.log` |
| clippy `-D warnings` | exit 0 | `p30-logs/05-clippy.log` |
| 全工作区测试 | 1860 passed / 0 failed / 0 ignored，223 个 result 行 | `p30-logs/06-workspace-test.log` |

## 7. 结论

P29 终态证据链完整可复现：692 路径快照（`ac3df2c1…`）为生成时刻聚合，入库后的 693 路径聚合（`add2e490…`）仅多出快照自身一行，其余字节不变；交付包与仓库一致。P30 在该基线上开展，RELEASE_BLOCKED 与零 commit 纪律不变。
