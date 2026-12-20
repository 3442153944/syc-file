// 传输列表页的数据与操作逻辑：本地上传/下载/同步事件 + 服务端同步记录分页。
// 组件只负责呈现；请求、分页、状态文案、上传控制都收敛在这里。
import { computed, onMounted, ref } from 'vue'
import { useMessage } from 'naive-ui'
import { isTauri } from '@tauri-apps/api/core'
import { useTransferStore } from '@/store/useTransferStore'
import { controlQuickPaste } from '@/composables/useQuickPaste'
import { copyText } from '@/utils/clipboard'
import { listSyncTasks, clearSyncTasks } from '@/api/sync/syncApi'
import type { SyncTask } from '@/api/sync/syncTypes'
import type { UploadEntry } from '@/store/useTransferStore'
import { formatBytes as fmtBytes, formatSpeed, formatEta } from '@/utils/speedMeter'

export type TaskStatusType = 'success' | 'error' | 'info' | 'warning' | 'default'

export function useTransferList() {
  const store = useTransferStore()
  const message = useMessage()
  const desktop = isTauri()

  const uploadLabels: Record<string, string> = {
    uploading: '上传中',
    paused: '已暂停',
    cancelled: '已取消',
    done: '完成',
    error: '失败',
  }

  async function controlUpload(id: string, action: 'pause' | 'resume' | 'cancel') {
    try {
      await controlQuickPaste(id, action)
    } catch (error) {
      message.error(String(error))
    }
  }

  async function copyLink(url: string) {
    try {
      await copyText(url)
      message.success('链接已复制')
    } catch (error) {
      message.error(String(error))
    }
  }

  // ── 服务端同步记录（分页）────────────────────────────────────────────────
  const taskList = ref<SyncTask[]>([])
  const taskTotal = ref(0)
  const taskPage = ref(1)
  const taskPageSize = ref(20)
  const taskStatus = ref('')
  const taskLoading = ref(false)
  const taskStatusOptions = [
    { label: '全部状态', value: '' },
    { label: '已完成', value: 'completed' },
    { label: '失败', value: 'failed' },
    { label: '待处理', value: 'pending' },
    { label: '同步中', value: 'syncing' },
    { label: '等待解锁', value: 'waiting_unlock' },
  ]

  async function loadTasks() {
    taskLoading.value = true
    try {
      const page = await listSyncTasks(taskPage.value, taskPageSize.value, taskStatus.value)
      taskList.value = page.list ?? []
      taskTotal.value = page.total
    } catch (error) {
      message.error(`加载同步记录失败: ${error}`)
    } finally {
      taskLoading.value = false
    }
  }

  function onTaskPageChange(page: number) {
    taskPage.value = page
    loadTasks()
  }

  function onTaskStatusChange() {
    taskPage.value = 1
    loadTasks()
  }

  async function clearFinishedTasks() {
    try {
      const count = await clearSyncTasks('')
      message.success(`已清理 ${count} 条已完成/失败记录`)
      taskPage.value = 1
      await loadTasks()
    } catch (error) {
      message.error(`清理失败: ${error}`)
    }
  }

  function taskStatusMeta(status: string): { label: string; type: TaskStatusType } {
    switch (status) {
      case 'completed': return { label: '已完成', type: 'success' }
      case 'failed': return { label: '失败', type: 'error' }
      case 'syncing': return { label: '同步中', type: 'info' }
      case 'pending': return { label: '待处理', type: 'default' }
      case 'waiting_unlock': return { label: '等待解锁', type: 'warning' }
      default: return { label: status, type: 'default' }
    }
  }

  function taskTypeLabel(type: string): string {
    return ({ download: '下载', delete: '删除', mkdir: '建目录', upload: '上传' } as Record<string, string>)[type] ?? type
  }

  function formatBytes(value: number): string {
    return value ? fmtBytes(value) : '-'
  }

  function formatTime(ts?: number): string {
    if (!ts) return ''
    return new Date(ts).toLocaleTimeString('zh-CN', { hour12: false })
  }

  function uploadPercent(upload: { sent: number; total: number }): number {
    if (!upload.total) return 0
    return Math.min(100, Math.round((upload.sent / upload.total) * 100))
  }

  /**
   * 上传行右侧的速度/状态文字。
   * - 还没收到进度：本地在算哈希、等 init 响应，显示 0 速会被误以为卡死
   * - 字节发完但还没完成：服务端在合并/落盘，同理不能显示 0 速
   * - 完成：整段平均速度（秒传或耗时不足 1 秒时为 0，不显示）
   */
  function uploadSpeedText(upload: UploadEntry): string {
    if (upload.status === 'uploading') {
      if (!upload.started) return '准备中…'
      if (upload.total > 0 && upload.sent >= upload.total) return '服务器处理中…'
      const eta = formatEta(upload.total - upload.sent, upload.speed)
      return `${formatSpeed(upload.speed)}${eta ? ` · 剩余 ${eta}` : ''}`
    }
    if (upload.status === 'done' && upload.speed > 0) return `平均 ${formatSpeed(upload.speed)}`
    return ''
  }

  const uploadList = computed(() => store.uploads)
  const downloadList = computed(() => store.downloads)
  const syncList = computed(() => store.syncEvents)

  onMounted(() => {
    store.refreshSyncData()
    loadTasks()
  })

  return {
    store,
    desktop,
    uploadLabels,
    uploadList,
    downloadList,
    syncList,
    controlUpload,
    copyLink,
    formatBytes,
    formatTime,
    uploadPercent,
    uploadSpeedText,
    taskList,
    taskTotal,
    taskPage,
    taskPageSize,
    taskStatus,
    taskLoading,
    taskStatusOptions,
    loadTasks,
    onTaskPageChange,
    onTaskStatusChange,
    clearFinishedTasks,
    taskStatusMeta,
    taskTypeLabel,
  }
}