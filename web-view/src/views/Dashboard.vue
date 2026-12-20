<script setup lang="ts">
// 首页仪表盘：一屏看清「系统在不在、同步顺不顺、盘还有多少、最近发生了什么」。
// 数据全部来自既有接口 + 新增的监控/存储接口，页面本身不做任何业务逻辑。
import { ref, onMounted, onUnmounted, computed, watch, h } from 'vue'
import { getChartTheme, isDark } from '@/styles/theme'

const chartTheme = computed(() => getChartTheme(isDark.value ? 'dark' : 'light'))
import { useRouter } from 'vue-router'
import { NProgress, NButton, NEmpty, NAlert, NDataTable, NIcon, NTabs, NTabPane } from 'naive-ui'
import type { DataTableColumns } from 'naive-ui'
import { Desktop, SyncAlt, CheckCircle, Upload, ShareAlt, Hdd, ChevronRight } from '@vicons/fa'
import { getAvailableDisks, getDownloadHistory } from '@/api/file/fileApi'
import { listSyncTasks, listConflicts } from '@/api/sync/syncApi'
import { myStorage } from '@/api/admin/adminApi'
import type { DiskInfo } from '@/api/file/fileTypes'
import type { SyncTask, SyncConflict } from '@/api/sync/syncTypes'
import { useTransferStore } from '@/store/useTransferStore'
import { useMonitor, fetchMonitorHistory } from '@/api/monitor/useMonitor'
import Sparkline from '@/components/Sparkline.vue'

const router = useRouter()
const transferStore = useTransferStore()

// 系统/网络指标走 WS 实时推送（3s 一帧），不再 HTTP 轮询——概览页跟着实时刷。
const { system, network, connected: monitorConnected } = useMonitor(3)
const disks = ref<DiskInfo[]>([])
const recentTasks = ref<SyncTask[]>([])
const conflicts = ref<SyncConflict[]>([])
const recentDownloads = ref<Array<{ file_name: string; created_at?: string; file_size?: number }>>([])
const quota = ref<{ used: number; total: number; percent: number } | null>(null)

const loading = ref(true)
const errors = ref<string[]>([])
let timer: number | undefined

const wsConnected = computed(() => transferStore.wsConnected)
const serviceOk = computed(() => monitorConnected.value || wsConnected.value)

/** 每块数据独立失败：任何一个接口挂了不该让整个首页空白。 */
async function loadAll() {
  errors.value = []
  const jobs: Array<Promise<void>> = [
    getAvailableDisks().then((d) => { disks.value = d.allowed_disks ?? [] }).catch((e) => { errors.value.push(`磁盘: ${e}`) }),
    listSyncTasks(1, 8).then((d) => { recentTasks.value = d.list ?? [] }).catch(() => {}),
    listConflicts().then((d) => { conflicts.value = d ?? [] }).catch(() => {}),
    getDownloadHistory(1, 5).then((d) => { recentDownloads.value = (d.list as any) ?? [] }).catch(() => {}),
    myStorage().then((d) => {
      quota.value = {
        used: d.config.used_quota,
        total: d.config.total_quota,
        percent: d.used_percent,
      }
    }).catch(() => {}),
  ]
  await Promise.all(jobs)
  loading.value = false
}

// 卡片右上角缩略趋势图：先拉一段历史垫底，再跟着 system 的 WS 推送实时追加——
// 和卡片上的数字用同一份数据源，天然同步刷新，不用另起轮询。
const SPARK_MAX_POINTS = 60
const cpuTrend = ref<number[]>([])
const memTrend = ref<number[]>([])

async function seedTrends() {
  try {
    const hist = await fetchMonitorHistory(1)
    const tail = hist.slice(-SPARK_MAX_POINTS)
    cpuTrend.value = tail.map((p) => p.cpu)
    memTrend.value = tail.map((p) => p.mem)
  } catch {
    // 拉不到就从空开始，靠后面的实时推送慢慢攒出趋势
  }
}

