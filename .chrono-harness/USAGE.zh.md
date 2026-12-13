# 透明日志的仓库工具

## 首次使用

在仓库根运行 `mise trust` 和 `mise run harness-setup`。安装器使用 [Copier 答案](template-answers.yml) 选择的固定工具版本，绑定 origin 和默认分支 dev。用 `mise current` 查看版本。生成的本机工具、状态和 PR 绑定不提交。

## 验证候选

在最新 dev 上新建 feature 或 integration 分支，在 [FILEMAP](FILEMAP.json) 登记文件、使用方与测试关系，在 [项目登记](projects.json) 指定测试入口。提交后运行 `mise exec -- chrono-harness check`。退出 0 表示本地固定候选通过，非 0 时根据报告中的操作和原始诊断定位问题。远端检查在 PR 的固定合并提交上运行同一入口。

[CI 登记](ci/check.json) 按改动选择三组检查。API（含采集插件）和部署工具使用 Rust 1.97.0 及 Cargo 锁文件。契约判官检查生产源码和测试关系，Verus 验证登记的生产判断。静态浏览器由 mise 提供 Node 24.22.3，使用 npm ci 安装锁定依赖，运行 TypeScript 行为测试、类型检查和 Vite 构建。镜像选择由 [app-jobs.sh](ci/app-jobs.sh) 调用同一文件登记判官匹配变更两端。

`mise exec -- chrono-pr pr-reminders` 显示本地提醒。需要核对特定 PR 时运行 `mise exec -- chrono-pr pr-status --pr NUMBER --head-sha SHA`。候选合并后分别核对 dev 预发布或 main 生产环境的交付。

## Rust 生产判断与 Verus

在各项目的 `src/policy.rs` 或插件的 `plugins/lean4human_policy.rs` 和 API 的 `src/anchor_policy.rs` 写明业务返回值、拒绝和边界前提，用 `ensures` 直接约束生产实现。变更其他生产文件时，业务判断应提取并接入证明根。调用操作系统、数据库、加密库或传输协议的边界，逐函数说明外部事实与调用的已证明规则。用 `mise exec -- chrono-judge-registration rust-contracts .chrono-harness/config.json api` 读取 API 的契约遗漏或边界指纹诊断；部署使用项目 ID `infra`。

[项目登记](projects.json) 中的 `verify.api`、`verify.anchor`、`verify.lean4human`、`verify.infra` 均启用 `--no-cheating` 和 `--no-external-by-default`。固定候选检查同时验证契约和测试。单跑边界诊断不能证明 Verus 通过。

## 分开更新应用和工具

应用模板来自 [Chrono App Template 的 dev](https://github.com/ChronoAIProject/chrono-app-template/tree/dev)。[应用模板登记](app-template.json) 保存基线。按[架构说明](../docs/architecture.zh.md)更新应用，保留本仓独立历史、公开记录、树根和时间戳回执。

工具模板来自 [Chrono Harness Copier](https://github.com/chrono-harness/chrono-harness-copier)。使用干净的 integration 分支，修改工具选择时保留答案文件中的来源和版本。在根目录运行 `uvx --from copier==9.19.1 copier update --defaults --vcs-ref :current: --answers-file .chrono-harness/template-answers.yml`。核对生成差异，保留本仓的检查、工作流和部署设置，运行首次设置入口，再提交并验证候选。
