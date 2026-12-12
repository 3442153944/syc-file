<template>
  <div ref="container" class="mt-action-group mt-responsive-actions"
       :class="{ 'mt-responsive-actions-wrap': forceWrap }" :style="{ justifyContent: justify }">
    <!-- 测量层始终保留全部按钮与更多触发器，不参与布局或交互；折叠后仍能测到完整内容宽度。 -->
    <div ref="measureLayer" class="mt-action-measure" aria-hidden="true">
      <NButton v-for="(action, index) in actions" :key="index" data-measure-action size="small"
               :type="buttonType(action.type || (hasChildren(action) ? 'default' : 'primary'))"
               :text="action.type === 'text'" :dashed="action.type === 'dashed'" :loading="action.loading"
               :focusable="false" class="mt-action-btn" tabindex="-1">
        <NIcon v-if="actionIcon(action.icon)" class="mt-action-icon" :size="12"><component :is="actionIcon(action.icon)" /></NIcon>{{ action.label }}<NIcon v-if="hasChildren(action)" class="mt-action-caret" :size="10"><ChevronDown /></NIcon>
      </NButton>
      <NButton data-measure-more type="primary" size="small" class="mt-action-btn" :focusable="false" tabindex="-1">更多操作<NIcon class="mt-action-caret" :size="10"><ChevronDown /></NIcon></NButton>
    </div>
    <template v-for="action in visible">
      <!-- 嵌套 actions → 收进下拉，用于压缩低频操作；父操作的禁用状态传递给子操作。 -->
      <NDropdown v-if="hasChildren(action)" :key="'drop-' + actionKey(action)" trigger="hover" placement="bottom-end"
                 :options="toOptions(nestedEntries(action))" @select="key => choose(nestedEntries(action), key)">
        <NButton size="small" :type="buttonType(action.type || 'default')" :text="action.type === 'text'"
                 :dashed="action.type === 'dashed'" class="mt-action-btn" :disabled="isDisabled(action)"
                 :loading="action.loading" data-action-button :data-collapsible="action.alwaysShow ? '0' : '1'">
          <NIcon v-if="actionIcon(action.icon)" class="mt-action-icon" :size="12"><component :is="actionIcon(action.icon)" /></NIcon>{{ action.label }}<NIcon class="mt-action-caret" :size="10"><ChevronDown /></NIcon>
        </NButton>
      </NDropdown>
      <!-- Poptip confirm → NPopover + 取消/确定按钮，展开状态由 confirmIndex 控制，避免同时弹多个。 -->
      <NPopover v-else-if="action.confirm || action.event === 'destroy'" :key="'confirm-' + actionKey(action)"
                trigger="click" placement="top" :show="confirmIndex === actionKey(action)"
                @update:show="open => syncConfirm(action, open)">
        <template #trigger>
          <NButton size="small" :type="buttonType(action.type || 'primary')" :text="action.type === 'text'"
                   :dashed="action.type === 'dashed'" class="mt-action-btn" :disabled="isDisabled(action)"
                   :loading="action.loading" data-action-button :data-collapsible="action.alwaysShow ? '0' : '1'">
            <NIcon v-if="actionIcon(action.icon)" class="mt-action-icon" :size="12"><component :is="actionIcon(action.icon)" /></NIcon>{{ action.label }}
          </NButton>
        </template>
        <div style="max-width: 240px">
          <div style="margin-bottom: 8px">{{ action.confirmText || '确定执行此操作吗？' }}</div>
          <div style="display: flex; gap: 8px; justify-content: flex-end">
            <NButton size="tiny" @click="confirmIndex = null">取消</NButton>
            <NButton size="tiny" type="primary" @click="confirm(action)">确定</NButton>
          </div>
        </div>
      </NPopover>
      <NButton v-else :key="'button-' + actionKey(action)" size="small" :type="buttonType(action.type || 'primary')"
               :text="action.type === 'text'" :dashed="action.type === 'dashed'" class="mt-action-btn"
               :disabled="isDisabled(action)" :loading="action.loading"
               data-action-button :data-collapsible="action.alwaysShow ? '0' : '1'" @click="dispatch(action)">
        <NIcon v-if="actionIcon(action.icon)" class="mt-action-icon" :size="12"><component :is="actionIcon(action.icon)" /></NIcon>{{ action.label }}
      </NButton>
    </template>
    <!-- 只有两个及以上操作被收起时才显示更多；只剩一个时直接展示该按钮，与 PageQuery 一致。 -->
    <NDropdown v-if="showMenu" trigger="hover" placement="bottom-end" :options="overflowOptions"
               @select="key => choose(overflowEntries, key)">
      <NButton type="primary" size="small" class="mt-action-btn mt-action-more mt-action-more-trigger" title="更多操作"
               data-action-button data-collapsible="0">
        <span class="mt-action-more-label">更多操作</span><NIcon class="mt-action-caret" :size="10"><ChevronDown /></NIcon>
      </NButton>
    </NDropdown>
  </div>