watch(system, (s) => {
  if (!s) return
  cpuTrend.value = [...cpuTrend.value, s.cpu.used_percent].slice(-SPARK_MAX_POINTS)
  memTrend.value = [...memTrend.value, s.memory.used_percent].slice(-SPARK_MAX_POINTS)
})

onMounted(() => {
  loadAll()
  seedTrends()
  timer = window.setInterval(loadAll, 15000) // 首页轮询放慢，不跟监控页抢
})
onUnmounted(() => {
  if (timer) window.clearInterval(timer)
})

function fmtBytes(n?: number): string {
  if (!n) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = n
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v.toFixed(i === 0 ? 0 : 1)} ${units[i]}`
}

function usageStatus(p: number): 'success' | 'warning' | 'error' {
  if (p >= 90) return 'error'
  if (p >= 70) return 'warning'
  return 'success'
}

const activeTaskCount = computed(
  () => recentTasks.value.filter((t) => t.sync_status === 'pending' || t.sync_status === 'syncing').length,
)

const onlineDevices = computed(() => network.value?.online_devices ?? 0)
const recentTab = ref<'all' | 'sync' | 'download'>('all')

interface ActivityRow {
  key: string
  name: string
  action: string
  size?: number
  status?: string
  time?: string
  kind: 'sync' | 'download'
}

function fmtShortTime(value?: string): string {
  if (!value) return '—'
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

function statusText(status?: string): string {
  switch (status) {
    case 'completed': return '已完成'
    case 'failed': return '失败'
    case 'syncing': return '同步中'
    case 'pending': return '等待中'
    case 'waiting_unlock': return '待解锁'
    default: return status || '—'
  }
}

function statusClass(status?: string): 'success' | 'error' | 'info' | 'warning' | 'default' {
  switch (status) {
    case 'completed': return 'success'
    case 'failed': return 'error'
    case 'syncing': return 'info'
    case 'pending':
    case 'waiting_unlock': return 'warning'
    default: return 'default'
  }
}

const recentActivities = computed<ActivityRow[]>(() => {
  const rows: ActivityRow[] = []
  recentTasks.value.forEach((task, index) => {
    rows.push({
      key: `sync-${task.id ?? index}`,
      name: task.file_name,
      action: '同步',
      size: task.file_size,
      status: task.sync_status,
      time: task.created_at,
      kind: 'sync',
    })
  })
  recentDownloads.value.forEach((item, index) => {
    rows.push({
      key: `download-${index}`,
      name: item.file_name,
      action: '下载',
      size: item.file_size,
      status: 'completed',
      time: item.created_at,
      kind: 'download',
    })
  })
  return rows.sort((a, b) => String(b.time || '').localeCompare(String(a.time || '')))
})

const filteredActivities = computed(() =>
  recentTab.value === 'all'
    ? recentActivities.value
    : recentActivities.value.filter((row) => row.kind === recentTab.value),
)

const activityColumns = computed<DataTableColumns<ActivityRow>>(() => [
  {
    title: '文件名称',
    key: 'name',
    minWidth: 220,
    render: (row) => h('div', { class: 'activity-name' }, [
      h('span', { class: 'activity-dot' }),
      h('span', { class: 'activity-text' }, row.name),
    ]),
  },
  { title: '操作', key: 'action', width: 100 },
  { title: '大小', key: 'size', width: 100, render: (row) => (row.size ? fmtBytes(row.size) : '—') },
  {
    title: '状态',
    key: 'status',
    width: 110,
    render: (row) => h('span', { class: `activity-status is-${statusClass(row.status)}` }, [
      h('span', { class: 'activity-status-dot' }),
      statusText(row.status),
    ]),
  },
  { title: '时间', key: 'time', width: 150, render: (row) => fmtShortTime(row.time) },
])

function goQuickShare() {
  router.push({ name: 'QuickShare' })
}
</script>

<template>
  <div class="dashboard">
    <header class="page-head">
      <div class="page-title">
        <h2>概览</h2>
        <span class="service-state" :class="serviceOk ? 'is-ok' : 'is-bad'" />
        <span class="service-text">{{ serviceOk ? '服务运行正常' : '服务未连接' }}</span>
      </div>
      <div class="page-actions">
        <n-button secondary @click="goQuickShare">
          <template #icon><n-icon><ShareAlt/></n-icon></template>
          快捷分享
        </n-button>
        <n-button type="primary" @click="router.push('/file/upload')">
          <template #icon><n-icon><Upload/></n-icon></template>
          上传文件
        </n-button>
      </div>
    </header>

    <n-alert v-if="errors.length" type="warning" closable>
      部分数据加载失败：{{ errors.join('；') }}
    </n-alert>

    <section class="stat-grid">
      <div class="stat-card" @click="router.push('/file/upload')">
        <n-icon class="stat-icon" :size="20"><Hdd/></n-icon>
        <div class="stat-label">我的存储</div>
        <div class="stat-value">{{ quota ? fmtBytes(quota.used) : '—' }}</div>
        <div class="stat-sub">{{ quota && quota.total > 0 ? `总配额 ${fmtBytes(quota.total)}` : '不限配额' }}</div>
      </div>
      <div class="stat-card" @click="router.push('/monitor/network')">
        <n-icon class="stat-icon" :size="20"><Desktop/></n-icon>
        <div class="stat-label">在线设备</div>
        <div class="stat-value">{{ onlineDevices }}</div>
        <div class="stat-sub">{{ onlineDevices ? '设备连接正常' : '暂无在线设备' }}</div>
      </div>
      <div class="stat-card" @click="router.push('/sync/manage')">
        <n-icon class="stat-icon" :size="20"><SyncAlt/></n-icon>
        <div class="stat-label">同步任务</div>
        <div class="stat-value">{{ activeTaskCount }}</div>
        <div class="stat-sub">{{ activeTaskCount ? '任务进行中' : '暂无进行中的任务' }}</div>
      </div>
      <div class="stat-card" @click="router.push('/sync/manage')">
        <n-icon class="stat-icon" :size="20"><CheckCircle/></n-icon>
        <div class="stat-label">待处理冲突</div>
        <div class="stat-value">{{ conflicts.length }}</div>
        <div class="stat-sub">{{ conflicts.length ? '需要人工选择保留哪一份' : '暂无冲突' }}</div>
      </div>
    </section>

    <section class="panel">
      <div class="panel-head">
        <h3>服务器资源</h3>
        <n-button text size="small" @click="router.push('/monitor/system')">
          详细监控 <n-icon :size="12"><ChevronRight/></n-icon>
        </n-button>
      </div>
      <div class="resource-grid">
        <div class="metrics">
          <div class="metric">
            <div class="metric-top">
              <span>CPU</span>
              <span>{{ system ? `${system.cpu.cores} 逻辑核心` : '—' }}</span>
            </div>
            <div class="metric-value">{{ system ? `${system.cpu.used_percent.toFixed(1)}%` : '—' }}</div>
            <Sparkline :points="cpuTrend" :color="chartTheme.colors.cpu" />
          </div>
          <div class="metric">
            <div class="metric-top">
              <span>内存</span>
              <span>{{ system ? `${fmtBytes(system.memory.used)} / ${fmtBytes(system.memory.total)}` : '—' }}</span>
            </div>
            <div class="metric-value">{{ system ? `${system.memory.used_percent.toFixed(1)}%` : '—' }}</div>
            <Sparkline :points="memTrend" :color="chartTheme.colors.memory" />
          </div>
        </div>
        <div class="disk-list">
          <div v-for="d in disks" :key="d.path" class="disk-row">
            <span class="disk-path" :title="d.path">{{ d.path }}</span>
            <n-progress
              class="disk-bar"
              type="line"
              :height="6"
              :show-indicator="false"
              :percentage="Math.round(d.used_percent * 10) / 10"
              :status="usageStatus(d.used_percent)"
            />
            <span class="disk-meta">{{ d.free_gb }} / {{ d.total_gb }}</span>
            <span class="disk-percent">{{ Math.round(d.used_percent) }}%</span>
          </div>
          <n-empty v-if="!disks.length" size="small" description="无可用磁盘" />
        </div>
      </div>
    </section>

    <section class="panel">
      <div class="panel-head">
        <h3>最近活动</h3>
        <n-button text size="small" @click="router.push('/transfers')">
          传输列表 <n-icon :size="12"><ChevronRight/></n-icon>
        </n-button>
      </div>
      <n-tabs v-model:value="recentTab" type="line" size="small">
        <n-tab-pane name="all" tab="全部" />
        <n-tab-pane name="sync" tab="文件同步" />
        <n-tab-pane name="download" tab="文件下载" />
      </n-tabs>
      <n-data-table
        :columns="activityColumns"
        :data="filteredActivities"
        size="small"
        :bordered="false"
        :pagination="false"
        :max-height="320"
      />
    </section>
  </div>
</template>

<style scoped>
.dashboard {
  padding: 24px;
  min-height: 100%;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.page-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
}

.page-title {
  display: flex;
  align-items: center;
  gap: 10px;
}

.page-title h2 {
  margin: 0;
  font-size: 22px;
  font-weight: 600;
  color: var(--color-text-title);
}

.service-state {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--color-success);
}

.service-state.is-bad {
  background: var(--color-error);
}

.service-text {
  font-size: 13px;
  color: var(--color-text-secondary);
}

.page-actions {
  display: flex;
  gap: 12px;
}

.stat-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 16px;
}

.stat-card {
  position: relative;
  padding: 16px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 8px;
  cursor: pointer;
  transition: border-color 0.15s ease, box-shadow 0.15s ease;
}

.stat-card:hover {
  border-color: var(--color-border-strong);
  box-shadow: 0 2px 10px rgba(0, 0, 0, 0.06);
}

.stat-icon {
  position: absolute;
  top: 16px;
  right: 16px;
  color: var(--color-primary);
}

.stat-label {
  margin-bottom: 8px;
  font-size: 13px;
  color: var(--color-text-secondary);
}

.stat-value {
  font-size: 28px;
  font-weight: 600;
  line-height: 1.2;
  color: var(--color-text-primary);
}

.stat-sub {
  margin-top: 6px;
  font-size: 12px;
  color: var(--color-text-tertiary);
}

.panel {
  padding: 16px 20px 18px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 8px;
}

.panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}

.panel-head h3 {
  margin: 0;
  font-size: 15px;
  font-weight: 600;
  color: var(--color-text-title);
}

.resource-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 24px;
  align-items: start;
}

.metrics {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 24px;
}

.metric-top {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
  font-size: 13px;
  color: var(--color-text-secondary);
}

.metric-top span:last-child {
  font-size: 12px;
  color: var(--color-text-tertiary);
}

.metric-value {
  margin: 6px 0 8px;
  font-size: 26px;
  font-weight: 600;
  color: var(--color-text-primary);
}

.disk-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.disk-row {
  display: grid;
  grid-template-columns: 34px minmax(0, 1fr) 110px 40px;
  align-items: center;
  gap: 10px;
}

.disk-path {
  font-size: 12px;
  color: var(--color-text-secondary);
}

.disk-meta {
  font-size: 12px;
  color: var(--color-text-tertiary);
  text-align: right;
  white-space: nowrap;
}

.disk-percent {
  font-size: 12px;
  color: var(--color-text-secondary);
  text-align: right;
}

.activity-name {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.activity-dot {
  width: 8px;
  height: 8px;
  flex-shrink: 0;
  border-radius: 2px;
  background: var(--color-primary-soft);
  border: 1px solid var(--color-primary-border);
}

.activity-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--color-text-primary);
}

.activity-status {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--color-text-secondary);
}

.activity-status-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--color-success);
}

.activity-status.is-error .activity-status-dot {
  background: var(--color-error);
}

.activity-status.is-info .activity-status-dot {
  background: var(--color-info);
}

.activity-status.is-warning .activity-status-dot {
  background: var(--color-warning);
}

.activity-status.is-default .activity-status-dot {
  background: var(--color-neutral);
}

@media (max-width: 1100px) {
  .stat-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .resource-grid {
    grid-template-columns: 1fr;
  }
}
</style>