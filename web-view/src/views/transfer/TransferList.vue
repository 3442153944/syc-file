<script setup lang="ts">
// 传输列表：上传 / 下载 / 同步 / 服务端同步记录四个 tab。
// 数据与操作逻辑在 useTransferList 中，本文件只负责呈现。
import { useRouter } from 'vue-router'
import {
  NButton,
  NEmpty,
  NList,
  NListItem,
  NPagination,
  NPopconfirm,
  NProgress,
  NSelect,
  NSpace,
  NSpin,
  NTag,
  NThing,
} from 'naive-ui'
import { useTransferList } from './TransferList/index'

const router = useRouter()
const {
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
} = useTransferList()

const goBack = () => router.back()
</script>

<template>
  <div class="transfer-page">
    <header class="page-head">
      <h2 class="title">传输列表</h2>
      <n-button size="small" @click="goBack">返回</n-button>
    </header>

    <section class="panel">
      <n-tabs type="line" animated>
        <n-tab-pane name="upload" :tab="`上传 (${store.activeUploads.length})`">
          <div class="tab-actions">
            <n-button size="small" quaternary @click="store.clearFinished('uploads')">清除已完成</n-button>
          </div>
          <n-empty v-if="!uploadList.length" description="暂无上传任务" class="empty" />
          <n-list v-else :show-divider="true">
            <n-list-item v-for="u in uploadList" :key="u.id">
              <n-thing>
                <template #header>
                  <span class="row-name" :title="u.name">
                    <n-tag v-if="u.kind === 'quick-share'" size="tiny" :bordered="false" class="kind-tag">快传</n-tag>
                    {{ u.name }}
                  </span>
                </template>
                <template #header-extra>
                  <n-tag
                    size="small"
                    :type="u.status === 'done' ? 'success' : u.status === 'error' ? 'error' : 'info'"
                  >
                    {{ uploadLabels[u.status] }}
                  </n-tag>
                </template>
                <n-progress
                  v-if="u.status === 'uploading' || u.status === 'paused'"
                  :percentage="uploadPercent(u)"
                  :height="6"
                  :show-indicator="false"
                />
                <div class="row-meta">
                  <span>{{ formatBytes(u.sent) }} / {{ u.total ? formatBytes(u.total) : '…' }}</span>
                  <span class="speed">{{ uploadSpeedText(u) }}</span>
                  <span>{{ formatTime(u.startedAt) }}</span>
                </div>
                <div v-if="u.error" class="row-err">{{ u.error }}</div>
                <template v-if="u.kind === 'quick-share'" #footer>
                  <n-space size="small">
                    <n-button v-if="desktop && u.status === 'uploading'" size="small" @click="controlUpload(u.id, 'pause')">暂停</n-button>
                    <n-button v-if="u.status === 'paused'" size="small" @click="controlUpload(u.id, 'resume')">继续</n-button>
                    <n-button v-if="u.status === 'uploading' || u.status === 'paused'" size="small" @click="controlUpload(u.id, 'cancel')">取消</n-button>
                    <n-button v-if="u.shareUrl" size="small" @click="copyLink(u.shareUrl)">复制链接</n-button>
                  </n-space>
                </template>
              </n-thing>
            </n-list-item>
          </n-list>
        </n-tab-pane>

        <n-tab-pane name="download" :tab="`下载 (${store.activeDownloads.length})`">
          <div class="tab-actions">
            <n-button size="small" quaternary @click="store.clearFinished('downloads')">清除已完成</n-button>
          </div>
          <n-empty v-if="!downloadList.length" description="暂无下载任务" class="empty" />
          <n-list v-else :show-divider="true">
            <n-list-item v-for="d in downloadList" :key="d.id">
              <n-thing>
                <template #header>
                  <span class="row-name" :title="d.name">{{ d.name }}</span>
                </template>
                <template #header-extra>
                  <n-tag
                    size="small"
                    :type="d.status === 'done' ? 'success' : d.status === 'error' ? 'error' : d.status === 'blocked' ? 'warning' : 'info'"
                  >
                    {{ d.status === 'downloading' ? '下载中' : d.status === 'done' ? '完成' : d.status === 'blocked' ? '等待解锁' : '失败' }}
                  </n-tag>
                </template>
                <div class="row-meta">
                  <span class="path" :title="d.path">{{ d.path }}</span>
                  <span>{{ formatTime(d.startedAt) }}</span>
                </div>
                <div v-if="d.error" class="row-err">{{ d.error }}</div>
              </n-thing>
            </n-list-item>
          </n-list>
        </n-tab-pane>

        <n-tab-pane name="sync" :tab="`同步${store.activeSyncUploads.length ? ' (' + store.activeSyncUploads.length + ')' : ''}`">
          <div class="sync-status">
            <n-tag :type="store.wsConnected ? 'success' : 'error'" size="small">{{ store.wsConnected ? 'WS 已连接' : 'WS 断开' }}</n-tag>
            <n-tag :type="store.syncEngineRunning ? 'success' : 'default'" size="small">{{ store.syncEngineRunning ? '引擎运行中' : '引擎未启动' }}</n-tag>
            <n-tag size="small">待处理任务 {{ store.pendingTasks.length }}</n-tag>
            <n-tag :type="store.conflicts.length ? 'warning' : 'default'" size="small">冲突 {{ store.conflicts.length }}</n-tag>
            <n-button size="small" quaternary @click="store.clearFinished('syncEvents')">清空日志</n-button>
          </div>

          <template v-if="store.conflicts.length">
            <h3 class="block-title">冲突待办</h3>
            <n-list :show-divider="true">
              <n-list-item v-for="c in store.conflicts" :key="c.id">
                <n-thing>
                  <template #header>
                    <span class="row-name" :title="c.relative_path">{{ c.file_name }}</span>
                  </template>
                  <template #header-extra>
                    <n-popconfirm>
                      <template #trigger>
                        <n-button size="small" type="warning" ghost>处理</n-button>
                      </template>
                      请在「同步管理」页处理冲突
                    </n-popconfirm>
                  </template>
                  <div class="row-meta"><span class="path">{{ c.relative_path }}</span></div>
                </n-thing>
              </n-list-item>
            </n-list>
          </template>

          <h3 class="block-title">活动日志（本次运行）</h3>
          <n-empty v-if="!syncList.length" description="暂无同步活动" class="empty" />
          <n-list v-else :show-divider="true">
            <n-list-item v-for="s in syncList" :key="s.id">
              <n-thing>
                <template #header>
                  <span class="row-name" :title="s.path">{{ s.path.split(/[\\/]/).pop() || s.path }}</span>
                </template>
                <template #header-extra>
                  <n-tag
                    size="small"
                    :type="s.status === 'done' ? 'success' : s.status === 'error' ? 'error' : s.status === 'uploading' ? 'info' : 'default'"
                  >
                    {{ s.kind }}{{ s.status === 'uploading' ? '(进行中)' : s.status === 'done' ? '(完成)' : s.status === 'error' ? '(失败)' : '' }}
                  </n-tag>
                </template>
                <div class="row-meta">
                  <span class="path" :title="s.path">{{ s.path }}</span>
                  <span>{{ formatTime(s.time) }}</span>
                </div>
                <div v-if="s.error" class="row-err">{{ s.error }}</div>
              </n-thing>
            </n-list-item>
          </n-list>
        </n-tab-pane>

        <n-tab-pane name="records" :tab="`同步记录 (${taskTotal})`">
          <div class="records-actions">
            <n-select
              v-model:value="taskStatus"
              :options="taskStatusOptions"
              size="small"
              style="width: 140px"
              @update:value="onTaskStatusChange"
            />
            <n-space size="small">
              <n-button size="small" quaternary :loading="taskLoading" @click="loadTasks">刷新</n-button>
              <n-popconfirm @positive-click="clearFinishedTasks">
                <template #trigger>
                  <n-button size="small" type="error" ghost>清理已完成/失败</n-button>
                </template>
                删除全部已完成与失败的任务记录？进行中的任务不受影响。
              </n-popconfirm>
            </n-space>
          </div>

          <n-spin :show="taskLoading">
            <n-empty v-if="!taskList.length" description="暂无同步记录" class="empty" />
            <n-list v-else :show-divider="true">
              <n-list-item v-for="t in taskList" :key="t.id">
                <n-thing>
                  <template #header>
                    <span class="row-name" :title="t.relative_path">{{ t.file_name || t.relative_path }}</span>
                  </template>
                  <template #header-extra>
                    <n-tag size="small" :type="taskStatusMeta(t.sync_status).type">{{ taskStatusMeta(t.sync_status).label }}</n-tag>
                  </template>
                  <div class="row-meta">
                    <span class="path" :title="t.relative_path">#{{ t.id }} · {{ taskTypeLabel(t.task_type) }} · {{ t.relative_path }}</span>
                    <span>{{ t.created_at?.slice(0, 19).replace('T', ' ') }}</span>
                  </div>
                  <div v-if="t.error" class="row-err">{{ t.error }}</div>
                </n-thing>
              </n-list-item>
            </n-list>
          </n-spin>

          <div class="pager">
            <n-pagination
              :page="taskPage"
              :item-count="taskTotal"
              :page-size="taskPageSize"
              @update:page="onTaskPageChange"
            />
          </div>
        </n-tab-pane>
      </n-tabs>
    </section>
  </div>
