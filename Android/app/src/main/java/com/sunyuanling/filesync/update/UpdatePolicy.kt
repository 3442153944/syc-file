package com.sunyuanling.filesync.update

import com.sunyuanling.filesync.api.update.AppReleaseDto
import com.sunyuanling.filesync.api.update.CheckResult

/** 同一入口、同一版本的“稍后”只影响非强制的自动提醒。 */
internal class UpdatePolicy {
    data class Offer(val release: AppReleaseDto, val mandatory: Boolean, val server: String)

    private var skipped: Pair<String, Long>? = null
    var offer: Offer? = null
        private set

    fun apply(server: String, installed: Long, check: CheckResult, manual: Boolean): Offer? {
        require(installed > 0) { "无法读取已安装版本" }
        val release = check.release
        if (check.hasUpdate) requireNotNull(release) { "更新响应缺少版本信息" }
        offer = release?.takeIf {
            check.hasUpdate && it.enabled && it.platform == "android" && it.versionCode > installed
        }?.let {
            val required = check.mandatory || it.mandatory || installed < it.minVersionCode
            if (!manual && !required && skipped == (server to it.versionCode)) null
            else Offer(it, required, server)
        }
        return offer
    }

    fun dismiss(busy: Boolean): Boolean {
        val current = offer ?: return false
        if (current.mandatory || busy) return false
        skipped = current.server to current.release.versionCode
        offer = null
        return true
    }
}

/** APK 元数据来自 Android 包解析器，发布记录无法代替包内版本和签名。 */
internal data class ApkIdentity(val name: String, val code: Long, val signers: Set<String>) {
    fun checkUpgrade(installed: ApkIdentity, expected: Long) {
        require(name == installed.name) { "安装包与当前应用包名不一致" }
        require(signers.isNotEmpty() && signers == installed.signers) { "安装包签名不匹配，已停止更新并保留原应用" }
        require(code > installed.code) { "安装包版本号必须高于当前版本" }
        require(code == expected) { "安装包版本号与发布版本不一致" }
    }
}
