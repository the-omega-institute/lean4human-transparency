# 服务边界与更新

[多源与溯源路线图](https://github.com/the-omega-institute/lean4human-transparency/issues/10) · [初始交付](https://github.com/the-omega-institute/lean4human-transparency/issues/1) · [主站撤回](https://github.com/the-omega-institute/lean4human/issues/1246)

## 问题和使用者

研究者要知道自己保存的回执是否仍在公开历史中，镜像维护者要能独立发现改写，站点维护者要能独立发布。让站点推送或引入日志 SDK 会让站点写入依赖采集策略。由日志容器只读现有公开 API，站点无需感知日志。采集可能漏掉两次观察之间消失的数据。序号和观察时间不证明创作时间、事实真实性、优先权或权属。

```text
公开 API <-- HTTPS 分页 GET -- plugins/ --> 稳定 ID 与公开数据 --> SQLite 追加事务
                                 | 来源失败，继续其他插件          |
读者 <-- React 浏览器 <-- Axum 只读 API <-- 原文、子树、检查点 --+
  | 下载历史与证明             ^                                  |
  +--> 本地重算并对照历史       +-- 回执库 <-- OTS 公共日历 <-- 根文件摘要
                                                | 日历失败，保留已发布历史
```

## 需求与判据

[原始基线](https://github.com/the-omega-institute/lean4human-transparency/tree/da4d30ca74dfdee8a92f58f5eaebe8f3973c9692) 的采集器共用一个地址，串行运行。页面直接解释题号和判定。读者仅凭旧记录中的提交、运行编号和检查点，无法区分 PR 创建时间、来源所称的采纳与首次收录。直接给旧事件补字段会触发同 ID 异文冲突，重写旧叶还会使公众保存的根失效。

| 使用者 | 业务问题 | 必需输入与可观察结果 |
| --- | --- | --- |
| 研究者 | 某 PR 验证后是否获站点采纳 | 分别列出该 PR、验证回执和主站公开的采纳 PR。未知就留空，不按时间排序推断 |
| 镜像维护者 | 停用插件后原记录是否仍可读 | 只用原文、固定规模和根重建，读取与验证不加载采集器 |
| 插件开发者 | 怎么接入来源 B | 增加编译期插件、登记与环境配置，核心、Merkle、OTS 及浏览器不增加来源分支 |
| 部署维护者 | 某个来源不可达时其余来源是否继续 | 每个来源独立配置和调度。一个来源失败时另一个仍可追加，已有根保持有效 |

## 采集边界

```text
环境配置 --> 插件表 -- 独立 HTTP 客户端 --> 各自公开来源
              |            | 失败仅报告本来源
              |            v
              +----> 来源专用解析和校验 --> 限定命名空间的 Sink
                                               |
                                  同一写者、短事务、追加原文
                                               |
                独立时间戳任务 <-- 规模与根      +--> 只读 API
                                                        |
                 已知展示版本 <-- 解析原文中的展示数据 --+--> 未知版本保留 ID 和原文
```

每个插件在[插件表](../plugins/mod.rs)声明唯一名称、独立的地址变量和采集函数。缺省变量停用该来源。采集器只通过 Source 读取同源 JSON，禁止跟随重定向，每次请求有超时。每个来源在自己的异步任务中执行，轮次结束后一小时再采集。网络等待不持有账本锁。调度隔离覆盖错误、等待和配置缺失。进程崩溃、磁盘故障和耗尽共享资源仍会影响整套服务。编译期的插件与宿主同等受信，无动态插件上传或任意代码执行接口。

在[环境登记](../plugins/sources.json)中分别给 staging 和 production 声明 HTTPS 源站。现有插件使用 `SOURCE_URL`，其他来源使用各自的 `名称_SOURCE_URL`，名称用大写字母开头，后续可含大写字母、数字和下划线。值只允许规范的 HTTPS origin，不带路径、尾斜杠、查询参数、凭据或片段。部署工具从同一份配置构造环境与凭据约束。环境变更时用已有轮换入口更新目标环境的精确权限。禁止把非来源设置混入这里。镜像允许变更，卷、资源、端口等其他配置漂移时拒绝覆盖。

插件有独立 Rust 测试，来源特有的 Verus 规则与插件放在一起。在 FILEMAP 登记实现和使用方，有新增证明根时在项目与执行计划同步登记。停用只需移除来源变量。彻底退役时移除插件代码与登记，保留公开叶、观察记录和回执。只读 API、CLI 和 React 浏览器 都不依赖插件反序列化历史。

## 原记录与追加观察

[Lean4Human 插件](../plugins/lean4human.rs) 从已证明和已否证题目列表读取详情，分别翻页收集两种回执。基本记录的稳定 ID 使用仓库、目标摘要和提交。哈希不表示提交的到达顺序，每轮回读所有页面以补录迟到项。开销随公开页数增长。来源只提供当前状态时，无法恢复两次观察之间的变化。

每份来源快照通过 `relatedId` 引用基本记录。只保留允许永久公开的字段。对照最近一份观察，内容相同则不追加，发生变化则追加新叶。观察标识绑定上一次观察和当前数据，因此 A、B、A 是三次变化。首次扩展只反映扩展时读到的值，不能倒填成原收录时已经知道的事实。显示名变化不改写先前的身份记录。基本记录的同 ID 身份冲突仍拒绝。

`data.schemaVersion = 1` 表示通用展示约定。`type` 为来源定义的事件类型，`presentation` 提供标题、副标题与字段列表。字段有中英文标签、文本值和可选的 HTTPS 链接。Lean4Human 的字段还带稳定的 `key`，下载者据 `pullRequestNumber` 和 `acceptedSolution.pullRequestNumber` 区分来源回执与采纳对象，无需解析标签。展示数据与业务数据一起进入 Merkle 叶，读者能在原文里检查当时保存的描述。插件不提供 HTML 或脚本。页面以文本渲染，无法解释的结构降级为原文与通用标识。外链内容可能变化，链接只供回查，未收录的源码或文献不能凭链接离线复现。

例如同题 PR #2 的创建时间早于 #5，站点公开的采纳对象却是 #5。来源的公开账号、PR、提交、运行及尝试、目标摘要与采纳记录各自表示不同事实。日志不裁定首创，缺失字段不推断。源码归档、外部平台新插件与独立复跑 Lean 验证不在本轮范围。

## 账本

单服务单写者，每个新事件用一笔 SQLite 事务提交原文、完整子树和检查点。序号从零开始。按 RFC 9162 树形，空树为 SHA-256 空串，叶为 SHA-256(0x00 || entry 原始 UTF-8)，内节点为 SHA-256(0x01 || 左右子树的二进制摘要)。切勿重新序列化原文。无修改或删除接口。管理员仍可能替换整个卷，读者应交换和保留独立历史。

## 阅读和时间戳

| 只读接口 | 读者用途 |
| --- | --- |
| `/v1/checkpoint`、`/v1/checkpoint/7` | 获取最新或固定规模和根 |
| `/v1/ws` | 只读 WebSocket。连接后先发当前检查点和最近回执，任一变化时推送最新快照 |
| `/v1/entries?q=...&limit=20` | 倒序检索，按 nextBefore 传入 before |
| `/v1/snapshot/7?start=0&limit=100` | 固定规模顺序下载，按 nextStart 翻页至 null |
| `/v1/inclusion/0/7` | 核对第 0 项在规模 7 的包含路径 |
| `/v1/consistency/7/12` | 核对从 7 到 12 只追加 |
| `/v1/anchors/latest` | 查看最近已获回执的规模、根和状态，未取得时返回 404 |
| `/v1/anchors/7.txt`、`/v1/anchors/7.ots` | 下载同一规模的根文件和标准分离证明 |

### 实时更新

[实时更新路线图](https://github.com/the-omega-institute/lean4human-transparency/issues/25) 处理已打开的页面停留在旧规模的问题。例如，页面停在规模 7 时，日志提交了第 8 条记录，即使日历离线，读者也应看到规模 8。实时性从本服务提交事务算起，外部来源的采集周期不变。

```text
Ledger.append -- SQLite 提交成功 --> 检查点 ----+
    失败、重复 -> 无变化                        |
                                               +-> Axum /v1/ws -> 浏览器
日历收件或路径升级 -> 回执落库 -> 最新回执 ------+         |             |
    旧规模升级 -> 仍可按规模下载                     重连发首帧      HTTP 固定规模取证
```

服务发送 JSON 文本帧。`checkpoint` 与 `/v1/checkpoint` 同形，`anchor` 与 `/v1/anchors/latest` 同形，暂无可用回执时为 `null`。回执可落后于检查点。日历收件后立即发布 `pending`，取得路径后可在同规模发布 `upgraded`。两者均不代表服务已验证 Bitcoin 区块。客户端无需发送订阅消息。

两个写者各用 Tokio watch 保留一个最新值。网络写入不占用账本锁。慢连接可跳过中间快照，若需逐条同步，按已保存的规模从 `/v1/snapshot/{size}?start=...` 补读并核对一致性证明。服务每 25 秒发一次 Ping，下一次仍未收到 Pong 或写入超过 10 秒时结束连接。重启从两个 SQLite 库恢复快照，无需迁移卷。

在线浏览器保留首屏 HTTP 请求和手动刷新，断线后退避重连。首页按新规模读取记录，保留搜索条件。翻看旧页或固定记录时不改变所选位置。本机核验页不订阅。HTTPS 站点使用同源 WSS，代理必须允许升级连接。

### 静态浏览器

[静态前端路线图](https://github.com/the-omega-institute/lean4human-transparency/issues/16) 解决首次打开等待与重复传输。旧版在 Chrome、下行 1.6 Mbps、延迟 150 毫秒的三次独立加载中，首次内容绘制中位数为 1.97 秒，首条记录出现中位数为 2.35 秒。普通刷新仍需约 272 KB 静态资源。验收使用同样的限速和记录列表、详情元素，分别比较首次绘制与实际数据出现时间。

```text
Node 构建阶段 --> 锁定的 React 和 TypeScript --> Vite 静态产物
                                                        |
阅读者 --> Axum --> HTML、指纹脚本及样式 ------------------+
          |            | 浏览器并行读取检查点和时间戳
          +--> 公开 API --> 列表和详情 --> Web Crypto 本机重算
本地文件 --> 当前已打开的验证页 --> 与保存的根比较，不上传
```

页面没有 SSR 进程。HTML 每次重验，脚本和样式以内容指纹命名并标为一年可缓存。浏览器首次拿到 HTML 先显示加载状态，同时提前读取公开检查点和时间戳。进入本地验证的深链不预取这些数据。非预期资源名和路径拒绝访问。Docker 最终阶段只带 Rust 服务和静态文件。发布前核对镜像内页面和资源，部署时回读实际版本的脚本和样式。旧页面若在切换版本期间尚未拉取脚本，需要刷新以读取新入口。

浏览器通过 [TypeScript 和 Web Crypto](../web/src/verify.ts) 验证 SHA-256 叶与父节点，独立于 [Rust CLI](../api/src/merkle.rs)。本地核验需要 HTTPS 或 localhost，打开页面后可断网使用。浏览器以固定规模下载并检查连续性。仅用本站本次提供的两份文件能检查内部一致性，不能排除分叉。检查历史须使用先前独立保存的副本。

[时间戳服务](../api/src/anchor.rs) 把非空检查点根文件的 SHA-256 摘要交给 OpenTimestamps 公共日历聚合。链上承诺可以覆盖多个请求，区块中无需出现单个根的明文。相同规模已取得回执就不再提交。原始回执与后续路径分别追加保存，日历失败不会撤回公开记录。pending 表示日历收件，upgraded 表示取得 Bitcoin 路径。服务不自称已验证区块。读者按[核对步骤](../README.md)验证承诺至多在相应区块时已存在。时间戳不能代替原文备份，也不证明日志完整收录了所有事件。

## 发布与恢复

dev 对应 staging，main 对应 production。应用均为 apps 项目的 lean4human-log，组织、公开来源、部署凭据与持久卷隔离。staging 沿用 `/data/unsigned` 持久目录。升级前固定规模 829 的检查点和完整分页。升级后比较原分页字节，核对从 829 到新规模的一致性证明，重放新快照。启动时使用持久目录，备份时停写复制整个目录。恢复后逐项对照外部历史和根，再恢复采集。仅靠重新采集无法重建原观察时间或顺序。

合并正式发布 PR 时第二父提交必须是经过 staging 验收的 dev 提交，两端树相同。工作流按运行编号和尝试次数读取 staging 回执，提升相同镜像摘要。按 generation 条件写入，核对实际镜像、路由及页面。配置生产环境不会触发发布。部署凭据仅用于 chrono-cd。轮换时以现有组织权限设置 CD_PROJECT、CD_APP、环境对应的 CD_ORG 与 GITHUB_REF_NAME，运行 `bash infra/credentials.sh`。部署密钥有效期 90 天，验证新凭据后撤销上一把。轮换不影响日志核验。

## 更新应用模板

[固定上游](../.chrono-harness/app-template.json) 为 ChronoAIProject/chrono-app-template 的 dev。首次裁剪对照了主站与模板共同版本 `474dbee5` 到 `b946f0a5` 的差异，采用选择器的启动逻辑与工具配方，保留本仓的 API、插件、前端、单服务发布和登记。主站账号、题库、评审、研究调度及其项目专属判官均不在本仓。Copier 独立负责 [harness 更新](../.chrono-harness/USAGE.zh.md)。

在最新 dev 的 integration 分支，用独立临时目录取得两个固定的上游版本。下面只导出文件差异，不把上游分支、标签或提交并入本仓。

```sh
file=.chrono-harness/app-template.json
base=$(jq -r .revision "$file")
src=$(jq -r .repository "$file")
branch=$(jq -r .branch "$file")
git clone --single-branch --no-tags --branch "$branch" "$src" "$TEMP_TEMPLATE"
next=$(git -C "$TEMP_TEMPLATE" rev-parse HEAD)
git -C "$TEMP_TEMPLATE" merge-base --is-ancestor "$base" "$next"
git -C "$TEMP_TEMPLATE" diff --stat "$base" "$next"
git -C "$TEMP_TEMPLATE" diff --binary "$base" "$next" -- .chrono-harness/ci/bootstrap.sh .github/workflows/file-checks.yml
```

按实际消费关系审查其余路径，选定适用文件后用同一范围的 `git diff --binary` 管道输入 `git apply --check`，适用时再执行 `git apply`。有冲突时逐项移植，保留本仓登记、卷及协议。将 `revision` 更新为已核对的完整提交，执行首次设置、提交和登记检查，PR 进入 dev 后以 staging 验收。
