package com.sunyuanling.filesync.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/**
 * 仅封送数据；入口保留、故障切换和延迟排序均由共享 Rust 核心决定。
 *
 * 抗抖动字段（min_failures / switch_cooldown_ms / last_switch_ms / now_ms / failures）
 * 都由平台维护并传入，核心只做决策；未传时核心退回「一次失败即切换」的旧行为。
 */
object NodeSelector {
    @Serializable
    data class Health(
        val id: String,
        val reachable: Boolean,
        val latency_ms: Long,
        val backend: String = "",
        /** 平台维护的连续探测失败次数；可达时应传 0。 */
        val failures: Int = 0,
    )
    @Serializable
    data class Input(
        val active: String,
        val auto_failover: Boolean,
        val required_backend: String?,
        val nodes: List<Health>,
        /** 判定当前入口故障所需的连续失败次数。 */
        val min_failures: Int = 0,
        /** 两次自动切换的最小间隔（毫秒）。 */
        val switch_cooldown_ms: Long = 0,
        /** 上一次自动切换的毫秒时间戳。 */
        val last_switch_ms: Long = 0,
        /** 当前毫秒时间戳；0 表示不做时间判断。 */
        val now_ms: Long = 0,
    )
    private external fun nativeSelect(input: String): String?
    fun select(input: Input): String? {
        check(SyncCore.available) { "Rust 核心不可用，无法自动选择节点" }
        val value = nativeSelect(Json.encodeToString(input)) ?: error("Rust 节点选择失败")
        return Json.decodeFromString<String?>(value)
    }
}
