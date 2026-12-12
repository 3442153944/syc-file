<template>
  <div class="YlDataRowActions">
    <div class="actions" :style="actionsStyle">
      <div class="actions-item" v-for="(item, index) in formatedActions" :key="item.event || index">

        <!-- Poptip confirm → NPopover + 取消/确定按钮；展开状态按操作区分，避免同时弹多个。 -->
        <NPopover
            v-if="item.event === 'destroy'"
            trigger="click"
            placement="top"
            :show="confirmKey === actionKey(item, index)"
            @update:show="open => syncConfirm(item, index, open)"
        >
          <template #trigger>
            <NButton type="error" text size="small" :loading="item.loading">
              {{ item.label }}
            </NButton>
          </template>
          <div style="max-width: 240px">
            <div style="margin-bottom: 8px">您是否要删除当前数据?</div>
            <div style="display: flex; gap: 8px; justify-content: flex-end">
              <NButton size="tiny" @click="closeConfirm">取消</NButton>
              <NButton size="tiny" type="primary" @click="confirmDestroy(item)">确定</NButton>
            </div>
          </div>
        </NPopover>

        <NDropdown
            v-else-if="useDropdown(item)"
            trigger="click"
            placement="bottom"
            :options="dropdownOptions(item)"
            @select="key => onCommand(item, key)"
        >
          <NButton type="primary" text size="small" @click="onDropdownTrigger(item)">
            {{ item.label }}
            <NIcon class="yl-action-caret" :size="10"><ChevronDown /></NIcon>
          </NButton>
        </NDropdown>

        <NButton
            v-else
            text
            :type="buttonType(item.type || 'primary')"
            :dashed="item.type === 'dashed'"
            size="small"
            :loading="item.loading"
            :disabled="item.disabled"
            @click="onClick(item)"
        >
          {{ item.label }}
        </NButton>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, h, reactive, ref } from 'vue';
import { NButton, NDropdown, NIcon, NPopover, NSpin, useMessage } from 'naive-ui'
import { ChevronDown } from '@vicons/fa';
import type { DropdownOption } from 'naive-ui';
import { useAction } from "./useAction"; // 根据实际路径调整

const props = defineProps({
  model: { type: Object, default: () => ({}) },
  actions: { type: Array, default: () => [] },
  onAct: { type: Function, default: () => {}  },
  align: { type: String, default: 'center' }
});

const message = useMessage();
const { formatActions } = useAction();

const formatedActions = computed(() => {
  // formatActions 克隆出来的是普通对象，naive-ui 下拉只能通过 options 表达子项；
  // 包一层 reactive，load 异步补齐 item.actions / item.loading 后下拉菜单能立即刷新。
  return formatActions(props.actions as any)
      .filter((i: any) => i.visible === void 0 || i.visible)
      .map((i: any) => reactive(i));
});

const actionsStyle = computed(() => ({
  justifyContent: props.align === 'center' ? 'center' : (props.align === 'right' ? 'flex-end' : 'flex-start'),
  display: 'flex',
  gap: '8px',
  flexWrap: 'wrap' as const
}));

type NButtonType = 'default' | 'primary' | 'info' | 'success' | 'warning' | 'error';
/** iView 的 Button type → naive-ui 的 NButton type；text/dashed 在 naive-ui 里是独立属性。 */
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

const onClick = (action: any) => {
  if (typeof props.onAct === "function") props.onAct(action, props.model);
};

const useDropdown = (action: any) => Array.isArray(action.actions) || typeof action.load === "function";

const onDropdownTrigger = async (action: any) => {
  if (typeof action.load === "function") {
    action.actions = [];
    action.loading = true;
    try {
      action.actions = await action.load();
    } catch (err: any) {
      message.error(err.message || '加载失败'); // iView Message → naive-ui useMessage
    } finally {
      action.loading = false;
    }
  }
};

const LOADING_OPTION_KEY = '__loading__';
/** 原 DropdownMenu（Spin 占位 + DropdownItem 列表）→ NDropdown options；子项 key 用下标，点击时再取回操作。 */
const dropdownOptions = (item: any): DropdownOption[] => {
  const options: DropdownOption[] = [];
  if (item.loading) {
    // 加载中占位：原来是下拉里居中的小号 Spin，这里用一个不可选中的菜单项承载。
    options.push({
      key: LOADING_OPTION_KEY,
      disabled: true,
      label: () => h('div', { style: 'text-align: center; padding: 10px;' }, h(NSpin, { size: 'small' })),
    });
  }
  if (item.actions && item.actions.length) {
    formatActions(item.actions).forEach((act: any, index: number) => {
      options.push({ key: `act-${index}`, label: act.label });
    });
  }
  return options;
};

/** 同一时间只展开一个删除确认气泡；key 与 v-for 的 key 一致（event，缺省退回下标）。 */
const confirmKey = ref<string | number | null>(null);
const actionKey = (item: any, index: number) => item.event || index;
const syncConfirm = (item: any, index: number, open: boolean) => {
  if (open) confirmKey.value = actionKey(item, index);
  else if (confirmKey.value === actionKey(item, index)) confirmKey.value = null;
};
const closeConfirm = () => { confirmKey.value = null; };
/** 气泡里点「确定」：先收起气泡再派发，与原来 Poptip 的 @on-ok 行为一致。 */
const confirmDestroy = (item: any) => {
  closeConfirm();
  onClick(item);
};

const onCommand = (item: any, key: string | number) => {
  const name = String(key);
  // 加载占位项不可选；其余 key 形如 act-0，按同一下标取回格式化后的子操作再派发。
  if (!name.startsWith('act-')) return;
  const act = formatActions(item.actions || [])[Number(name.slice(4))];
  if (act) onClick(act);
};
</script>

<style scoped>
/* 原 less 嵌套块（.actions-item）里只有一条注释：naive-ui 的 text 按钮没有 iView 那种内置 padding，
   不需要再覆盖样式；项目未安装 less，这里改为普通 CSS，class 结构保持不变。 */
.YlDataRowActions .actions .actions-item {
}
/* 文本符号替代原来的 iView Icon（ios-arrow-down）。 */
.yl-action-caret { margin-left: 3px; font-size: 12px; line-height: 1; vertical-align: middle; }
</style>