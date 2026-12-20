// 图表主题：曲线颜色固定表示数据类别；网格线/坐标轴/提示框走基础中性色 Token。
import { chartScale } from './palette'
import type { ThemeMode } from './tokens'
import { lightTokens } from './light'
import { darkTokens } from './dark'

export function getChartColors(mode: ThemeMode) {
  return chartScale[mode]
}

export function getChartTheme(mode: ThemeMode) {
  const tokens = mode === 'dark' ? darkTokens : lightTokens
  return {
    mode,
    colors: chartScale[mode],
    axisLineColor: tokens.border,
    splitLineColor: tokens.border,
    textColor: tokens.textSecondary,
    textTertiaryColor: tokens.textTertiary,
    primaryColor: tokens.primary,
    titleColor: tokens.textTitle,
    tooltipBg: tokens.surface,
    tooltipBorder: tokens.border,
    tooltipText: tokens.textPrimary,
    /** 面积填充：曲线色 8%–12% 透明度 */
    areaOpacity: 0.1,
    /** 容量进度条：<75% 主色，75%–90% 警告，≥90% 错误 */
    capacityColor(percent: number): string {
      if (percent >= 90) return tokens.error
      if (percent >= 75) return mode === 'light' ? '#D99A24' : tokens.warning
      return tokens.primary
    },
  }
}