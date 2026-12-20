-- 只保留当前映射最近的 2048 条回执，内外查询必须使用相同的作用域。
DELETE FROM applied
WHERE scope = ?1 AND id NOT IN (
    SELECT id FROM applied
    WHERE scope = ?1
    ORDER BY id DESC
    LIMIT 2048
);
