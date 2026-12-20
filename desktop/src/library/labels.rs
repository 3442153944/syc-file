//! 首页与传输列表共用显示文案，协议字段和任务操作仍使用原始值。

pub(crate) fn status(value: &str) -> &str {
    match value.trim() {
        "completed" | "complete" | "success" => "已完成",
        "failed" | "error" => "失败",
        "uploading" => "上传中",
        "running" | "in_progress" => "进行中",
        "paused" => "已暂停",
        "queued" => "排队中",
        "syncing" => "同步中",
        "downloading" => "下载中",
        "pending" => "待处理",
        "waiting_unlock" => "待解锁",
        "unconfirmed" => "待确认",
        "cancelled" | "canceled" => "已取消",
        "skipped" => "已跳过",
        "conflict" => "冲突",
        "resolved" => "已解决",
        "" => "—",
        other => other,
    }
}

pub(super) fn task_type(value: &str) -> &str {
    match value.trim() {
        "download" => "下载",
        "upload" => "上传",
        "delete" => "删除",
        "mkdir" => "建目录",
        "" => "—",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_labels_match_web_and_keep_unknown_values() {
        assert_eq!(status("completed"), "已完成");
        assert_eq!(status("waiting_unlock"), "待解锁");
        assert_eq!(task_type("download"), "下载");
        assert_eq!(task_type("mkdir"), "建目录");
        assert_eq!(status(""), "—");
        assert_eq!(task_type("future_task"), "future_task");
    }
}
