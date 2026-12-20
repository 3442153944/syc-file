<script setup lang="ts">
// 系统设置：通用 / 快传 / 网络 / 关于。
// 基础组件统一走 DataDialog + DataForm；网络节点管理仍复用 ServerSettings。
// 快传默认有效期保存到账号级设置（服务端 /user/quick-share-settings），对之后新建的快传生效。
import { computed, onMounted, reactive, ref, watch } from 'vue'
import {
  NButton, NDescriptions, NDescriptionsItem, NFormItem, NSpace,
  NSwitch, NTabPane, NTabs, NTag, NText, useMessage,
} from 'naive-ui'
import { getVersion } from '@tauri-apps/api/app'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { saveQuickShareSettings } from '@/api/share/quickShareApi'
import { decodeHotkeyLabel } from '@/utils/hotkeyCodec'
import { DataDialog, DataForm } from '@/components/base'
import type { DataFormField } from '@/components/base'
import ServerSettings from '@/views/person/ServerSettings.vue'
import { themePreference, setThemePreference } from '@/styles/theme'
import type { ThemePreference } from '@/styles/theme'

const props = defineProps<{ show: boolean; initialTab?: 'general' | 'about' }>()
const emit = defineEmits<{ close: [] }>()

const message = useMessage()
const tab = ref('general')
const saving = ref(false)
const autostart = ref(false)
const version = ref('-')
const showNetwork = ref(false)
const hotkeyHex = ref('')
const form = reactive({ expire: 60 })

const hotkeyLabel = computed(() => (hotkeyHex.value ? decodeHotkeyLabel(hotkeyHex.value) : '未设置'))

const themeOptions = [
  { label: '浅色', value: 'light' },
  { label: '深色', value: 'dark' },
  { label: '跟随系统', value: 'system' },
]

function onThemeChange(value: ThemePreference) {
  setThemePreference(value)
}

const quickFields: DataFormField[] = [
  {
    key: 'expire',
    label: '默认有效期',
    as: 'number',
    suffix: '分钟',
    min: 1,
    max: 10080,
    tip: '保存后对之后新建的分享生效，已创建的分享不受影响',
  },
  { key: 'hotkey', label: '唤起快捷键', as: 'slot', tip: '在「个人中心 → 粘贴快传设置」里录制' },
]

function loadUserInfo() {
  const saved = localStorage.getItem('userInfo')
  if (!saved) return
  try {
    const u = JSON.parse(saved)
    form.expire = Number(u.quick_share_expire_minutes) || 60
    hotkeyHex.value = String(u.quick_share_hotkey || '')
  } catch {
    // 本地缓存损坏时保持默认
  }
}

async function load() {
  loadUserInfo()
  if (!isTauri()) {
    version.value = 'Web'
    return
  }
  try {
    autostart.value = await invoke<boolean>('autostart_get')
  } catch {
    // 旧版本没有该命令
  }
  try {
    version.value = await getVersion()
  } catch {
    version.value = '-'
  }
}

watch(() => props.show, (v) => {
  if (v) {
    tab.value = props.initialTab ?? 'general'
    load()
  }
})
onMounted(load)

async function toggleAutostart(enabled: boolean) {
  try {
    await invoke('autostart_set', { enabled })
    autostart.value = enabled
    message.success(enabled ? '已开启开机自启' : '已关闭开机自启')
  } catch (e) {
    message.error(String(e))
  }
}

async function saveExpire() {
  saving.value = true
  try {
    await saveQuickShareSettings(hotkeyHex.value, form.expire)
    const saved = localStorage.getItem('userInfo')
    if (saved) {
      const u = JSON.parse(saved)
      u.quick_share_expire_minutes = form.expire
      localStorage.setItem('userInfo', JSON.stringify(u))
    }
    message.success('已保存')
  } catch (e) {
    message.error(String(e))
  } finally {
    saving.value = false
  }
}

function close() {
  emit('close')
}
</script>

<template>
  <data-dialog :show="show" title="系统设置" :width="680" @update:show="(v: boolean) => !v && close()">
    <n-tabs v-model:value="tab" type="line" animated>
      <n-tab-pane name="general" tab="通用">
        <data-form :model="{ autostart }" label-width="120">
          <n-form-item label="开机自启">
            <n-space align="center" :size="12">
              <n-switch :value="autostart" :disabled="!isTauri()" @update:value="toggleAutostart" />
              <n-text depth="3" style="font-size: 12px">
                开机后自动在托盘运行，右键快传与同步随即可用
              </n-text>
            </n-space>
          </n-form-item>
          <n-form-item label="外观">
            <n-space align="center" :size="12">
              <n-select
                :value="themePreference"
                :options="themeOptions"
                style="width: 160px"
                @update:value="onThemeChange"
              />
              <n-text depth="3" style="font-size: 12px">跟随系统时由操作系统切换深浅色</n-text>
            </n-space>
          </n-form-item>
        </data-form>
      </n-tab-pane>

      <n-tab-pane name="quick" tab="快传">
        <data-form
          :model="form"
          :fields="quickFields"
          label-width="120"
          show-actions
          :loading="saving"
          submit-text="保存"
          cancel-text="重置"
          @submit="saveExpire"
          @cancel="loadUserInfo"
        >
          <template #hotkey>
            <n-tag v-if="hotkeyHex" round>{{ hotkeyLabel }}</n-tag>
            <n-tag v-else round>未设置</n-tag>
          </template>
        </data-form>
      </n-tab-pane>

      <n-tab-pane name="network" tab="网络">
        <n-descriptions label-placement="left" :column="1" size="small" bordered>
          <n-descriptions-item label="节点设置">
            默认节点、自动灾备、巡检间隔、节点增删改都在网络节点设置里管理。
          </n-descriptions-item>
        </n-descriptions>
        <n-space justify="end" style="margin-top: 16px">
          <n-button @click="showNetwork = true">打开网络节点设置</n-button>
        </n-space>
      </n-tab-pane>

      <n-tab-pane name="about" tab="关于">
        <n-descriptions label-placement="left" :column="1" size="small" bordered>
          <n-descriptions-item label="版本">{{ version }}</n-descriptions-item>
          <n-descriptions-item label="公安备案">
            <a href="https://beian.mps.gov.cn/#/query/webSearch?code=51050302000138" rel="noreferrer" target="_blank">川公网安备51050302000138号</a>
          </n-descriptions-item>
        </n-descriptions>
      </n-tab-pane>
    </n-tabs>

    <template #footer>
      <n-space justify="end">
        <n-button @click="close">关闭</n-button>
      </n-space>
    </template>

    <ServerSettings :show="showNetwork" @close="showNetwork = false" />
  </data-dialog>
</template>
