-- 后台配置与任务保存在同一份加密快照中，固定主键保证最多只有一行。
CREATE TABLE IF NOT EXISTS runtime (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    body BLOB NOT NULL
);
