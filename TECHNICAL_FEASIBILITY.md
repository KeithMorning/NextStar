# 星座算力基础系统：技术可行性方案（MVP）

> 版本：v1.0  
> 时间基准：2026-08-12  
> 状态：工程可行性基线  
> 系统边界：计算载荷与星座算力网络；不替代卫星飞控与安全关键任务总线

## 0. 结论

该项目有条件可行，但产品必须从“通用太空云”收敛为：

> 在节点可能静默出错、链路按接触窗口出现、节点可能永久消失的条件下，保存并推进可信计算进度的分布式运行时。

英文核心命题：

> Trustworthy progress over intermittent topology under silent-fault risk.

MVP 可以实现：

- 飞控/计算载荷隔离；
- Rust 可信守护进程与隔离 C++ worker；
- 共享内存候选计算事务；
- 不可变对象、内容寻址、WAL 与认证 checkpoint；
- 故障注入与零误认证验收；
- 断续网络中的持久传输、对象托管、旧代际抑制；
- 针对选定工作负载的验证、复制、重算和恢复；
- 消费外部接触计划的时空调度。

MVP 不承诺：

- 任意 C++/AI 黑盒任务的低成本数学级正确性证明；
- 任意相关故障、任意软件缺陷下的绝对正确；
- 依靠哈希、签名或 Rust 内存安全证明计算语义正确；
- 在未知器件、轨道和屏蔽条件下给出精确残余错误概率；
- 以 Kubernetes 作为星座全局在线控制平面；
- 替代飞控 RTOS、姿轨控、测控或任务安全系统。

## 1. 产品边界

### 1.1 卫星控制域

继续采用任务验证过的高可靠方案，承担：

- 姿轨控、测控与时间基准；
- 电源安全、热保护和载荷断电/复位；
- 资源包络授权；
- 卫星安全模式。

飞控是计算载荷的守门人，不是星座集群主节点。飞控不依赖星座算力运行时存活。

### 1.2 星座计算域

本项目承担：

- 载荷数据处理、压缩、目标检测和 AI 推理；
- 分布式批处理与可恢复计算；
- 星上数据缓存、分块、复制、托管和星间迁移；
- 结果验证、认证进度与故障恢复；
- 接触窗口驱动的计算/数据协同调度。

计算域允许任务级失败、降级和重算，但故障不得越过飞控资源包络。

## 2. 最根本的工程问题

当以下条件同时成立时，系统如何保存并推进可信计算进度：

1. 执行节点可能发生静默计算错误，而不仅是崩溃；
2. 网络拓扑随轨道运动变化；
3. 通信只在有限接触窗口内可用；
4. 节点可能永久失联；
5. 功率、温度、存储和带宽均受时间约束。

这不是简单的容器部署问题，而是以下四个问题：

- 什么结果有资格成为权威状态？
- 谁在失联期间合法拥有并推进哪段状态？
- 如何在能耗与带宽约束下选择验证强度？
- 节点消失后，如何不丢失已经确认的正确进度？

## 3. 系统级可信契约

| 性质 | 工程定义 | MVP 验收表达 |
|---|---|---|
| Safety | 未经验证或已损坏的候选结果不得成为权威状态 | 声明的单故障注入活动中，错误结果认证次数为 0 |
| Liveness | 当足够资源与接触机会最终可用时，任务继续推进 | 规定失联与节点损失场景下达到任务完成率门槛 |
| Survivability | 单节点永久丢失不丢失已认证进度 | RPO 不超过一个 `CertifiedEpoch` |
| Auditability | 结果来源、执行版本与验证链可以重建 | 每个认证结果都能追溯输入、代码、attempt、证据与父 epoch |

## 4. MVP 故障模型

### 4.1 故障分类

- 计算瞬态错误：ALU/GPU 运算位翻转、指令瞬态错误；
- 内存/存储损坏：SEU、页损坏、torn write、元数据错乱；
- 进程/OS 故障：崩溃、死锁、hang、watchdog reset、内核故障；
- 节点故障：掉电、热保护、永久失联；
- 网络故障：丢包、延迟、重复、乱序、窗口提前结束；
- 时间故障：时钟漂移、时间跳变、接触计划过期；
- 共模软件错误：同一版本在多个副本上产生一致错误；
- 安全故障：身份伪造或信任根失陷。安全故障只做扩展设计，不在 MVP 正确性承诺内。

