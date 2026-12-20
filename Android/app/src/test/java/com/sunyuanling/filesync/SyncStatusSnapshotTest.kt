package com.sunyuanling.filesync

import com.example.filesync.data.sync.WsState
import com.sunyuanling.filesync.service.TrafficSample
import com.sunyuanling.filesync.service.syncStatus
import org.junit.Assert.*
import org.junit.Test

class SyncStatusSnapshotTest {
    @Test fun ratesUseMonotonicTimeAndHandleUnsupportedCounters() {
        val initial = TrafficSample(500, 100, 300)
        val now = TrafficSample(2500, 2148, 1300)
        assertEquals("↑ 1 KB/s    ↓ 500 B/s", now.rates(initial))
        assertEquals("↑ —    ↓ —", initial.rates(now))
        assertEquals("↑ —    ↓ —", TrafficSample(3000, -1, 20).rates(now))
    }

    @Test fun offlineNeverShowsStaleLatencyOrSensitiveErrors() {
        val status = syncStatus(WsState.Error("private"), 35, true, true, false, true, true, true, "rates", "totals")
        assertFalse(status.title.contains("private"))
        assertFalse(status.title.contains("ms"))
        assertTrue(status.details.contains("等待连接"))
    }

    @Test fun syncStateAndNetworkAreIndependent() {
        val status = syncStatus(WsState.Connected, 22, true, true, true, false, true, true, "rates", "totals")
        assertTrue(status.title.contains("22 ms"))
        assertTrue(status.details.contains("等待 Wi-Fi"))
        val off = syncStatus(WsState.Connected, null, false, false, false, true, true, false, "", "")
        assertTrue(off.details.contains("已关闭"))
    }

    @Test fun independentServiceShowsActualOwner() {
        val status = syncStatus(WsState.Connected, 9, true, true, false, true, true, false, "rates", "totals",
            modeNotice = "Rust 独立服务")
        assertTrue(status.details.contains("Rust 独立服务"))
        assertFalse(status.details.contains("模块已启用"))
    }
}
