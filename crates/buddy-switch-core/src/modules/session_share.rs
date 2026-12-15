//! 会话多账号共享（路径 C）：会话归属清空、项目只留一条并跟着当前账号走。
//!
//! 客户端的两个口径不同（均取自客户端本体）：
//! - 会话列表：`user_id = 当前账号 OR user_id 为空`，所以清空后**任何账号都看到同一份会话**；
//! - 项目列表：只列 `user_id = 当前账号` 的项目，**置空的项目不会出现在侧栏**。
//!
//! 因此会话清空归属，项目反过来：同名多条合并成一条（会话最多者留任），
//! 再把这条的 `user_id` 改写成这次登录的账号。切号时执行，侧栏就始终只有一个该项目。
//!
//! # 为什么项目也要合并
//!
//! `spaces` 是按账号隔离的：同一个目录在每个账号下各有一条 `code`，id 互不相同。
//! 不合并的话，会话会按各自 `space_id` 散落到多个同名项目里。
//!
//! # 边界
//!
//! - 只改 `sessions.user_id / space_id` 与 `spaces.user_id / deleted_at`；正文、用量记录、
//!   云端映射行（`edge_sync_mapping`）一概不动，云端归属仍记在原来的 `convmsg:{uid}` 通道上。
//! - 只处理存活行（`deleted_at IS NULL` 的会话、`deleted_at < 0` 的项目）。
//! - Claw 工作区绑定 IM 渠道账号，跳过不动。
//! - 写前必须先关客户端并拿到档位操作锁：这是与复制/同步共用的一条生命周期约束。

use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;

use crate::modules::config::now_ms;
use crate::modules::linked_workbuddy::{SessionPaths, WbVariant};
use crate::modules::process;
use crate::modules::region::Region;
use crate::modules::session;
use crate::modules::session_link;

/// 把当前档位的全部本地会话改成共享、项目归属交给这次登录的账号。
///
/// 项目行只有一条：`spaces.user_id` 必须等于当前登录账号，项目才会出现在侧栏，
/// 所以切号时把它改写成目标账号，而不是置空。
pub fn share_sessions_for_switch(region: Region, owner_uid: &str) -> Result<Value, String> {
    let variant = WbVariant::for_region(region);
    let store = session::ensure_link_store()?;
    let paths = SessionPaths {
        store_root: store.store_root,
        ..SessionPaths::for_variant(variant)
    };
    if process::is_workbuddy_running_for_session_write(region) {
        return Err("会话数据正被客户端占用，请先关闭 WorkBuddy 再共享".to_string());
    }
    // 与复制 / 同步共用同一把档位操作锁：不允许与其它会话写入交错。
    let _ops_lock = session_link::try_acquire_variant_ops_lock(&paths, variant)?;
    // 复查：锁前未运行、拿锁后客户端被拉起的情况在这里拦住。
    if process::is_workbuddy_running_for_session_write(region) {
        return Err("会话数据正被客户端占用，请先关闭 WorkBuddy 再共享".to_string());
    }
    share_sessions_in(&paths, region, owner_uid)
}

