# Lean4Human Transparency

[预发布浏览器](https://lean4human-log-lean4human-staging.apps.nyxid.ai/explorer/) · [架构与插件](docs/architecture.zh.md) · [开发入口](.chrono-harness/USAGE.zh.md)

独立采集公开事件，按观察顺序追加原文。任何人都可以下载全量历史、重算 Merkle 根、检查追加关系。收录不代表内容真实、首创或权利归属。服务不使用日志签名密钥，不持有钱包。

## 查阅来源

打开[公开日志](https://transparency.lean4human.org/explorer/)后，Lean4Human 公开证明或否证回执时，日志订阅变更并立即按题读取，入库后更新首页，无需等待 Bitcoin 确认。断线后自动补读，并保留每轮间隔一小时的全量对账。程序可通过 [WebSocket 接口](docs/architecture.zh.md#实时更新) `wss://transparency.lean4human.org/v1/ws` 订阅最新检查点和日历回执。

点开记录查看来源快照、原始数据和验证路径。公开的账号、PR 创建时间、CI 回执及主站采纳情况分别展示。收录时间只表示本次观察。用原事件 ID 检索关联记录。原文和证明在插件停用后仍可下载。

[插件接入与部署约定](docs/architecture.zh.md#采集边界) · [本轮路线图](https://github.com/the-omega-institute/lean4human-transparency/issues/10)

## 保存和核对

打开[比特币历史](https://transparency.lean4human.org/explorer/#bitcoin)查看每批回执。假如共 10 条记录，前 8 条已有日历回执，其中前 7 条有 Bitcoin 路径，那么第 8 条在等路径，最后 2 条还没有回执。每个检查点都从序号 0 累计，不能把各批条数相加。区块链接供查阅，末条收录时间只描述日志写入。链上只承诺聚合后的摘要，原文仍需另行保存。

在浏览器下载同一规模的检查点和完整历史。将它们保存在自己的设备或独立镜像。打开本地核验页，选择待核对的历史或证明和先前保存的检查点。包含证明与完整历史使用同规模检查点，一致性证明使用起始检查点。文件在本机读取。也可用独立构建的 Rust 程序重算，成功输出终点检查点并退出 0。

```sh
cargo +1.97.0 run --locked --manifest-path api/Cargo.toml -- replay checkpoint-7.json history-7.json
cargo +1.97.0 run --locked --manifest-path api/Cargo.toml -- verify inclusion-0-7.json checkpoint-7.json
cargo +1.97.0 run --locked --manifest-path api/Cargo.toml -- verify consistency-7-12.json checkpoint-7.json
```

在 OpenTimestamps 区域下载一对文件。以规模 7 为例，`root-7.txt` 必须与重算得到的根完全相符，文件为 64 个小写十六进制字符加一个 LF。保留文件名和原始字节。用 [OpenTimestamps 客户端](https://github.com/opentimestamps/opentimestamps-client) 查看回执。日历补齐后可以重新下载证明，或升级本地副本。独立核验 Bitcoin 区块需访问已同步的 Bitcoin Core 节点，无需钱包。

```sh
ots info root-7.txt.ots
ots upgrade root-7.txt.ots
ots verify root-7.txt.ots
```

收到日历回执时仍在等待。取得 Bitcoin 路径后也要检查客户端是否报告验证成功。缺少区块数据、文件不匹配或仅有待确认回执时，不能据此认定时间戳有效。

## 本地启动

在仓库根按开发入口安装工具，准备 Rust 1.97.0。React 浏览器由 Vite 构建成静态文件，Node 只在开发和构建时使用。使用一个独立的可写数据目录。服务在端口 8080 提供 `/explorer/` 和只读 API。省略 `SOURCE_URL` 可停用 Lean4Human 采集器。每个插件有独立地址变量，省略全部来源变量即不再采集。省略 `OTS_CALENDAR` 可在本地关闭提交。

```sh
mise exec node@24.22.3 -- npm ci --prefix web
mise exec node@24.22.3 -- npm run build --prefix web
LOG_DIR="${TMPDIR:-/tmp}/lean4human-log-local" SOURCE_URL=https://lean4human.org OTS_CALENDAR=https://a.pool.opentimestamps.org \
  cargo +1.97.0 run --locked --manifest-path api/Cargo.toml
```
