// 主题模式：浅色 / 深色 / 跟随系统，持久化到 localStorage 并同步 html.dark。
import { computed, ref } from 'vue'
import type { ThemePreference } from './tokens'

const STORAGE_KEY = 'yl-theme-preference'

function readStored(): ThemePreference {
  try {
    const value = localStorage.getItem(STORAGE_KEY)
    if (value === 'light' || value === 'dark' || value === 'system') return value
  } catch {
    // 隐私模式等读不到 localStorage 时用默认值
  }
  return 'system'
}

const preference = ref<ThemePreference>(readStored())
const systemDark = ref(false)

export const isDark = computed(
  () => preference.value === 'dark' || (preference.value === 'system' && systemDark.value),
)
export const themePreference = computed(() => preference.value)

/** 同步原生窗口主题：Windows 标题栏/边框跟随深浅色；非 Tauri 或旧权限时静默忽略。 */
async function applyNativeWindowTheme(dark: boolean): Promise<void> {
  try {
    const { isTauri } = await import('@tauri-apps/api/core')
    if (!isTauri()) return
    const { getCurrentWindow } = await import('@tauri-apps/api/window')
    await getCurrentWindow().setTheme(dark ? 'dark' : 'light')
  } catch {
    // 权限缺失或运行在浏览器时保持系统默认
  }
}

export function applyThemeMode(): void {
  if (typeof document === 'undefined') return
  const dark = isDark.value
  document.documentElement.classList.toggle('dark', dark)
  document.documentElement.dataset.theme = dark ? 'dark' : 'light'
  document.documentElement.style.colorScheme = dark ? 'dark' : 'light'
  // 原生标题栏不归 CSS 管，必须调用窗口主题接口
  void applyNativeWindowTheme(dark)
}

export function initThemeMode(): void {
  if (typeof window === 'undefined') return
  preference.value = readStored()
  const media = window.matchMedia?.('(prefers-color-scheme: dark)')
  if (media) {
    systemDark.value = media.matches
    media.addEventListener?.('change', (event) => {
      systemDark.value = event.matches
      applyThemeMode()
    })
  }
  applyThemeMode()
}

export function setThemePreference(next: ThemePreference): void {
  preference.value = next
  try {
    localStorage.setItem(STORAGE_KEY, next)
  } catch {
    // 忽略存储失败
  }
  applyThemeMode()
}