/// 实现：先备份整库，再在单个事务里清空归属并合并同名项目。
fn share_sessions_in(
    paths: &SessionPaths,
    region: Region,
    owner_uid: &str,
) -> Result<Value, String> {
    let db = paths.workbuddy_db();
    if !db.is_file() {
        return Err("会话数据不存在，未共享".to_string());
    }
    // 备份不可信就不写（与复制同一条前置条件）。
    let backup_dir = paths
        .store_root
        .join("backups")
        .join("session-share")
        .join(now_ms().to_string());
    let backup = session::backup_workbuddy_db(region, &backup_dir)?
        .ok_or_else(|| "会话数据不存在，未共享".to_string())?;

    let mut conn =
        session::open_db(&db, false).ok_or_else(|| format!("打开数据库失败：{}", db.display()))?;
    if !session::table_exists(&conn, "sessions") {
        return Err("会话数据缺少数据表，未共享".to_string());
    }
    let total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE deleted_at IS NULL",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("统计会话失败：{error}"))?;
    let (to_share, skipped_claw) = sharable_session_ids(&conn)?;

    let tx = conn
        .transaction()
        .map_err(|error| format!("开启事务失败：{error}"))?;
    {
        let mut stmt = tx
            .prepare("UPDATE sessions SET user_id = '' WHERE id = ?1")
            .map_err(|error| format!("准备写入失败：{error}"))?;
        for id in &to_share {
            stmt.execute([id])
                .map_err(|error| format!("写入会话 {id} 失败：{error}"))?;
        }
    }
    let project = merge_project_groups(&tx, now_ms(), owner_uid)?;
    tx.commit().map_err(|error| format!("提交失败：{error}"))?;
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE)");

    Ok(json!({
        "total": total,
        "shared": to_share.len() as i64,
        "skippedClaw": skipped_claw,
        "backup": backup.to_string_lossy(),
        "project": project,
    }))
}

