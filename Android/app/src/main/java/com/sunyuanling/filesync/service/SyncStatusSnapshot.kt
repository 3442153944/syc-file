package com.sunyuanling.filesync.service

import com.example.filesync.data.sync.WsState
import com.sunyuanling.filesync.util.formatFileSize
import com.sunyuanling.filesync.util.formatSpeed

internal data class TrafficSample(val timeMs: Long, val tx: Long, val rx: Long) {
    fun rates(previous: TrafficSample): String {
        val elapsed = timeMs - previous.timeMs
        fun rate(value: Long, old: Long): String {
            if (old < 0 || value < old || elapsed <= 0) return "—"
            return formatSpeed((value - old) * 1000 / elapsed)
        }
        return "↑ ${rate(tx, previous.tx)}    ↓ ${rate(rx, previous.rx)}"
    }

    fun totals(first: TrafficSample): String {
        fun bytes(value: Long, old: Long) =
            if (old < 0 || value < old) "—" else formatFileSize(value - old)
        return "本次流量   ↑ ${bytes(tx, first.tx)}    ↓ ${bytes(rx, first.rx)}"
    }
}

internal data class SyncStatusSnapshot(val title: String, val rates: String, val details: String)

internal fun syncStatus(
    state: WsState, latencyMs: Long?, syncEnabled: Boolean, engineRunning: Boolean,
    wifiOnly: Boolean, allowedNetwork: Boolean, hasMapping: Boolean, scheduled: Boolean,
    rates: String, totals: String, modeNotice: String = ""
): SyncStatusSnapshot {
    val connection = when (state) {
        WsState.Connected -> "已连接"
        WsState.Connecting -> "连接中"
        WsState.Disconnected -> "已断开 · 等待重连"
        is WsState.Error -> "连接异常 · 等待重连"
    }
    val latency = if (state == WsState.Connected && latencyMs != null && latencyMs >= 0) " · $latencyMs ms" else ""
    val sync = when {
        !syncEnabled -> "自动同步已关闭"
        !engineRunning -> "同步引擎启动中"
        wifiOnly && !allowedNetwork -> "等待 Wi-Fi"
        !hasMapping -> "未设置同步目录"
        state != WsState.Connected -> "实时同步等待连接"
        else -> "实时同步已开启"
    }
    val recovery = if (syncEnabled && scheduled) " · 已安排补同步" else ""
    val guard = if (modeNotice.isBlank()) "" else "\n$modeNotice"
    return SyncStatusSnapshot("私有云 · $connection$latency", rates, "$rates\n$totals\n$sync$recovery$guard")
}
