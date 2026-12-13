# Lean4Human Transparency

[浏览公开事件](https://lean4human-log-lean4human.apps.nyxid.ai/explorer/) · [预发布](https://lean4human-log-lean4human-staging.apps.nyxid.ai/explorer/) · [架构与接入](docs/architecture.zh.md) · [开发入口](.chrono-harness/USAGE.zh.md)

透明日志独立收录公开事件。可以搜索提交、查看原始数据、下载证明，在浏览器中核验历史。收录次序不裁定权利归属。请从可信渠道固定公钥并保存历史检查点。

先使用开发入口安装工具。运行时需要 Node 24、独立的可写持久目录和一个公开 HTTPS 来源。网页构建后由同一个服务提供。

```sh
mise exec node@24 -- npm ci --prefix web
mise exec node@24 -- npm run build --prefix web
LOG_DIR="$VOLUME" SOURCE_URL=https://lean4human.org PORT=8080 mise exec node@24 -- node api/main.ts
```

首次用空目录启动会创建日志及密钥。浏览器打开 `/explorer/`。普通 HTTP 客户端可通过 `/v1/key` 和 `/v1/checkpoint` 获取公钥与检查点，`/v1/inclusion/0/7` 查询规模 7 的第一项及路径，`/v1/consistency/7/12` 查询两个规模间的一致性证明。使用已固定的公钥和下载的 JSON 离线验证，成功时输出终点检查点并退出 0。

```sh
mise exec node@24 -- node api/verify.ts "$PINNED_KEY" inclusion.json
mise exec node@24 -- node api/verify.ts "$PINNED_KEY" consistency.json saved-checkpoint.json
```