/// 需要清空归属的会话：存活本地行，跳过 Claw 工作区。
fn sharable_session_ids(conn: &Connection) -> Result<(Vec<String>, i64), String> {
    let mut to_share = Vec::new();
    let mut claw = 0i64;
    let mut stmt = conn
        .prepare(
            "SELECT id, cwd FROM sessions \
             WHERE deleted_at IS NULL AND COALESCE(user_id, '') <> ''",
        )
        .map_err(|error| format!("读取会话失败：{error}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(|error| format!("读取会话失败：{error}"))?;
    for row in rows {
        let (id, cwd) = row.map_err(|error| format!("读取会话失败：{error}"))?;
        if cwd.as_deref().is_some_and(session::is_claw_workspace) {
            claw += 1;
        } else {
            to_share.push(id);
        }
    }
    Ok((to_share, claw))
}

/// 一条存活项目（`spaces`）行；`sessions` 是它名下存活本地会话数。
struct SpaceRow {
    id: String,
    path: String,
    created: i64,
    sessions: i64,
}

/// 同名项目合并成一条并清空归属。
///
/// 分组口径：先按 `name`，再按 `primary_folder_path`；**路径为空**的项目并入该名下会话
/// 最多的那一组（历史库里早期项目常常没写路径）。组内留任者取会话最多、其次最早创建的那条。
fn merge_project_groups(conn: &Connection, now: i64, owner_uid: &str) -> Result<Value, String> {
    if !session::table_exists(conn, "spaces") {
        return Ok(json!({ "skipped": "无项目表" }));
    }
    if !session::column_exists(conn, "spaces", "status")
        || !session::column_exists(conn, "spaces", "deleted_at")
    {
        return Ok(json!({ "skipped": "项目表结构不匹配" }));
    }
    let mut by_name: BTreeMap<String, Vec<SpaceRow>> = BTreeMap::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT sp.id, sp.name, COALESCE(sp.primary_folder_path, ''), sp.created_at, \
                   (SELECT COUNT(*) FROM sessions s WHERE s.space_id = sp.id \
                      AND s.deleted_at IS NULL AND s.transport = 'local') \
                 FROM spaces sp WHERE sp.deleted_at < 0 AND sp.status = 'active'",
            )
            .map_err(|error| format!("读取项目失败：{error}"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .map_err(|error| format!("读取项目失败：{error}"))?;
        for row in rows {
            let (id, name, path, created, sessions) =
                row.map_err(|error| format!("读取项目失败：{error}"))?;
            by_name.entry(name).or_default().push(SpaceRow {
                id,
                path,
                created,
                sessions,
            });
        }
    }

    let has_folders = session::table_exists(conn, "space_folders");
    let mut merged_projects = 0i64;
    let mut merged_spaces = 0i64;
    let mut moved = 0i64;
    for (_name, members) in by_name {
        if members.len() == 1 {
            let only = &members[0];
            conn.execute(
                "UPDATE spaces SET user_id = ?1 WHERE id = ?2 AND user_id <> ?1",
                rusqlite::params![owner_uid, only.id],
            )
            .map_err(|error| format!("写入项目失败：{error}"))?;
            continue;
        }
        // 先按路径分桶，空路径的项目挂到会话最多的桶上。
        let mut by_path: BTreeMap<String, Vec<SpaceRow>> = BTreeMap::new();
        let mut empties: Vec<SpaceRow> = Vec::new();
        for member in members {
            if member.path.is_empty() {
                empties.push(member);
            } else {
                by_path.entry(member.path.clone()).or_default().push(member);
            }
        }
        let mut buckets: Vec<Vec<SpaceRow>> = by_path.into_values().collect();
        if !empties.is_empty() {
            if buckets.is_empty() {
                buckets.push(empties);
            } else {
                let mut best = 0;
                let mut best_n = i64::MIN;
                for (index, bucket) in buckets.iter().enumerate() {
                    let n: i64 = bucket.iter().map(|m| m.sessions).sum();
                    if n > best_n {
                        best_n = n;
                        best = index;
                    }
                }
                buckets[best].extend(empties);
            }
        }

        for bucket in buckets {
            if bucket.len() == 1 {
                let only = &bucket[0];
                conn.execute(
                    "UPDATE spaces SET user_id = ?1 WHERE id = ?2 AND user_id <> ?1",
                    rusqlite::params![owner_uid, only.id],
                )
                .map_err(|error| format!("写入项目失败：{error}"))?;
                continue;
            }
            let mut canonical = 0;
            for (index, member) in bucket.iter().enumerate() {
                let current = &bucket[canonical];
                if member.sessions > current.sessions
                    || (member.sessions == current.sessions && member.created < current.created)
                {
                    canonical = index;
                }
            }
            let keep = &bucket[canonical];
            for (index, member) in bucket.iter().enumerate() {
                if index == canonical {
                    continue;
                }
                moved += conn
                    .execute(
                        "UPDATE sessions SET space_id = ?1 WHERE space_id = ?2 \
                           AND deleted_at IS NULL AND transport = 'local'",
                        [&keep.id, &member.id],
                    )
                    .map_err(|error| format!("改写会话项目失败：{error}"))?
                    as i64;
                if has_folders {
                    conn.execute(
                        "INSERT OR IGNORE INTO space_folders (space_id, path, sort_order) \
                           SELECT ?1, path, sort_order FROM space_folders WHERE space_id = ?2",
                        [&keep.id, &member.id],
                    )
                    .map_err(|error| format!("合并项目目录失败：{error}"))?;
                    conn.execute(
                        "DELETE FROM space_folders WHERE space_id = ?1",
                        [&member.id],
                    )
                    .map_err(|error| format!("清理项目目录失败：{error}"))?;
                }
                conn.execute(
                    "UPDATE spaces SET deleted_at = ?1 WHERE id = ?2",
                    rusqlite::params![now, member.id],
                )
                .map_err(|error| format!("删除重复项目失败：{error}"))?;
                merged_spaces += 1;
            }
            conn.execute(
                "UPDATE spaces SET user_id = ?1 WHERE id = ?2 AND user_id <> ?1",
                rusqlite::params![owner_uid, keep.id],
            )
            .map_err(|error| format!("写入项目失败：{error}"))?;
            merged_projects += 1;
        }
    }

    let projects: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM spaces WHERE deleted_at < 0 AND status = 'active'",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    Ok(json!({
        "projects": projects,
        "mergedProjects": merged_projects,
        "mergedSpaces": merged_spaces,
        "sessionsMoved": moved,
    }))
}