</template>

<style scoped>
.transfer-page {
  padding: 24px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.page-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.title {
  margin: 0;
  font-size: 20px;
  font-weight: 600;
  color: var(--color-text-title);
}

.panel {
  padding: 16px 20px;
  background: var(--color-surface);
  border: 1px solid var(--color-border);
  border-radius: 8px;
}

.tab-actions {
  display: flex;
  justify-content: flex-end;
  margin-bottom: 8px;
}

.empty {
  padding: 32px 0;
}

/* 列表行高按规范 40–48px */
.panel :deep(.n-list-item) {
  padding: 10px 0;
}

.row-name {
  display: inline-block;
  max-width: 100%;
  font-size: 14px;
  font-weight: 500;
  color: var(--color-text-primary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.row-meta {
  display: flex;
  justify-content: space-between;
  gap: 16px;
  margin-top: 4px;
  font-size: 12px;
  color: var(--color-text-tertiary);
}

.row-meta .path {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.speed {
  color: var(--color-primary);
  font-variant-numeric: tabular-nums;
}

.row-err {
  margin-top: 4px;
  font-size: 12px;
  color: var(--color-error);
}

.kind-tag {
  margin-right: 4px;
  vertical-align: 1px;
}

.sync-status {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 12px;
}

.block-title {
  margin: 16px 0 8px;
  font-size: 14px;
  font-weight: 600;
  color: var(--color-text-secondary);
}

.records-actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 12px;
}

.pager {
  display: flex;
  justify-content: flex-end;
  margin-top: 12px;
}
</style>