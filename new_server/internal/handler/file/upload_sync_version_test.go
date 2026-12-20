package file

import "testing"

// 两个会话从同一共同版本开始，首个发布成功后第二个必须重新合并。
func TestConcurrentSyncPublish(t *testing.T) {
	if !canPublishSync(true, "base", "base", "left") || canPublishSync(true, "left", "base", "right") ||
		!canPublishSync(true, "left", "base", "left") || !canPublishSync(true, "left", "left", "merged") ||
		canPublishSync(true, "left", "", "right") || canPublishSync(false, "", "base", "right") ||
		!canPublishSync(false, "", "", "new") {
		t.Fatal("同步提交版本检查失败")
	}
}
