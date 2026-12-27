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
  search: "mytermbuddy:focus-search",
  "command-history": "mytermbuddy:focus-history",
};

/** 超过该时长未消费的请求视为过期，避免面板早已挂载时残留到下次打开误聚焦 */
const PENDING_TTL_MS = 2000;

/** 待消费请求：`query` 用于「带着内容打开搜索」这类场景（如右键搜索带入选中文本） */
let pending: { target: FocusTarget; at: number; query?: string } | null = null;

/**
 * 请求聚焦某面板：通知已挂载的面板，同时为尚未挂载的异步面板留一条记录。
 *
 * `query` 为可选的预填内容，随请求一起下发（事件 detail 与 pending 记录两条路径都带），
 * 让面板无论已挂载还是正在异步加载都能拿到同一份预填值。
 */
export const requestPanelFocus = (target: FocusTarget, query?: string): void => {
  pending = { target, at: Date.now(), query };
  window.dispatchEvent(new CustomEvent(EVENTS[target], { detail: { query } }));
};

/**
 * 面板挂载时消费：返回是否需要聚焦，以及请求携带的预填内容。
 * 过期或不属于该面板的请求一律不消费（`focus: false`）。
 */
export const takePanelFocus = (target: FocusTarget): { focus: boolean; query?: string } => {
  if (!pending || pending.target !== target) return { focus: false };
  const fresh = Date.now() - pending.at < PENDING_TTL_MS;
  const query = pending.query;
  pending = null;
  return fresh ? { focus: true, query } : { focus: false };
};
