//! 面板列和可用操作的静态定义。列元组依次为标题、响应字段和逻辑像素宽度。
pub type Column = (&'static str, &'static str, i32);
pub fn columns(page: &str) -> &'static [Column] {
    match page {
        "Ports" => &[
            ("端口", "port", 100),
            ("协议", "protocol", 100),
            ("进程编号", "pid", 115),
            ("进程", "process_name", 230),
        ],
        "Connections" => &[
            ("端口", "port", 115),
            ("协议", "protocol", 125),
            ("连接数", "connections", 160),
        ],
        "DiskIO" => &[
            ("进程", "name", 240),
            ("PID", "pid", 100),
            ("磁盘读取", "disk_read_bytes", 160),
            ("磁盘写入", "disk_write_bytes", 160),
        ],
        "Processes" => &[
            ("进程", "name", 220),
            ("PID", "pid", 95),
            ("CPU", "cpu_percent", 105),
            ("占用内存", "mem_bytes", 140),
            ("连接数", "connections", 95),
        ],
        "Alerts" => &[
            ("告警编号", "id", 110),
            ("核心", "trigger_core", 100),
            ("触发占用", "trigger_cpu_percent", 125),
            ("状态", "status", 120),
            ("触发时间", "triggered_at", 195),
            ("恢复时间", "resolved_at", 195),
        ],
        "CpuHistory" => &[
            ("采样时间", "t", 195),
            ("CPU", "cpu", 130),
            ("内存使用率", "mem", 130),
            ("已用内存", "mem_used", 140),
        ],
        "NetHistory" => &[
            ("采样时间", "t", 195),
            ("上传", "send_rate", 135),
            ("下载", "recv_rate", 135),
            ("在线设备", "online_devices", 120),
            ("活动连接", "active_connections", 105),
        ],
        "System" => &[
            ("挂载点", "path", 200),
            ("类型", "fstype", 100),
            ("容量", "total", 120),
            ("已用", "used", 120),
            ("可用", "free", 120),
            ("使用率", "used_percent", 100),
        ],
        "Network" => &[
            ("网络接口", "name", 180),
            ("发送", "bytes_sent", 130),
            ("接收", "bytes_recv", 130),
            ("发送包", "packets_sent", 110),
            ("接收包", "packets_recv", 110),
            ("丢包", "dropin", 80),
        ],
        "UserManage" => &[
            ("用户名", "username", 160),
            ("状态", "status", 85),
            ("在线", "online", 80),
            ("设备", "device_count", 75),
            ("邮箱", "email", 210),
            ("最后登录", "last_login", 180),
        ],
        "RouteManage" => &[
            ("标题", "title", 140),
            ("编码", "code", 150),
            ("路径", "path", 180),
            ("最低级别", "min_level", 110),
            ("状态", "enabled", 90),
            ("排序", "sort", 75),
            ("权限", "perm", 160),
        ],
        "GuestManage" => &[
            ("访客", "username", 170),
            ("状态", "status", 100),
            ("过期", "expired", 90),
            ("到期时间", "expires_at", 200),
            ("已授权页面", "route_codes", 300),
        ],
        "CacheManage" => &[
            ("用户", "username", 150),
            ("文件名", "file_name", 240),
            ("大小", "file_size", 100),
            ("位置", "storage_kind", 100),
            ("过期时间", "expire_time", 200),
        ],
        "VpsNodeManage" => &[
            ("名称", "title", 160),
            ("区域", "region", 90),
            ("服务商", "provider", 130),
            ("主机", "host", 180),
            ("状态", "last_status", 110),
            ("延迟 ms", "last_latency_ms", 112),
            ("检测时间", "last_checked_at", 188),
            ("异常原因", "last_error", 180),
        ],
        "DshTokenManage" => &[
            ("名称", "label", 170),
            ("类型", "kind", 110),
            ("状态", "status", 110),
            ("创建时间", "created_at", 200),
            ("到期时间", "expires_at", 200),
        ],
        "Mesh" => &[
            ("用户", "username", 115),
            ("网络地址", "address", 137),
            ("连接", "online", 90),
            ("节点状态", "status", 108),
            ("组织", "org", 106),
            ("分组", "group", 88),
            ("端点", "endpoint", 220),
            ("最后在线", "last_seen", 188),
            ("设备编号", "device_id", 196),
        ],
        "AppUpdateManage" => &[
            ("版本", "version_name", 120),
            ("版本号", "version_code", 100),
            ("包类型", "bundle_type", 140),
            ("架构", "arch", 90),
            ("安装包", "file_name", 240),
            ("大小", "file_size", 105),
            ("强制", "mandatory", 75),
            ("状态", "enabled", 90),
        ],
        "ClipboardSync" => &[
            ("来源", "device_name", 140),
            ("内容", "content", 400),
            ("大小", "size", 100),
            ("类型", "content_type", 100),
        ],
        "LoginDevices" | "DeviceManage" => &[
            ("设备名", "device_name", 160),
            ("平台", "device_type", 120),
            ("状态", "online", 90),
            ("应用版本", "app_version", 120),
            ("最近活动", "last_active", 200),
        ],
        "OperationLogs" => &[
            ("用户", "username", 110),
            ("模块", "operation_module", 130),
            ("类型", "operation_type", 120),
            ("描述", "operation_desc", 260),
            ("时间", "created_at", 200),
        ],
        "LogViewer" => &[
            ("级别", "level_name", 90),
            ("来源", "source", 170),
            ("内容", "message", 410),
        ],
        _ => &[
            ("服务地址", "server", 280),
            ("节点名称", "node", 170),
            ("版本", "version", 140),
            ("延迟 ms", "ms", 110),
        ],
    }
}

/// 直接作用于一条记录的操作显示在表格内，命令名与确认栏和请求分派共用。
pub fn row_actions(page: &str) -> &'static [&'static str] {
    match page {
        "UserManage" => &["修改邮箱", "切换启用状态"],
        "RouteManage" => &["编辑", "切换启用状态"],
        "GuestManage" => &["切换启用状态", "有效期重设为 24 小时", "删除访客"],
        "CacheManage" => &["清理选中缓存"],
        "DshTokenManage" => &["撤销令牌"],
        "VpsNodeManage" => &["检查节点"],
        "Mesh" => &["踢下线", "暂停 15 分钟", "解除封禁"],
        "AppUpdateManage" => &["切换启用状态", "切换强制更新"],
        "LoginDevices" | "DeviceManage" => &["踢下线", "解绑设备"],
        _ => &[],
    }
}

/// 需要额外输入的编辑动作及全局命令保留在工具栏。
pub fn actions(page: &str) -> (&'static str, &'static [&'static str]) {
    match page {
        "LoginDevices" | "DeviceManage" => ("新设备名", &["重命名"]),
        "ClipboardSync" => ("", &["复制文本到本机", "清空全部历史"]),
        "LogViewer" => ("", &["清空本地日志"]),
        "Speedtest" | "ServerSettings" => ("", &["上下行测速（各 1 MiB）"]),
        _ => ("", &[]),
    }
}
