# ND-11 Version Scope Review — `ND-11-VERSION-SCOPE-DECISION-RECORD` (P15)

> **文档编号**：AF-VERSION-SCOPE-P15@1
> **日期**：2026-11-05
> **机器投影**：`docs/implementation/drafts/runtime-schema-closure/version-scope.draft.json`
> **授权状态**：u32 + fail-closed 方向已授权；**版本作用域未批准**，不得合并三层。

## 1. 三层作用域对比（任务 §8.1）

| 作用域 | 控制对象 | 独立升级 | Replay 影响 | Upcaster | 未知版本拒绝层 |
|---|---|---|---|---|---|
| ENVELOPE | 15 字段 envelope 机器结构 | 否 | 全部历史 envelope 需要 envelope upcaster | 每次结构变更强制 | journal ingress，acceptance 之前 |
| PAYLOAD_TYPE | 22 事件族中某一种 payload schema | **是** | 仅该类型事件受影响 | 按 payload 类型注册，须确定性 | 受影响事件的 payload decode |
| SPECIFICATION_FAMILY | journal 规范族整体契约 | 否 | 族级兼容规则变化 | 族迁移 manifest | run admission / journal open |

三者共存于 `VersionScope::ALL`；投影 `scopes_coexist=true, scopes_merged=false`，
任何合并声称触发 SCV-008 类阻断。

## 2. 非规范版本解析候选（任务 §8.2）

输入 `(spec_family_version, envelope_schema_version, payload_type, payload_schema_version)`，
输出五值：`KNOWN_SCHEMA / UNSUPPORTED_VERSION / MISSING_SCHEMA / CONFLICT / UPCAST_REQUIRED`。
`VersionRegistryCandidate` 只接受显式钉扎集合，**不存在 mutable latest 查找**；未知版本永不
静默降级为最新已知版本（SCV-009）。独立 Python 参考实现给出 6 条解析向量，Rust 全部对齐：

- 已知组合 → KNOWN_SCHEMA；
- payload 版本超集外 → UNSUPPORTED_VERSION；
- payload 类型无登记 → MISSING_SCHEMA；
- envelope 版本已知但不在 family 兼容集 → CONFLICT；
- 旧版本且有注册 upcaster → UPCAST_REQUIRED；无 upcaster → UNSUPPORTED_VERSION（不静默转换）；
- 未知 family/envelope → UNSUPPORTED_VERSION。

## 3. Replay 安全七条（任务 §8.3，REPLAY-01..07，均可执行）

1. 历史事件按 acceptance 时写入的 schema 版本解释（钉扎查询，无 latest）；
2. 未知 journal payload 版本 fail closed；
3. 未知 checkpoint 版本可拒绝缓存并回退重建（`CHECKPOINT_REJECTED_FALLBACK`）；
4. checkpoint cache miss 不等于可忽略未知 journal 事件（`JOURNAL_UNKNOWN_HARD_FAIL`）；
5. runtime replay 不读取 mutable latest schema（注册表 API 无该路径）；
6. `0-draft`/`1-draft` 永不成为正式 `@1`（`formal_version_allowed` + SCV-010）；
7. upcaster 未注册时旧事件不得静默转换（item-36 测试双向验证）。

## 4. 可先批准与必须联合批准的内容

- **可先批准的约束**：u32 原语、未知版本 fail-closed、draft token 禁升、checkpoint/journal
  恢复差异、显式钉扎注册表模型。
- **必须随 ND-03 联合处理**：envelope 版本字段在双类型 record 上的位置与编号（阻断边
  ND-11→ND-03 保留）。
- **仍缺正式机器依据**：三个作用域的最终选择、family/envelope 兼容矩阵的正式值、
  upcaster 注册制品（TODO-ARTIFACT-006）。正式编号前置条件：ND-03 record field_no 分配完成。

## 5. 实验 D 语料

独立 Python 生成 12 条 D 组 case（6 解析、4 token、2 recovery），Rust runner 实测全通过；
篡改 expected/provenance 的负例在 `tests/schema_closure.rs` 与 SCV-011 守卫覆盖。
