// CSS 变量生成：ThemeTokens → --color-*，浅色挂 :root，深色挂 html.dark。
import { lightTokens } from './light'
import { darkTokens } from './dark'
import type { ThemeTokens } from './tokens'
import { tokenToCssVar } from './tokens'

const STYLE_ID = 'yl-theme-variables'

export function tokensToCssBlock(tokens: ThemeTokens): string {
  return Object.entries(tokens)
    .map(([key, value]) => `  ${tokenToCssVar(key)}: ${value};`)
    .join('\n')
}

const layoutVars = [
  '  --space-page: 24px;',
  '  --space-card-gap: 16px;',
  '  --space-card-padding: 16px;',
  '  --radius-card: 8px;',
  '  --font-body: 14px;',
  '  --font-aux: 12px;',
  '  --line-height-list: 44px;',
  '  --height-progress: 6px;',
].join('\n')

export function buildThemeCss(): string {
  return [
    ':root {',
    tokensToCssBlock(lightTokens),
    layoutVars,
    '}',
    '',
    "html.dark, [data-theme='dark'] {",
    tokensToCssBlock(darkTokens),
    '}',
    '',
  ].join('\n')
}

/** 注入（或刷新）主题变量 style 标签，应用启动时调用一次。 */
export function installThemeCss(): void {
  if (typeof document === 'undefined') return
  let style = document.getElementById(STYLE_ID) as HTMLStyleElement | null
  if (!style) {
    style = document.createElement('style')
    style.id = STYLE_ID
    document.head.appendChild(style)
  }
  style.textContent = buildThemeCss()
}