### 4.2 故障假设 H1

在两个相邻认证 epoch 之间：

- 每个独立故障域最多发生一个主导瞬态或失效事件；
- 认证元数据的最小可信基未同时发生相关损坏；
- 网络可以任意延迟、重复、乱序或暂时分区；
- 最终存在满足任务期限的资源与接触机会。

独立故障域必须由供电域、进程边界、内存区域、软件版本、处理器和物理节点共同定义。同板、同进程内的三次线程执行不能视为独立 TMR。

超过 H1 时，系统应停止认证或降级运行，不能静默继续提交。

## 5. 总体架构

| 层 | 名称 | 核心组件 | MVP 优先级 |
|---|---|---|---|
| L0 | 飞控/平台守门层 | 电源、复位、时间、健康、资源包络接口 | 接口集成 |
| L1 | 硬件与 OS 基座 | COTS CPU/GPU/NPU、ECC、EDAC、IOMMU、Linux、A/B 镜像 | 必须 |
| L2 | 节点可信运行时 | Rust Supervisor、worker sandbox、WAL、arena 管理器 | 第一优先 |
| L3 | 数据与托管平面 | 不可变对象、chunk/Merkle、manifest、custody journal | 第一优先 |
| L4 | 断续网络平面 | 持久 inbox/outbox、接触计划、DTN/BPv7 适配 | 第二优先 |
| L5 | 认证进度平面 | 候选/证据/认证状态机、验证策略、epoch | 第二优先 |
| L6 | 时空编排平面 | 资源图、放置器、计划器、策略引擎 | 第三优先 |
| L7 | 工作负载 SDK | partition/checkpoint/validate/merge 适配器 | 贯穿 |

开发顺序不是从 L4/L5 的星座调度开始，而是先冻结 L2/L3/L5 的最小语义，再构建 L4，最后构建 L6。

## 6. 关键领域对象

### `ComputeCapsule`

可迁移、可重放、可验证的计算单元。

最小字段：

- `workload_id`
- `workload_version`
- `input_manifest`
- `resource_requirements`
- `validation_policy`
- `deadline`
- `survivability_class`
- `determinism_profile`

禁止包含裸进程指针或只能从进程内存恢复的权威状态。

### `Attempt`

一次带租约的执行尝试。

- `attempt_id`
- `lease_generation`
- `executor_node`
- `binary_digest`
- `started_at`
- `expires_at`

旧代际 attempt 的晚到结果只能作为非权威证据，不能覆盖新状态。

### `CandidateResult`

worker 产生的候选输出。候选不是权威状态，可以丢弃、重算或送检。

### `Evidence`

验证器产生的结构化证据：

- 校验器版本；
- 输入、输出和代码摘要；
- 残差、不变量或比较结果；
- 见证节点；
- 签名与时间质量信息。

### `CertifiedEpoch`

系统级可信进度边界：

- `epoch_id`
- `parent_epoch_id`
- `state_root`
- `policy_satisfaction`
- `commit_record`

认证 epoch 单调推进，提交后不可原地修改。

### `CustodyObject`

跨节点持久保管对象：

- 对象摘要；
- 当前托管者；
- 目标托管者；
- 过期时间；
- 回执状态。

接收方确认持久化后，原托管者才能释放最低必要副本。

### `ContactOpportunity`

- 节点对；
- 开始/结束时间；
- 预计容量；
- 能耗；
- 置信度；
- 计划版本。

接触计划是版本化、可过期的输入，不是永久链路事实。

### `ResourceEnvelope`

由飞控/平台授予：

- 功率预算；
- 热余量；
- 存储额度；
- 计算额度；
- 链路许可；
- 收紧后的响应截止时间。

## 7. 核心状态机

```text
Declared
  -> Leased
  -> Executing
  -> Candidate
  -> Certified
  -> Custodied
  -> Reconciled
```

状态语义：

