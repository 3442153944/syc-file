package file

import (
	"errors"
	"testing"

	"github.com/glebarez/sqlite"
	"gorm.io/gorm"
)

func TestDeleteExpiredShares(t *testing.T) {
	db, err := gorm.Open(sqlite.Open(":memory:"), &gorm.Config{})
	if err != nil {
		t.Fatal(err)
	}
	sqlDB, err := db.DB()
	if err != nil {
		t.Fatal(err)
	}
	defer sqlDB.Close()
	sqlDB.SetMaxOpenConns(1)
	if err := db.Exec("CREATE TABLE share_link (id INTEGER PRIMARY KEY, user_id INTEGER, status INTEGER)").Error; err != nil {
		t.Fatal(err)
	}
	if err := db.Exec("INSERT INTO share_link VALUES (1,7,0),(2,7,0),(3,7,0),(4,8,0),(5,7,1),(6,7,2)").Error; err != nil {
		t.Fatal(err)
	}
	for _, ids := range [][]uint64{nil, {1, 1}, {1, 4}, {1, 5}, {1, 6}, {1, 99}, make([]uint64, 51)} {
		if err := deleteExpiredShares(db, 7, ids); !errors.Is(err, errShareSelectionChanged) {
			t.Fatalf("拒绝无效选择 %v 时返回 %v", ids, err)
		}
	}
	// 前面的失败请求不能部分删除本人记录，随后应能单删、批删。
	if err := deleteExpiredShares(db, 7, []uint64{1}); err != nil {
		t.Fatal(err)
	}
	if err := deleteExpiredShares(db, 7, []uint64{2, 3}); err != nil {
		t.Fatal(err)
	}
	var remaining int64
	if err := db.Table("share_link").Count(&remaining).Error; err != nil || remaining != 3 {
		t.Fatalf("预期保留其他账号、有效和已撤销记录，实际 %d，%v", remaining, err)
	}
}
