// 根据你项目的实际路径引入 RowAction 和 Action 接口

import {RowAction} from './table';

export function useAction() {
    /**
     * 格式化/归一化操作按钮配置
     * 1. 过滤掉脏数据
     * 2. 初始化响应式状态（loading、disabled 等）
     * 3. (预留) 权限校验：如果 action 里带有 permission 字段，可在此处拦截
     */
    const formatActions = (actions: Array<any>): RowAction[] => {
        if (!actions || !Array.isArray(actions)) {
            return [];
        }

        return actions
            .filter(Boolean) // 过滤掉 null/undefined
            .map(action => {
                return {
                    ...action,
                    // 兜底基础状态，确保组件解构时不会报错
                    visible: action.visible !== false, // 只要没明确设为 false，默认展示
                    // 保留原始 disabled（可能是布尔值或函数），不做转换
                    loading: action.loading || false,
                    type: action.type || 'primary',

                    // 如果有嵌套的子菜单 (dropdown)，递归格式化
                    actions: action.actions && Array.isArray(action.actions)
                        ? formatActions(action.actions)
                        : undefined
                };
            });
    };

    return {
        formatActions
    };
}