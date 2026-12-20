// 语义 Token 类型。CSS 变量名 = --color- + kebab-case(key)。
export interface ThemeTokens {
  // 品牌
  primary: string
  primaryHover: string
  primaryPressed: string
  primarySuppl: string
  onPrimary: string
  primarySoft: string
  primaryBorder: string

  // 中性
  background: string
  surface: string
  surfaceSecondary: string
  surfaceElevated: string
  navigationSurface: string
  onNavigation: string
  hover: string
  pressed: string
  border: string
  borderStrong: string
  inputSurface: string
  progressTrack: string
  selection: string
  scrim: string
  focusRing: string

  // 文字
  textTitle: string
  textPrimary: string
  textSecondary: string
  textTertiary: string
  textDisabled: string

  // 功能语义
  success: string
  successSoft: string
  successBorder: string
  info: string
  infoSoft: string
  infoBorder: string
  warning: string
  warningSoft: string
  warningBorder: string
  error: string
  errorSoft: string
  errorBorder: string
  neutral: string
  neutralSoft: string
  neutralBorder: string
}

export type ThemeMode = 'light' | 'dark'
export type ThemePreference = ThemeMode | 'system'

/** camelCase → kebab-case（textPrimary → text-primary） */
export const toKebabCase = (value: string): string =>
  value.replace(/[A-Z]/g, (char) => `-${char.toLowerCase()}`)

/** Token key → CSS 变量名 */
export const tokenToCssVar = (key: keyof ThemeTokens | string): string =>
  `--color-${toKebabCase(key)}`