- `Declared`：capsule、输入和代码清单已解析；
- `Leased`：获得未过期的租约代际与候选 arena；
- `Executing`：隔离 worker 正在计算；
- `Candidate`：输出已封存但尚未成为权威；
- `Certified`：验证策略满足，认证 epoch 已原子提交；
- `Custodied`：关键对象和状态根正在跨节点保管；
- `Reconciled`：重连后完成去重、冲突处理和副本释放。

## 8. 共享内存计算事务

共享内存不是权威状态的共同可写区，而是候选结果的数据路径。

### 8.1 事务阶段

1. **Prepare**：验证输入与代码摘要，创建 attempt 和租约代际；
2. **Map**：映射只读输入区和私有候选输出区，设置 guard page/IOMMU 边界；
3. **Execute**：C++/GPU/Wasm worker 只写候选区；
4. **Seal**：撤销写权限，生成分块哈希/状态根和执行摘要；
5. **Validate**：执行领域校验、独立重算、ABFT 或见证策略；
6. **Commit**：WAL 记录认证信息，原子更新权威 manifest；
7. **Replicate/Custody**：复制状态根和关键对象，获取托管回执。

### 8.2 Shared Arena 不变量

- 权威输入只读；
- worker 不得原地修改认证状态；
- 候选输出采用双缓冲或代际 arena；
- arena header 包含 schema、长度、epoch、attempt、generation、CRC/哈希；
- 使用固定 size class/大页降低长期碎片；
- 槽位回收使用 generation 防 ABA；
- bulk data 走 `mmap/memfd`；控制面走 Unix socket/eventfd；
- 缓存可以是 opaque pointer，但权威状态必须可序列化和重建。

## 9. Checkpoint 语义

| 类型 | 是否权威 | 用途 |
|---|---|---|
| 执行 checkpoint | 否 | 长任务局部恢复；使用前必须验证完整性 |
| CertifiedEpoch | 是 | 跨故障恢复的系统级可信起点 |
| 对象副本/纠删片 | 内容权威、位置非权威 | 节点丢失后的对象重建 |

保存了内存不等于保存了正确进度。只有满足验证策略并完成原子提交的 epoch 才是权威恢复点。

## 10. 正确性策略按工作负载分级

| 类别 | 示例 | 首选策略 | MVP 判断 |
|---|---|---|---|
| 可重放黑盒 | 压缩、编解码、部分 C++ 库 | 独立重跑、输出比较、必要时版本多样性 | 可做，成本可能接近 2× |
| 可分块流水线 | 遥感预处理、目标检测 | 分块哈希、局部校验、失败块重算、抽样见证 | 首发场景 |
| 代数内核 | 矩阵乘、FFT、线性方程 | 残差、ABFT、编码计算、选择性重算 | 深度研究模块 |
| 迭代计算 | 优化、训练、滤波 | 认证迭代点、数值界、周期性独立复核 | 逐算法定义 |
| 非确定 AI 推理 | GPU/NPU、混合精度模型 | 范围/置信度、冗余推理、模型多样性、抽样复算 | 使用任务级指标 |
| 强状态/副作用 | 数据库事务、控制指令 | 幂等、两阶段资格判定、飞控/人工门控 | 不作为首发负载 |

注意：

- 哈希证明对象是否改变，不证明算法算对；
- 签名证明提交者和证据完整性，不证明计算正确；
- ABFT/编码计算只适用于受限代数任务；
- 同构复制无法解决共模软件错误；
- AI 推理不能默认用逐 bit 一致作为正确性标准。

## 11. 一致性与网络语义

### 11.1 不使用星座全局在线强一致

- 节点内：WAL、原子提交和校验 manifest；
- 节点间：不可变对象、租约代际、托管回执和最终对账；
- 只对极少数唯一全局控制对象考虑共识；
- 业务结果不默认进入全局共识。

### 11.2 断续网络机制

- Persistent Outbox/Inbox；
- Custody Transfer；
- Idempotency Key；
- Lease Generation；
- Contact Plan Versioning；
- Priority/Expiration；
- Store-Carry-Forward；
- 需要标准互操作时接入 BPv7/BPSec。

“发送成功”不等于“对方已经安全持久化”。只有托管回执才能改变最低副本责任。

## 12. 目标硬件与 OS

没有一个 OS 能单独承担辐射环境。可靠性来自器件、板级、飞控隔离、OS 监测、运行时恢复和应用验证的组合。