</template>
<script setup lang="ts">
import { computed, ref, h, type Component } from 'vue';
import { NButton, NDropdown, NIcon, NPopover, useDialog } from 'naive-ui';
import { Plus, Edit, Trash, Redo, Download, Upload, Search, Eye, ChevronDown, Times, EllipsisH, Circle } from '@vicons/fa';
import type { DropdownOption } from 'naive-ui';
import { resolveDisabled } from './helpers';
import type { TableAction } from './table';
import { useActionOverflow } from './composables/useActionOverflow';

const props = defineProps<{ actions: TableAction[]; row: Record<string, any>; align?: string }>();
const emit = defineEmits<{ (event: 'act', action: TableAction): void }>();
const actions = computed(() => props.actions.filter(action => action.visible !== false));
const { container, measureLayer, visible, overflow, showMenu, forceWrap } = useActionOverflow(actions);
/** 全局 NDialogProvider 提供；原生 iView Modal.confirm 换成 naive-ui 的 dialog.warning。 */
const dialog = useDialog();

type NButtonType = 'default' | 'primary' | 'info' | 'success' | 'warning' | 'error';
/** iView 的 Button type → naive-ui 的 NButton type；text/dashed 在 naive-ui 里是独立属性，不参与映射。 */
const buttonType = (type?: string): NButtonType => {
  switch (type) {
    case 'primary':
    case 'info':
    case 'success':
    case 'warning':
    case 'error':
      return type;
    default:
      return 'default';
  }
};
/**
 * 图标名 → @vicons/fa 组件：操作按钮与测量层共用同一份映射，
 * 保证收起前后的按钮宽度一致。
 */
const actionIcon = (icon?: string): Component | null => {
  if (!icon) return null;
  const name = icon.toLowerCase();
  if (name.includes('add') || name.includes('plus')) return Plus;
  if (name.includes('create') || name.includes('edit') || name.includes('compose')) return Edit;
  if (name.includes('trash') || name.includes('delete')) return Trash;
  if (name.includes('refresh') || name.includes('loading') || name.includes('sync')) return Redo;
  if (name.includes('download')) return Download;
  if (name.includes('upload')) return Upload;
  if (name.includes('search')) return Search;
  if (name.includes('eye')) return Eye;
  if (name.includes('arrow-dropdown') || name.includes('arrow-down')) return ChevronDown;
  if (name.includes('close') || name.includes('cancel')) return Times;
  if (name.includes('more')) return EllipsisH;
  return Circle;
};

/**
 * 列 align -> 合法的 flex justify-content 值。
 * CSS 的 justify-content 不认 'left'/'right'，需转换为 flex-start/flex-end。
 */
const justify = computed(() => props.align === 'left' ? 'flex-start' : props.align === 'right' ? 'flex-end' : 'center');
const hasChildren = (action: TableAction) => !!action.actions?.length;
const actionKey = (action: TableAction) => actions.value.indexOf(action);
const isDisabled = (action: TableAction) => resolveDisabled(action.disabled, props.row) || !!action.loading;
const dispatch = (action: TableAction) => {
  if (action.visible !== false && !isDisabled(action)) emit('act', action);
};
interface MenuEntry { key: string; label: string; action: TableAction; disabled: boolean }
/** 过滤不可见子操作；折叠嵌套操作时保留父级名称，点击仍派发原始叶子操作。 */
const menuEntries = (items: TableAction[], prefix: string[] = [], disabled = false, path = ''): MenuEntry[] =>
  items.flatMap((action, index) => {
    if (action.visible === false) return [];
    const key = path + index;
    const label = [...prefix, action.label];
    const blocked = disabled || isDisabled(action);
    return hasChildren(action)
      // 组名本身是「更多操作」时不进前缀：外层 overflow 触发器已叫「更多操作」，
      // 再拼会显示成「更多操作 / 驳回」这种冗余文本
      ? menuEntries(action.actions!, action.label === '更多操作' ? prefix : label, blocked, key + '-')
      : [{ key, label: label.join(' / '), action, disabled: blocked }];
  });
