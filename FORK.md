# Fork 档案

- 上游：`NextAgentX/qoder-trae-workbuddy-switch`（GitHub）
- GitHub fork：`purplye/qoder-trae-workbuddy-switch`
- CNB 主仓备份（origin）：`xyzheng/buddy-switch`
- 基线：`v2026.12.152111`（上游 `main`，`91fe172`）
- 本地应用：`/Applications/BuddySwitch.app`

## 本地改造

把原 `forks/WorkBuddy Shift` 的「切号后清空会话归属（所有账号共享同一份）」补丁（路径 C）移植到 BuddySwitch：

- `crates/buddy-switch-core/src/modules/session_share.rs`
  - 切号前先备份整库到 `~/.buddy-switch/backups/session-share/<ms>`；
  - 单事务把存活 `sessions.user_id` 置 `''`（跳过 Claw 工作区）；
  - 合并同名同路径的 `spaces`（留会话最多、其次最早创建者），`spaces.user_id` 改写成目标账号；
  - 只改 `sessions.user_id/space_id` 与 `spaces.user_id/deleted_at`，不动正文、用量与云端映射。
- `switch.rs`：新增 `switch_account_cross_with_sync_and_share(..., share_sessions)`；旧入口保持不共享会话。
- Tauri 命令、服务端 `/switch/remote` 与前端 `api.switchAccount` 透传 `shareSessions`。
- 前端切号弹窗新增开关，设置页新增「切换账号时默认清空会话归属」偏好（`switch_config.json` 的 `share_sessions_by_default`）。
- 复制/关联会话的归属判据放宽为「当前账号或空归属」，与共享后的数据一致。

补丁文件：`patches/0001-share-sessions-on-switch.patch`（相对基线 `HEAD`，`git apply -3` 可重放）。

## 跟随上游更新

1. `git fetch upstream && git rebase upstream/main`（`main` 上只保留本改造提交，冲突按 `session_share.rs` / `switch.rs` / 弹窗三处适配）。
2. 若需从基线重放：`git apply -3 patches/0001-share-sessions-on-switch.patch`。
3. 改完后重生成补丁：`git diff <上游基线>..HEAD -- crates src src-tauri > patches/0001-share-sessions-on-switch.patch`（排除 `patches/` 与 `FORK.md`）。

## 本地构建（macOS）

```sh
npm ci
sh scripts/stamp-version.sh --tag v<与上游最新 release 相同>
# 内置版本说明的 version 字段同步为同一版本（仅本地构建用，不提交）
zsh scripts/package-macos.sh   # macOS 自带 bash 3.2 解析中文标点后的 `$KEY，` 会报 unbound variable，用 zsh 跑
```

- 没有 `~/.buddy-switch/buddy-switch-updater.key` 时脚本会关闭 updater 产物签名，仅产 `.app`，`fix-app.sh` 做 adhoc 签名。
- 本机应用版本号与上游最新 release 对齐，避免原生 updater 把补丁版当成旧版覆盖；上游发新版后点更新仍会装上官方版，需按上面的流程重放补丁并重新构建。