建议：

- 安全关键飞控：沿用任务验证过的 RTOS/飞控框架与处理器，可考虑 cFS 生态；
- 计算载荷：Linux LTS；确有实时需求时使用 PREEMPT_RT；
- 可信守护：独立 MCU/FPGA 或独立电源/复位域管理控制器；
- 加速器：优先评价 ECC 覆盖、错误遥测、复位能力、驱动稳定性和功耗峰值；
- 系统必须具备 A/B 镜像、只读根文件系统、watchdog、IOMMU、EDAC 和安全降级路径。

## 13. Rust 与 C++ 边界

| 组件 | 形态 | 权限边界 |
|---|---|---|
| Node Supervisor | Rust 常驻进程 | 管理租约、arena、WAL、提交、恢复和策略 |
| Worker | C++/CUDA/供应商 SDK 子进程 | 只读输入、私有候选输出；无权修改认证元数据 |
| Validator | 与 worker 解耦 | 输出结构化 Evidence；优先使用不同实现或库 |
| Transport Agent | Rust | 持久 outbox/inbox、对象分块、链路适配和托管日志 |
| Scheduler | Rust | 消费资源/接触图，输出可审计计划 |
| Wasm Sandbox | 可选 | 用于便携受限插件，不替代高性能 C++/GPU |

`cxx` 可以改善同进程类型与异常边界，但不能隔离 segfault、数据竞争、越界写或辐射错误。高风险 worker 默认子进程化。

## 14. 最小技术选型

- 本地状态：SQLite WAL 或小型嵌入式 KV + 双 manifest；
- 对象存储：内容寻址 chunk store + Merkle/分块哈希；
- IPC：Unix domain socket + `mmap/memfd` + `eventfd`；
- 隔离：namespace、seccomp、cgroup、只读根、最小 capability、IOMMU；
- schema：版本化 Protobuf/FlatBuffers；禁止持久化裸 struct 指针布局；
- 网络：先实现最小持久对象协议和 contact-plan API；
- 可观测性：事件溯源日志，关联 EDAC、温度、功率、复位、attempt 和 evidence。

## 15. 首个垂直场景

推荐流水线：

```text
星上遥感数据
  -> 分块预处理
  -> 压缩
  -> 目标检测
  -> 置信度/规则校验
  -> 结果与关键块跨星托管
```

选择理由：

- 数据天然在星上产生，减少下行有明确价值；
- 可分块、可丢弃、可重算；
- 可以定义局部校验和任务级指标；
- 可以渐进加入 GPU/NPU、跨星见证和接触感知传输；
- 不需要先解决通用数据库或不可逆副作用。

## 16. MVP 路线

### P0：规范冻结（4—6 周）

交付：

- 故障假设 H1；
- 领域对象与 schema；
- 状态机与不变量；
- workload contract；
- 故障注入矩阵；
- 选定遥感流水线。

退出条件：所有容错声明都有可注入故障、探针和可观测结果。

### P1：单节点闭环（8—12 周）

交付：

- Rust Supervisor；
- 隔离 C++ worker；
- `mmap/memfd` arena；
- WAL 与候选到认证的提交；
- bit flip、kill、hang、torn write、掉电注入。

退出条件：H1 单节点活动中错误认证数为 0；重启可恢复；性能与冗余开销有基线。

### P2：断续多节点（12—16 周）

交付：

- 3—8 节点实验床；
- 持久 inbox/outbox；
- 托管转移；
- 丢包、重复、乱序和长分区；
- 跨节点重算与认证状态复制。

退出条件：认证进度不回退超过一个 epoch；旧代际结果不能覆盖新状态。

### P3：时空调度与硬件在环（12—20 周）

交付：

- Contact Plan API；
- Resource Envelope；
- 功耗/热限流；
- 加速器复位；
- 真实 COTS 板卡；
- 辐射等效故障注入。

退出条件：相对基线调度在截止期完成率、能耗或下行量中至少一项显著改善，且不降低安全门槛。

### P4：在轨演示

- 计算载荷旁路部署；
- 飞控保持独立；
- 运行遥感流水线；
- 地面审计和回放；
- 回收完整故障与失联证据。

## 17. 验收指标

