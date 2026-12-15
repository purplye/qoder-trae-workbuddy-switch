# Fork 核心规则（个人适配补丁）

本仓库是 `NextAgentX/qoder-trae-workbuddy-switch` 的 fork，**上游持续更新**。所有个人适配都必须按「将来还能无痛拉取上游更新」来写，禁止把 fork 变成无法合并的硬编码分支。

1. **上游优先，最小改动**
   - 默认保持上游行为不变；个人适配只做不可回避的增量，不改名、不重排、不删除上游文件/接口/数据结构。
   - 新能力优先做成可选开关（配置字段、命令参数、UI 选项），**默认值不改变上游语义**；不要直接改掉原有默认路径。
   - 能复用上游已有的配置、抽象、状态文件、i18n 与程序位机制就不要另起一套；上游已原生支持的能力，立刻删掉对应补丁。

2. **补丁必须可重放，不能只存在于工作区**
   - 每项个人适配都要落成 `patches/NNNN-<主题>.patch`，一个补丁只做一件事；提交信息说明目的、基线与开关位置。
   - 补丁要能相对上游基线用 `git apply -3` 重放，也要能随 `git fetch upstream && git rebase upstream/main` 直接重放/轻量解决冲突。
   - 改完补丁后同步更新 `FORK.md` 的基线、补丁清单与升级步骤；不要依赖「提交历史里知道怎么改」这种隐式记忆。

3. **不写死任何环境/个人事实**
   - 不硬编码个人机器路径、账号 uid/id、token、密钥、端口、域名、模型清单、版本号、仓库名或日志信息。
   - 仓库名从 `GITHUB_REPOSITORY` / git remote 等上游派生口径取，路径走 `home_dir()` 与既有配置目录，账号只从 `accounts.json` / 状态文件读取，文案走 i18n。
   - 确实必须有默认值时，集中成单一常量并注释来源与覆盖方式；**不要在多处复制同一个硬编码值**。

4. **优先扩展点，其次侵入上游核心**
   - 先看上游是否已有配置、参数、adapter、hook 或可选分支；必须改核心流程时保持旧签名/旧字段兼容（新增可选参数、缺省走原逻辑），并同时覆盖桌面端、服务端 API、前端的完整链路（避免只改一处造成半残）。
   - 不写「如果用户名/账号/仓库是某某才生效」的个人判断；行为由显式配置或真实状态决定（例如 CLI 未接入时不得凭默认索引伪造「当前账号」）。

5. **拉取更新前的自律**
   - 每次准备收尾前自检：`git fetch upstream` 后 `git rebase upstream/main` 是否有本补丁造成的必然冲突；补丁是否依赖了上游易变的内部细节（私有函数、文案、字段顺序）。
   - 禁止为了保留个人改动去重写/覆盖上游提交；冲突解决后按语义重新生成补丁并验证构建。
   - 构建期临时改动（如 `stamp-version` 的版本号、发布说明 version、本地签名配置）只允许临时存在，**不得提交入库**。

<!-- TRELLIS:START -->
# Trellis 协作说明

以下说明面向在本项目中工作的 AI 助手。

本项目由 Trellis 管理，工作知识位于 `.trellis/`：

- `.trellis/workflow.md` —— 开发阶段、何时创建任务、技能路由
- `.trellis/spec/` —— 按包与分层组织的编码规范（写某层代码前先读）
- `.trellis/workspace/` —— 每位开发者的日志与会话轨迹
- `.trellis/tasks/` —— 当前与归档任务（PRD、调研、jsonl 上下文）

如果你的平台提供 Trellis 命令（如 `/trellis:finish-work`、`/trellis:continue`），优先使用命令而不是手工步骤；并非所有平台都暴露这些命令。

如果你使用 Codex 或其他支持 Agent 的工具，项目级辅助内容还可能位于：

- `.agents/skills/` —— 可复用的 Trellis 技能
- `.codex/agents/` —— 可选的自定义子 Agent

由 Trellis 管理。本区块之外的编辑会被保留；本区块之内的编辑可能被未来的 `trellis update` 覆盖。

<!-- TRELLIS:END -->

## UI 组件规范

- 前端 UI 优先使用项目现有的 shadcn 组件并进行组合，再考虑编写自定义交互基础组件。
- 缺少所需组件时，补充匹配的 shadcn/Radix 组件并封装在 `src/components/ui/` 下，确保样式、可访问性、焦点管理和行为一致。
- 只有 shadcn 组件及其组合 API 无法满足需求时才写自定义组件，写之前先记录原因。
- 自定义 UI 仍须复用项目的 Rhea 主题 token、间距、圆角、状态与可访问性约定。已有合适 shadcn 组件时，不得用 `details/summary` 等原生交互捷径替代。

