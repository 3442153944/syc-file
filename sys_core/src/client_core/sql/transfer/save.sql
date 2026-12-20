INSERT INTO tasks (id, payload) VALUES (?1, ?2)
ON CONFLICT(id) DO UPDATE SET payload = excluded.payload;