| 指标 | MVP 门槛 |
|---|---|
| 错误认证数 | H1 故障活动中为 0 |
| 故障检测覆盖 | 按故障类报告；关键元数据/提交路径达到 100% 注入覆盖 |
| RPO | 不超过一个 `CertifiedEpoch` |
| RTO | 按 workload 报告 p50/p95，区分热备与冷启 |
| 断续网络完成率 | 在定义的接触、丢包和节点损失矩阵下达到场景门槛 |
| 冗余开销 | 分别报告计算、能量、存储和带宽放大倍数 |
| 可审计率 | 100% 认证结果可追溯 |
| 飞控隔离 | 计算载荷崩溃、复位和资源失控不得越过资源包络 |

## 18. 关键故障活动

1. `F1`：输入块、候选块、manifest、日志记录的单次静默位翻转；
2. `F2`：执行中 `SIGKILL`、死循环、worker crash、GPU reset；
3. `F3`：WAL 写入、`fsync`、manifest 切换不同阶段掉电；
4. `F4`：长网络分区、重复/乱序、旧 attempt 晚到；
5. `F5`：托管前后永久移除节点；
6. `F6`：计划过期、窗口提前结束、时钟跳变；
7. `F7`：同版本 worker 一致输出错误，验证共模风险。

## 19. Go / No-Go 决策门

1. 能否为首发工作负载定义可执行、可测量的验证策略？
2. 单节点活动能否做到错误不误认证，并在提交中掉电后保持 epoch 原子性？
3. 三节点长分区与旧结果晚到时，能否保持租约代际与托管不变量？
4. 在真实功耗、存储写放大和链路预算下，冗余开销是否仍有业务收益？
5. 计算载荷最坏故障是否已被飞控/平台资源包络完全隔离？

## 20. 立即启动的三个工作包

1. **协议与不变量**：H1、对象 schema、状态机、提交/托管不变量、workload contract；
2. **单节点可信运行时**：Rust Supervisor、隔离 C++ worker、mmap arena、WAL、故障注入；
3. **断续三节点实验床**：接触窗口、持久传输、托管回执、旧代际抑制、认证进度复制。

## 21. 参考资料

- [NASA Small Spacecraft Avionics](https://www.nasa.gov/smallsat-institute/sst-soa/small-spacecraft-avionics/)
- [RFC 9171 — Bundle Protocol Version 7](https://www.rfc-editor.org/info/rfc9171/)
- [RFC 9172 — Bundle Protocol Security](https://www.rfc-editor.org/info/rfc9172/)
- [CCSDS Time Code Formats](https://ccsds.org/Pubs/301x0b4e1.pdf)
- [NASA cFS operating-system support](https://etd.gsfc.nasa.gov/capabilities/core-flight-system/news/nasas-cfs-expands-operating-system-support-with-addition-of-qnx/)
- [JPL Dependable Multiprocessor](https://www.jpl.nasa.gov/nmp/st8/tech/eaftc_tech3.html)
- [CXX](https://cxx.rs/)
- [Rayon core documentation](https://docs.rs/rayon-core/latest/rayon_core/)
- [Wasmtime Security](https://docs.wasmtime.dev/security.html)
- [Algorithm-Based Fault Tolerance](https://ui.adsabs.harvard.edu/abs/1984ITCmp.100..518K/abstract)
- [Coded Sequential Matrix Multiplication](https://proceedings.neurips.cc/paper/2020/file/b8fd7211e5247891e4d4f0562418868a-Paper.pdf)
- [Product Codes for Distributed Computing](https://people.eecs.berkeley.edu/~kannanr/assets/prod-codes-dist-comp.pdf)
- [Meta — Silent Data Corruptions at Scale](https://research.facebook.com/publications/silent-data-corruptions-at-scale/)
- [Starlink Technology](https://starlink.com/technology)
- [SpaceX Starmind](https://www.spacex.com/spacexai/starmind)
- [最终前沿深空科技](https://www.finalfrontier.cn/)
- [最终前沿 01 试验星公开报道](https://js.news.cn/20240925/77ed22897d1c4469a0c158e06d674a68/c.html)

行业比较仅依据截至 2026-08-12 的公开资料，不推断未公开的在轨实现。
