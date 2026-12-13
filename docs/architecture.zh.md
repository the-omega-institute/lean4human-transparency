# 服务边界与更新

[需求与验收](https://github.com/the-omega-institute/lean4human-transparency/issues/1) · [主站迁出](https://github.com/the-omega-institute/lean4human/issues/1246)

## 用户和数据

研究者要找到一份公开回执，下载后在本地验证记录与历史。站点写入流程不可依赖日志的可用性。记录来自公开接口，仅表示在一次采集时观察到的事实。时间为观察时间，序号从零开始。不会根据这些数据判断真实性或优先权。

```text
公开站点 <-- 分页 GET -- plugins/ -- 稳定 ID 和公开字段 --> api/ledger
                                | 失败                 | 单事务
                                +-- 继续其他插件         v
web/ 浏览器 <-- 只读事件、路径和签名 -- api/server <-- SQLite 和独立签名密钥
  +-- 保存证明、独立固定公钥 --> 本地验签、包含验证与历史一致性验证
```

- **核心。** 复用主站 `0ee50deb` 文件快照中的日志协议和 SQLite 结构。单容器单写者，每次新增事件在一笔事务提交原始 JSON、完整子树和签名检查点。使用 RFC 9162 的 SHA-256 树，叶为 `entry` 的 UTF-8 原文，Ed25519 签名覆盖协议、规模和根。服务端不提供历史修改接口。应用权限不能防止主机管理员替换整卷，读者需要保存旧检查点并交换核对。
- **接入。** 在 `plugins/` 新增实现并在 `plugins/index.ts` 显式登记唯一来源名。插件只读来源，按 `name:来源事件标识` 传入稳定 ID，字段必须属于可永久公开的白名单，响应取消信号，外部请求须有超时。重复 ID 和相同内容只收录一次，同 ID 异文报告冲突。更正使用新 ID 引用旧事件。没有任意脚本上传或动态加载。
- **首个插件。** 每轮回读已解决题与证明、否证页。按仓库、目标摘要、提交去重。提交哈希不表示抵达顺序，回读旧页能补录迟到记录。来源已覆盖的数据无法补回。运行成本随页数增长。定时器在上一轮结束后等待一小时，错误不阻塞读者。
- **阅读与验证。** React 和 Vite 独立构建，单容器分发 `web/dist`。按序号降序查询 `/v1/entries?limit=20&q=...`，用返回的 `nextBefore` 作为下一页 `before`。客户端独立验证原始文件，防止以服务端自报代替本地验签。

## 发布与迁移

使用 .chrono-harness 登记的按变更检查。主仓已有 Git 历史不随文件快照导入。首批迁移沿用 staging 原应用、`history` 卷、`/data` 路径和原来源，保存检查点 829 与独立公钥，验收新进程启动、回读、旧签名及一致性后再撤回主站代码。生产使用独立卷和来源，禁止拷贝预发布私钥。备份时停写后保存整个目录，恢复或回退时沿用同一身份。丢失密钥或节点校验失败时停止并核对备份，禁止自动换钥。

GitHub 分支 dev、main 分别部署到 staging、production，使用项目 apps 的 lean4human-log。合并发布 PR 时第二父提交必须是经过 staging 验收的 dev 提交，两端树相同。只提升相同镜像摘要。每次部署按 generation 条件写入，核对实际镜像、服务路由及网页，保存有期限的签名外部证明与运行回执。环境密钥仅允许操作本应用。轮换时以已有组织权限设置 CD_PROJECT、CD_APP、环境对应的 CD_ORG 与 GITHUB_REF_NAME，执行 `bash infra/credentials.sh`。部署密钥有效期 90 天，验证新密钥工作后撤销上一把。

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
