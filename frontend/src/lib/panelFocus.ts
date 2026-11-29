/**
 * 侧栏面板聚焦请求（异步组件配套）
 *
 * 面板组件改为按需加载后，`selectPanel()` 只改 store，组件要等 chunk 解析 + Vue 挂载
 * 才存在；原先「打开面板后同步 dispatch 自定义事件」会早于监听器注册而丢失焦点。
 * 这里额外保留一条短暂有效的 pending 请求，由面板 onMounted 消费；已经挂载的面板
 * 仍由同名 CustomEvent 立即聚焦，两条路径互不冲突。
 */
type FocusTarget = "search" | "command-history";

const EVENTS: Record<FocusTarget, string> = {
  search: "myterm:focus-search",
  "command-history": "myterm:focus-history",
};

/** 超过该时长未消费的请求视为过期，避免面板早已挂载时残留到下次打开误聚焦 */
const PENDING_TTL_MS = 2000;

let pending: { target: FocusTarget; at: number } | null = null;

/** 请求聚焦某面板：通知已挂载的面板，同时为尚未挂载的异步面板留一条记录 */
export const requestPanelFocus = (target: FocusTarget): void => {
  pending = { target, at: Date.now() };
  window.dispatchEvent(new CustomEvent(EVENTS[target]));
};

/** 面板挂载时消费：返回本次是否需要把焦点移到输入框 */
export const takePanelFocus = (target: FocusTarget): boolean => {
  if (!pending || pending.target !== target) return false;
  const fresh = Date.now() - pending.at < PENDING_TTL_MS;
  pending = null;
  return fresh;
};
