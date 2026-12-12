// Naive UI 主题覆盖：从语义 Token 生成，不维护重复色值。
import type { GlobalThemeOverrides } from 'naive-ui'
import { solidButton, statusScale } from './palette'
import type { ThemeMode, ThemeTokens } from './tokens'
import { lightTokens } from './light'
import { darkTokens } from './dark'

export function buildNaiveOverrides(tokens: ThemeTokens, mode: ThemeMode): GlobalThemeOverrides {
  const status = statusScale[mode]
  return {
    common: {
      primaryColor: tokens.primary,
      primaryColorHover: tokens.primaryHover,
      primaryColorPressed: tokens.primaryPressed,
      primaryColorSuppl: tokens.primarySuppl,

      successColor: status.success.base,
      successColorHover: status.success.hover,
      successColorPressed: status.success.pressed,
      successColorSuppl: status.success.hover,
      infoColor: status.info.base,
      infoColorHover: status.info.hover,
      infoColorPressed: status.info.pressed,
      infoColorSuppl: status.info.hover,
      warningColor: status.warning.base,
      warningColorHover: status.warning.hover,
      warningColorPressed: status.warning.pressed,
      warningColorSuppl: status.warning.hover,
      errorColor: status.error.base,
      errorColorHover: status.error.hover,
      errorColorPressed: status.error.pressed,
      errorColorSuppl: status.error.hover,

      bodyColor: tokens.background,
      cardColor: tokens.surface,
      modalColor: tokens.surfaceElevated,
      popoverColor: tokens.surfaceElevated,
      tableColor: tokens.surface,
      tableHeaderColor: tokens.surfaceSecondary,
      inputColor: tokens.inputSurface,
      hoverColor: tokens.hover,
      pressedColor: tokens.pressed,
      actionColor: tokens.surfaceSecondary,

      textColor1: tokens.textTitle,
      textColor2: tokens.textPrimary,
      textColor3: tokens.textSecondary,
      placeholderColor: tokens.textTertiary,
      textColorDisabled: tokens.textDisabled,

      borderColor: tokens.border,
      dividerColor: tokens.border,
      borderRadius: '6px',
      borderRadiusSmall: '4px',
    },
    Button: {
      // 实色主按钮单独取色：深色主题不用亮绿底，避免白字对比度不足、且与次级按钮亮度差过大
      colorPrimary: solidButton[mode].color,
      colorHoverPrimary: solidButton[mode].hover,
      colorPressedPrimary: solidButton[mode].pressed,
      colorFocusPrimary: solidButton[mode].hover,
      borderPrimary: `1px solid ${solidButton[mode].color}`,
      borderHoverPrimary: `1px solid ${solidButton[mode].hover}`,
      borderPressedPrimary: `1px solid ${solidButton[mode].pressed}`,
      borderFocusPrimary: `1px solid ${solidButton[mode].hover}`,
      textColorPrimary: solidButton[mode].text,
      textColorHoverPrimary: solidButton[mode].text,
      textColorPressedPrimary: solidButton[mode].text,
      textColorFocusPrimary: solidButton[mode].text,
    },
    Card: {
      color: tokens.surface,
      borderColor: tokens.border,
      borderRadius: '8px',
      paddingSmall: '16px',
      paddingMedium: '16px',
      paddingLarge: '16px',
    },
    DataTable: {
      thColor: tokens.surfaceSecondary,
      tdColor: tokens.surface,
      tdColorHover: tokens.surfaceSecondary,
      borderColor: tokens.border,
      // 行高按规范 40–48px：12px 上下内边距 + 正文行高
      thPaddingSmall: '12px 12px',
      tdPaddingSmall: '12px 12px',
      thPaddingMedium: '12px 12px',
      tdPaddingMedium: '12px 12px',
      fontSizeSmall: '14px',
    },
    Menu: {
      itemColorActive: tokens.primarySoft,
      itemColorActiveHover: tokens.primaryBorder,
      itemTextColorActive: tokens.primary,
      itemTextColorActiveHover: tokens.primaryHover,
      itemIconColorActive: tokens.primary,
    },
    Input: {
      color: tokens.inputSurface,
      colorFocus: tokens.inputSurface,
      border: `1px solid ${tokens.border}`,
      borderHover: `1px solid ${tokens.borderStrong}`,
      borderFocus: `1px solid ${tokens.focusRing}`,
      boxShadowFocus: `0 0 0 2px ${tokens.focusRing}33`,
      textColor: tokens.textPrimary,
      placeholderColor: tokens.textTertiary,
    },
    Select: {
      peers: {
        InternalSelection: {
          color: tokens.surface,
          border: `1px solid ${tokens.border}`,
          borderHover: `1px solid ${tokens.borderStrong}`,
          borderFocus: `1px solid ${tokens.focusRing}`,
          borderActive: `1px solid ${tokens.primary}`,
          boxShadowFocus: `0 0 0 2px ${tokens.focusRing}33`,
          boxShadowActive: `0 0 0 2px ${tokens.primarySoft}`,
        },
      },
    },
  }
}

export const lightThemeOverrides: GlobalThemeOverrides = buildNaiveOverrides(lightTokens, 'light')
export const darkThemeOverrides: GlobalThemeOverrides = buildNaiveOverrides(darkTokens, 'dark')