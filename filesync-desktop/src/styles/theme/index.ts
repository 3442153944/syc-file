// 主题统一出口：Design Tokens → Light/Dark → Naive UI / CSS Variables / Chart Theme。
import { installThemeCss } from './variables'
import { initThemeMode } from './mode'

export * from './palette'
export * from './tokens'
export { lightTokens } from './light'
export { darkTokens } from './dark'
export { buildNaiveOverrides, lightThemeOverrides, darkThemeOverrides } from './naive'
export * from './charts'
export * from './variables'
export * from './mode'

/** 应用启动时调用一次：注入 CSS 变量并恢复用户主题偏好 */
export function setupTheme(): void {
  installThemeCss()
  initThemeMode()
}