/// 单测入口：直接对指定库执行，不探测进程、不取锁。
#[cfg(test)]
fn share_sessions_at_db(db: &Path, owner_uid: &str) -> Result<(i64, i64), String> {
    let conn = Connection::open(db).map_err(|error| error.to_string())?;
    let (to_share, claw) = sharable_session_ids(&conn)?;
    for id in &to_share {
        conn.execute("UPDATE sessions SET user_id = '' WHERE id = ?1", [id])
            .map_err(|error| error.to_string())?;
    }
    merge_project_groups(&conn, now_ms(), owner_uid)?;
    Ok((to_share.len() as i64, claw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-share-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("workbuddy.db")
    }

    fn setup_db(db: &Path) {
        let conn = Connection::open(db).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY, cwd TEXT NOT NULL, user_id TEXT NOT NULL,
                title TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
                deleted_at INTEGER, transport TEXT NOT NULL DEFAULT 'local', space_id TEXT
            );
            CREATE TABLE spaces (
                id TEXT PRIMARY KEY, user_id TEXT NOT NULL, name TEXT NOT NULL,
                primary_folder_path TEXT, created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL, deleted_at INTEGER NOT NULL DEFAULT -1,
                status TEXT NOT NULL DEFAULT 'active'
            );
            CREATE TABLE space_folders (
                space_id TEXT NOT NULL, path TEXT NOT NULL, sort_order INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (space_id, path)
            );
            INSERT INTO sessions VALUES
                ('s-a', '/ws/a', 'uid-a', 'A', 1, 10, NULL, 'local', 'sp-a'),
                ('s-b', '/ws/a', 'uid-b', 'B', 2, 11, NULL, 'local', 'sp-b'),
                ('s-c', '/ws/claw', 'uid-a', 'Claw', 3, 12, NULL, 'local', NULL),
                ('s-del', '/ws/a', 'uid-a', 'Deleted', 4, 13, 99, 'local', 'sp-a');
            INSERT INTO spaces VALUES
                ('sp-a', 'uid-a', 'proj', '/ws/a', 100, 200, -1, 'active'),
                ('sp-b', 'uid-b', 'proj', '/ws/a', 50, 201, -1, 'active'),
                ('sp-x', 'uid-a', 'other', '/ws/x', 60, 202, -1, 'active');
            INSERT INTO space_folders VALUES ('sp-a', '/ws/a', 0), ('sp-b', '/ws/b', 1);",
        )
        .unwrap();
    }

    #[test]
    fn clears_live_session_owner_skips_claw_and_deleted() {
        let db = fixture("sessions");
        setup_db(&db);
        let (shared, claw) = share_sessions_at_db(&db, "uid-target").unwrap();
        assert_eq!(shared, 2);
        assert_eq!(claw, 1);
        let conn = Connection::open(&db).unwrap();
        let owner = |id: &str| -> String {
            conn.query_row("SELECT user_id FROM sessions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(owner("s-a"), "");
        assert_eq!(owner("s-b"), "");
        assert_eq!(owner("s-c"), "uid-a");
        assert_eq!(owner("s-del"), "uid-a");
    }

    #[test]
    fn merges_same_name_same_path_projects_to_target_owner() {
        let db = fixture("projects");
        setup_db(&db);
        share_sessions_at_db(&db, "uid-target").unwrap();
        let conn = Connection::open(&db).unwrap();
        let (owner, deleted): (String, i64) = conn
            .query_row(
                "SELECT user_id, deleted_at FROM spaces WHERE id = 'sp-b'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(owner, "uid-target");
        assert_eq!(deleted, -1);
        let (dup_deleted, dup_owner): (i64, String) = conn
            .query_row(
                "SELECT deleted_at, user_id FROM spaces WHERE id = 'sp-a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(dup_deleted >= 0);
        assert_eq!(dup_owner, "uid-a");
        let moved: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE space_id = 'sp-b'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(moved, 2);
        let other_owner: String = conn
            .query_row("SELECT user_id FROM spaces WHERE id = 'sp-x'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(other_owner, "uid-target");
    }
}
