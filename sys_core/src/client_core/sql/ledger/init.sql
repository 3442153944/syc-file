PRAGMA journal_mode = WAL;

-- 同一相对路径在不同映射中可对应不同文件，所有记录都按 scope 隔离。
CREATE TABLE IF NOT EXISTS baseline (
    scope TEXT,
    rel TEXT,
    hash TEXT,
    dir INTEGER,
    size INTEGER,
    ns INTEGER,
    PRIMARY KEY (scope, rel)
);

CREATE TABLE IF NOT EXISTS applied (
    scope TEXT,
    id INTEGER,
    hash TEXT,
    PRIMARY KEY (scope, id)
);

CREATE TABLE IF NOT EXISTS events (
    scope TEXT,
    id TEXT,
    body TEXT,
    PRIMARY KEY (scope, id)
);