const nestedEntries = (action: TableAction) => menuEntries(action.actions || [], [], isDisabled(action));
const overflowEntries = computed(() => menuEntries(overflow.value));
/** 原 DropdownMenu 的标记式菜单项 → NDropdown options；loading 子操作用旋转符号代替 ios-loading 图标。 */
const toOptions = (entries: MenuEntry[]): DropdownOption[] =>
  entries.map(entry => ({
    key: entry.key,
    label: entry.action.loading
      ? () => h('span', { class: 'mt-action-loading' }, [h(NIcon, { size: 12 }, { default: () => h(Redo) }), entry.label])
      : entry.label,
    disabled: entry.disabled,
  }));
const overflowOptions = computed(() => toOptions(overflowEntries.value));
/** 当前展开的二次确认气泡；按操作下标记录，同一时间只允许一个。 */
const confirmIndex = ref<number | null>(null);
const syncConfirm = (action: TableAction, open: boolean) => {
  if (open) confirmIndex.value = actionKey(action);
  else if (confirmIndex.value === actionKey(action)) confirmIndex.value = null;
};
/** 气泡里点「确定」：先收起气泡再派发，与原来 Poptip 的 @on-ok 行为一致。 */
const confirm = (action: TableAction) => {
  confirmIndex.value = null;
  dispatch(action);
};
/** 下拉子项点击：带确认的子操作（confirm 或 destroy）先二次确认再派发，其余直接派发。 */
const choose = (entries: MenuEntry[], key: string | number) => {
  const entry = entries.find(item => item.key === String(key));
  if (!entry || entry.disabled || isDisabled(entry.action)) return;
  if (entry.action.confirm || entry.action.event === 'destroy') {
    const confirmedRow = props.row;
    dialog.warning({ title: '确认', content: entry.action.confirmText || '确定执行此操作吗？',
      positiveText: '确定', negativeText: '取消', onPositiveClick: () => {
        // 确认期间虚拟行可能被复用，不能将原操作派发到新的行。
        if (props.row === confirmedRow) dispatch(entry.action);
      } });
  } else dispatch(entry.action);
};
</script>
<style scoped>
.mt-responsive-actions { position: relative; display: flex; width: 100%; min-width: 0; gap: 5px; flex-wrap: nowrap; align-items: center; }
.mt-responsive-actions > * { flex-shrink: 0; }
.mt-responsive-actions-wrap { flex-wrap: wrap; }
/* 极窄列至少保留可点击的菜单入口，文字省略而不让整个触发器被单元格裁掉。 */
.mt-action-more { max-width: 100%; }
.mt-action-more-trigger { max-width: 100%; }
.mt-action-more-label { display: inline-block; max-width: calc(100% - 14px); overflow: hidden; text-overflow: ellipsis; vertical-align: middle; white-space: nowrap; }
/* 文本符号替代原来的 iView Icon（md-arrow-dropdown / ios-loading / 动态 icon），尺寸贴近 Icon size=14。 */
.mt-action-icon { margin-right: 3px; font-size: 13px; line-height: 1; }
.mt-action-caret { margin-left: 3px; font-size: 12px; line-height: 1; vertical-align: middle; }
/* 隐藏层只用于测量，不能撑开列宽，也不能被键盘聚焦或截获鼠标事件。 */
.mt-action-measure { position: absolute; left: 0; top: 0; display: inline-flex; gap: 5px; width: max-content; visibility: hidden; pointer-events: none; white-space: nowrap; }
.mt-action-measure > * { flex-shrink: 0; }
</style>
