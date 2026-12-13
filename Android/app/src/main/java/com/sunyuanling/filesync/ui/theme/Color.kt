package com.sunyuanling.filesync.ui.theme

import androidx.compose.ui.graphics.Color

// 原始色卡，与桌面端 styles/theme/palette.ts 对齐（V1.1）。
// 只有主题层允许出现 HEX，业务组件一律消费 MaterialTheme / AppTheme 的语义 Token。

/** 浅色品牌色阶 */
object BrandScaleLight {
    val s50 = Color(0xFFEDF7F3)
    val s100 = Color(0xFFD5EDE4)
    val s200 = Color(0xFFACDCCD)
    val s300 = Color(0xFF7BC6B0)
    val s400 = Color(0xFF43AA90)
    val s500 = Color(0xFF168568)
    val s600 = Color(0xFF11755B)
    val s700 = Color(0xFF0E624C)
    val s800 = Color(0xFF0C503F)
    val s900 = Color(0xFF093D30)
}

/** 深色品牌色阶（独立色卡，避免直接用浅色色阶导致对比度不足） */
object BrandScaleDark {
    val s50 = Color(0xFF142D27)
    val s100 = Color(0xFF1A4035)
    val s200 = Color(0xFF235B49)
    val s300 = Color(0xFF2B7961)
    val s400 = Color(0xFF329C7E)
    val s500 = Color(0xFF43BA98)
    val s600 = Color(0xFF60C9AA)
    val s700 = Color(0xFF86D9BF)
    val s800 = Color(0xFFB0E8D6)
    val s900 = Color(0xFFDDF5EC)
}

/** 中性色阶：0 最亮 → 900 最暗 */
object NeutralScaleLight {
    val s0 = Color(0xFFFFFFFF)
    val s50 = Color(0xFFF8FAFC)
    val s100 = Color(0xFFF4F6F8)
    val s200 = Color(0xFFEDF0F3)
    val s300 = Color(0xFFE4E8ED)
    val s400 = Color(0xFFCBD2DA)
    val s500 = Color(0xFF94A0AF)
    val s600 = Color(0xFF64748B)
    val s700 = Color(0xFF475569)
    val s800 = Color(0xFF243140)
    val s900 = Color(0xFF17212D)
}

object NeutralScaleDark {
    val s0 = Color(0xFFF1F5F9)
    val s50 = Color(0xFFE2E8F0)
    val s100 = Color(0xFF94A3B8)
    val s200 = Color(0xFF78889C)
    val s300 = Color(0xFF4B5869)
    val s400 = Color(0xFF465363)
    val s500 = Color(0xFF303B48)
    val s600 = Color(0xFF283340)
    val s700 = Color(0xFF202A35)
    val s800 = Color(0xFF1B232D)
    val s900 = Color(0xFF11161D)
}