## Git 提交语言

- 使用 Conventional Commit 类型前缀，如 `feat:`、`fix:`、`docs:`。
- 提交标题与正文默认用中文；只有用户明确要求时才用英文。

## 并行提交（同一工作树里还有别人的改动时）

这个仓库**经常有两个及以上会话同时改同一个 checkout**。`git status` 里出现你不认识的文件时，
先判断归属，再动手 —— 别 `git add -A`，也别 `git checkout -- <file>`（会直接抹掉对方未提交的工作）。

三种情形，三种做法：

| 情形 | 做法 |
|:--|:--|
| 你改的文件**没有**别人的 hunk | 正常 `git add <你的文件>` 后提交；**共享 index 里若有别人已暂存的条目**，见下面第 3 行 |
| 同一文件里既有你的 hunk 又有别人的 | `git diff -- <file>` 切出 patch，按 `@@` 序号只取自己的（`awk '/^@@/{n++} n<=K'`），再 `git apply --cached`（只进暂存区、不动工作树） |
| 想提交时**共享 index 混着别人的暂存**，或要改写已有提交 | 用**独立 index + plumbing**，全程不碰 `.git/index` 与工作树 |

独立 index 的完整姿势（**不要**用 `git commit`，它会连带别人的暂存一起提交）：

```bash
export GIT_INDEX_FILE="$PWD/.git/index.tmp"   # 独立 index
git read-tree HEAD                            # 以当前提交为底
BLOB=$(git hash-object -w <你的文件>)          # 或 update-index --cacheinfo 取历史版本
git update-index --cacheinfo 100644,$BLOB,<你的文件>
TREE=$(git write-tree)
git diff-tree -r --name-status HEAD^{tree} "$TREE"   # ★ 先自证「差异只有我要改的」
git commit-tree "$TREE" -p HEAD -F msg.txt
git update-ref refs/heads/<branch> <new-commit>
rm -f .git/index.tmp                          # ⚠️ 必须用相对路径
```

三个坑：

- **`rm` 用绝对 Windows 路径会被安全护栏拦下**（`[SAFE_DELETE_INVALID_PATH] embedded drive prefix`），
  而且会让整条 `&&` 链**中断**（后面的 `git log` 之类全不执行，看起来像提交失败）。
- **rename 型冲突不要靠改文件内容解决**：如果对方正在把 `A` 改名/删除成 `B`，正确做法是让你的提交
  **完全不碰 `A`**；否则无论谁先合都会撞。
- 改写已推送的 PR 分支用 `git push --force-with-lease`，**不要** `--force`。

提交后三个自查：① `git diff-tree` 差异清单 = 你打算改的文件；② `git status` 里别人的条目**仍然在**；
③ `git show --stat HEAD` 不包含别人的文件。

## 文档规范（Documentation Layout）

`docs/` 按**生命周期**分区，入口是 [`docs/README.md`](docs/README.md)（文档地图）。**新增或移动文档前先读它。**

| 目录 | 放什么 | 更新策略 |
|:--|:--|:--|
| `docs/guides/` | 安装、开发、客户端接入步骤 | 跟版本更新 |
| `docs/policies/` | 许可、免责声明（README 引用） | 极少 |
| `docs/specs/` | 现行架构与决策（`PLAN.md` / `P*-ARCH.md` / `DECISIONS.md` / `VOCABULARY.md`） | **改行为就同步改** |
| `docs/history/` | 已完结的一次性报告（审计、探针、调研、旧方案） | **只读，不再改** |
| `docs/prototype/` | 原型 + JSDOM 校验套件 | 新交互先进这里 |
| `docs/releases/` | 每版发布说明（`gen-release-notes.mjs` 约定路径） | 每版一篇 |

硬性约定：

- **`docs/prototype/` 不是普通文档**：`scripts/check-scope-registry.cjs` 会直接读取其中的 `demo-app.js` 与 `buddy-switch-prototype.html`。改名或移动必须同步改脚本，否则 `npm run build` 会红。
- **不要新建同义文档**：`docs/specs/` 里已有主题就直接改那一篇；确认过时才新开，并在首段写状态行（`> 状态：现行 / 待拍板 / 实施中`）。
- **一次性文档带日期**（`xxx-2026-10-17.md`），完结后移入 `docs/history/` 并加 `> 状态：只读历史` 头。
- **移动/新增文档后必须更新 `docs/README.md` 的表格**——索引与文件不同步比没有索引更坏。
- 代码注释引用设计依据时写**仓库相对路径**（`docs/specs/P5-ARCH.md`），不要写裸文件名。