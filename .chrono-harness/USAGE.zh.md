# 透明日志的仓库工具

## 首次使用

在仓库根运行 `mise trust` 和 `mise run harness-setup`。安装器使用 [Copier 答案](template-answers.yml) 选择的固定工具版本，绑定 origin 和默认分支 dev。用 `mise current` 查看版本。生成的本机工具、状态和 PR 绑定不提交。

## 验证候选

在最新 dev 上新建 feature 或 integration 分支，在 [FILEMAP](FILEMAP.json) 登记文件、使用方与测试关系，在 [项目登记](projects.json) 指定测试入口。提交后运行 `mise exec -- chrono-harness check`。退出 0 表示本地固定候选通过，非 0 时根据报告中的操作和原始诊断定位问题。远端检查在 PR 的固定合并提交上运行同一入口。

[CI 登记](ci/check.json) 按改动选择三组检查。API 和采集插件运行 Node 24 的行为测试。网页按锁文件安装、运行测试和构建。部署配置运行部署判断测试。镜像选择由 [app-jobs.sh](ci/app-jobs.sh) 调用同一文件登记判官匹配变更两端。

`mise exec -- chrono-pr pr-reminders` 显示本地提醒。需要核对特定 PR 时运行 `mise exec -- chrono-pr pr-status --pr NUMBER --head-sha SHA`。候选合并后分别核对 dev 预发布或 main 生产环境的交付。

## 分开更新应用和工具

应用模板来自 [Chrono App Template 的 dev](https://github.com/ChronoAIProject/chrono-app-template/tree/dev)。[应用模板登记](app-template.json) 保存基线。按[架构说明](../docs/architecture.zh.md)更新应用，保留本仓独立历史、签名协议与数据卷。

工具模板来自 [Chrono Harness Copier](https://github.com/chrono-harness/chrono-harness-copier)。使用干净的 integration 分支，修改工具选择时保留答案文件中的来源和版本。在根目录运行 `uvx --from copier==9.19.1 copier update --defaults --vcs-ref :current: --answers-file .chrono-harness/template-answers.yml`。核对生成差异，保留本仓的检查、工作流和部署设置，运行首次设置入口，再提交并验证候选。
