// 把各接口的响应转换为表格行和页面状态，保留操作所需的原始路径、名称与标识。
use super::*;
use api::{
    file::{api as files, params::*},
    sync::api as sync,
};
use serde::Deserialize;

#[derive(Default, Clone)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub key: String,
}
#[derive(Default)]
pub struct Grid {
    pub title: &'static str,
    pub description: String,
    pub cols: Vec<&'static str>,
    pub widths: Vec<i32>,
    pub rows: Vec<Vec<String>>,
    pub items: Vec<Item>,
    pub total: i64,
    pub parent: String,
    pub local: String,
    pub remote: String,
    pub direction: String,
}
impl Grid {
    pub fn new(title: &'static str, desc: &str, cols: &[(&'static str, i32)]) -> Self {
        Self {
            title,
            description: desc.into(),
            cols: cols.iter().map(|c| c.0).collect(),
            widths: cols.iter().map(|c| c.1).collect(),
            ..Default::default()
        }
    }
    // 可操作的行必须与原始条目一一对应，避免从格式化后的显示文本反推参数。
    fn add(&mut self, row: Vec<String>, item: Item) {
        self.rows.push(row);
        self.items.push(item);
    }
}
pub fn size(n: i64) -> String {
    let mut num = n.max(0) as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if num < 1024. || unit == "TiB" {
            return format!("{num:.1} {unit}");
        }
        num /= 1024.;
    }
    unreachable!()
}
#[derive(Deserialize)]
struct Shares {
    list: Option<Vec<Share>>,
    total: i64,
}
#[derive(Deserialize)]
struct Share {
    file_name: String,
    file_size: i64,
    share_code: String,
    status: i32,
    expire_time: String,
    created_at: String,
}
pub async fn load(client: &ApiClient, query: &Query) -> Result<Grid, String> {
    let page = query.page;
    let path = query.path.clone();
    let mut g = match query.mode.as_str() {
        // 分配空间前接口可成功返回空数据。仅在目标目录可用时设置 remote，供界面启用上传。
        "upload-space" => {
            let space: Option<Value> = check(client.get("/storage/space", None).await?)?;
            let mut g = Grid::new(
                "上传管理",
                "尚未分配上传空间，请联系管理员。",
                &[
                    ("上传目录", 260),
                    ("用量", 120),
                    ("配额", 120),
                    ("文件数", 110),
                    ("状态", 140),
                ],
            );
            if let Some(space) = space {
                let target = space["default_path"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    .or_else(|| space["path"].as_str())
                    .unwrap_or_default();
                let status = if space["enabled"] != true {
                    "未启用"
                } else if space["frozen"] == true {
                    "已冻结"
                } else if target.is_empty() {
                    "缺少目录"
                } else {
                    g.remote = target.into();
                    "可用"
                };
                g.description = "在个人空间上传文件，进度可在传输列表查看".into();
                g.total = 1;
                g.rows.push(vec![
                    target.into(),
                    size(space["used_bytes"].as_i64().unwrap_or(0)),
                    size(space["quota_bytes"].as_i64().unwrap_or(0)),
                    space["file_count"].to_string(),
                    status.into(),
                ]);
            }
            g
        }
        "files" => {
            let d = data(
                files::traverse_directory(
                    client,
                    TraverseDirectoryParams {
                        path,
                        page,
                        page_size: 50,
                    },
                )
                .await?,
            )?;
            let mut g = Grid::new(
                "文件管理",
                &d.current_path,
                &[
                    ("文件名称", 270),
                    ("类型", 100),
                    ("大小", 130),
                    ("修改时间", 200),
                ],
            );
            g.parent = d.parent_path;
            g.total = d.total_count.into();
            for f in d.items {
                let kind = if f.is_dir {
                    "文件夹".into()
                } else {
                    f.extension
                };
                g.add(
                    vec![
                        f.name.clone(),
                        kind,
                        if f.is_dir { "—".into() } else { size(f.size) },
                        f.mod_time,
                    ],
                    Item {
                        path: f.path,
                        name: f.name,
                        dir: f.is_dir,
                        ..Default::default()
                    },
                );
            }
            g
        }
        "shares" => {
            let d: Shares = data(
                client
                    .post(
                        "/file/share-link/list",
                        &json!({"pageNum":page,"pageSize":50}),
                    )
                    .await?,
            )?;
            let mut g = Grid::new(
                "分享管理",
                "已创建的分享链接与有效期",
                &[
                    ("文件名称", 220),
                    ("大小", 110),
                    ("状态", 90),
                    ("到期时间", 180),
                    ("创建时间", 180),
                ],
            );
            g.total = d.total;
            for f in d.list.unwrap_or_default() {
                let status = match f.status {
                    1 => "有效",
                    2 => "已撤销",
                    _ => "已过期",
                };
                g.add(
                    vec![
                        f.file_name.clone(),
                        size(f.file_size),
                        status.into(),
                        f.expire_time,
                        f.created_at,
                    ],
                    Item {
                        name: f.file_name,
                        key: if f.status == 1 {
                            f.share_code
                        } else {
                            String::new()
                        },
                        ..Default::default()
                    },
                );
            }
            g
        }
        "history" => {
            let d = data(
                files::get_download_history(
                    client,
                    DownloadHistoryParams {
                        page_num: page,
                        page_size: 50,
                    },
                )
                .await?,
            )?;
            let mut g = Grid::new(
                "传输列表",
                "下载历史",
                &[
                    ("文件名称", 240),
                    ("大小", 125),
                    ("下载状态", 110),
                    ("时间", 200),
                ],
            );
            g.total = d.total;
            for f in d.list {
                let name = f.file_name.unwrap_or_default();
                g.add(
                    vec![
                        name.clone(),
                        size(f.file_size.unwrap_or_default()),
                        f.download_status,
                        f.created_at,
                    ],
                    Item {
                        name,
                        key: f.id.to_string(),
                        ..Default::default()
                    },
                );
            }
            g
        }
        "tasks" => {
            let d = data(sync::list_tasks_paged(client, "", page, 50).await?)?;
            let mut g = Grid::new(
                "传输列表",
                "同步任务记录",
                &[
                    ("文件路径", 230),
                    ("类型", 100),
                    ("状态", 100),
                    ("进度", 75),
                    ("时间", 180),
                    ("错误", 150),
                ],
            );
            g.total = d.total;
            for t in d.list {
                g.rows.push(vec![
                    t.relative_path,
                    t.task_type,
                    t.sync_status,
                    format!("{}%", t.progress.unwrap_or(0)),
                    t.created_at,
                    t.error.unwrap_or_default(),
                ]);
            }
            g
        }
        "conflicts" => {
            let response = check(sync::list_conflicts(client).await?)?;
            let list = response.unwrap_or_default();
            let mut g = Grid::new(
                "传输列表",
                "冲突待办",
                &[
                    ("文件路径", 260),
                    ("设备", 170),
                    ("状态", 110),
                    ("时间", 180),
                ],
            );
            g.total = list.len() as i64;
            for c in list.into_iter().skip((page as usize - 1) * 50).take(50) {
                g.rows
                    .push(vec![c.relative_path, c.device_id, c.status, c.created_at]);
            }
            g
        }
        "sync" => {
            let mut g = Grid::new(
                "同步文件夹",
                "服务器同步映射 · 本机监听由现有客户端运行",
                &[
                    ("名称", 140),
                    ("本地路径", 220),
                    ("远端路径", 200),
                    ("状态", 100),
                ],
            );
            g.direction = "双向同步".into();
            if let Some(f) = check(sync::get_folder(client).await?)?.flatten() {
                g.local = f.local_path;
                g.remote = f.remote_path;
                g.direction = match f.direction.as_str() {
                    "upload_only" => "仅上传",
                    "download_only" => "仅下载",
                    _ => "双向同步",
                }
                .into();
                g.rows.push(vec![
                    f.name,
                    g.local.clone(),
                    g.remote.clone(),
                    if f.enabled { "启用" } else { "停用" }.into(),
                ]);
            }
            g
        }
        _ => {
            let d = data(
                files::get_available_disks(
                    client,
                    AvailableDisksParams {
                        disk_path: String::new(),
                        detailed: true,
                    },
                )
                .await?,
            )?;
            let mut g = Grid::new(
                "存储空间节点",
                "选择存储空间以管理文件和目录",
                &[
                    ("存储空间", 210),
                    ("使用率", 100),
                    ("已用", 125),
                    ("可用", 125),
                    ("状态", 130),
                ],
            );
            // 优先展示完整磁盘列表及权限状态，兼容只返回已授权磁盘的服务端。
            let disks = if d.all_disks.is_empty() {
                d.allowed_disks
            } else {
                d.all_disks
            };
            g.total = disks.len() as i64;
            for disk in disks.into_iter().skip((page as usize - 1) * 50).take(50) {
                let name = if disk.path == "/@space" {
                    "我的文件空间".into()
                } else {
                    disk.path.clone()
                };
                let status = if !disk.is_allowed {
                    "无访问权限"
                } else if !disk.is_accessible {
                    "无法访问"
                } else {
                    "运行正常"
                };
                let percent = if disk.total > 0 {
                    disk.used as f64 * 100. / disk.total as f64
                } else {
                    disk.used_percent
                };
                g.add(
                    vec![
                        name,
                        format!("{percent:.1}"),
                        size(disk.used),
                        size(disk.free),
                        status.into(),
                        size(disk.total),
                    ],
                    Item {
                        path: disk.path,
                        dir: disk.is_allowed && disk.is_accessible,
                        ..Default::default()
                    },
                );
            }
            g
        }
    };
    if g.total == 0 {
        g.total = g.rows.len() as i64;
    }
    Ok(g)
}
