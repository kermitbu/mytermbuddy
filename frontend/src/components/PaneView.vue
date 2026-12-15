<script setup lang="ts">
/**
 * PaneView —— 主区 pane 树递归渲染组件
 *
 * 组件职责：
 * - split 节点：按方向（horizontal 左右 / vertical 上下）渲染两个子 PaneView + 可拖拽分割条（调 ratio）
 * - leaf 节点：渲染 TabBar（tab 点击激活 / × 关闭 / 右键菜单：改名、复制、拆分、标签颜色 / HTML5 拖拽）+ TerminalCanvas 终端显示
 * - tab 拖到 pane 边缘 25% 区域 → 该边缘分屏；拖到中心 → 移动到该 pane（指示遮罩由 paneStore.dropHint 驱动）
 * - 每个 tab 可单独设置标签颜色：右键菜单内直接平铺色板（不做二级菜单，少一次悬停与点击），
 *   hover 色块即在目标 tab 上预览，点击写入 store；色条 / 选中态顶条 / 图标三处同步体现
 *
 * props：
 * - node：当前子树的根节点（PaneLeaf | PaneSplit）
 *
 * 说明：显示区为 TerminalCanvas（订阅 Rust `session-output` 快照 + Canvas 2D 渲染）。
 */
import { computed, defineAsyncComponent, nextTick, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { usePaneStore, type PaneNode, type TermTab } from "../stores/paneStore";
import { usePinnedStore } from "../stores/pinnedStore";
import { sessionTabLabel, useSessionStore } from "../stores/sessionStore";
import { useConfigStore } from "../stores/configStore";
import { ACCENT_SWATCHES, swatchLabel } from "../theme/theme";
import TerminalCanvas from "./TerminalCanvas.vue";
import WelcomeView from "./WelcomeView.vue";
import BroadcastView from "./BroadcastView.vue";
import { glyphColor, hostGlyph, hostGlyphColor, NERD, nf } from "../theme/nerdIcons";
import { t } from "../lib/i18n";

// 设置页只在打开设置 tab 后才需要，异步加载避免拖累主区首屏 bundle
const SettingsPage = defineAsyncComponent(() => import("./SettingsPage.vue"));
// 反馈页同理：仅有用户点开活动栏反馈入口时才加载
const FeedbackPage = defineAsyncComponent(() => import("./FeedbackPage.vue"));
// 目录对比页：双栏对比/穿梭同步，仅点开对应 tab 时才加载
const DirComparePanel = defineAsyncComponent(() => import("./DirComparePanel.vue"));

/** 页面型视图 tab（设置 / 反馈 / 目录对比 / 欢迎）：无对应终端会话，不占子标签栏，也不参与新建/复制/固定 */
const isViewTab = (tab: TermTab) =>
  tab.kind === "settings" ||
  tab.kind === "feedback" ||
  tab.kind === "dir-compare" ||
  tab.kind === "welcome";

/** 色板 hover 预览：只作用于右键菜单当前指向的 tab，离开色块即恢复，不写入 store */
const preview = ref<{ tabId: string; color: string } | null>(null);

// ========== 最近使用的标签颜色 ==========
const RECENT_COLORS_KEY = "myterm.recentTagColors";
const MAX_RECENT_COLORS = 6;
const MAX_DISPLAY_COLORS = 11; // 色板最多展示 11 个 + 1 个自定义按钮 = 12 格
/** 最近使用的颜色（localStorage 持久化，最多 6 个，自定义颜色优先入列） */
const recentTagColors = ref<string[]>(loadRecentColors());
function loadRecentColors(): string[] {
  try {
    const raw = localStorage.getItem(RECENT_COLORS_KEY);
    if (!raw) return [];
    const arr = JSON.parse(raw);
    if (!Array.isArray(arr)) return [];
    return arr.filter((x) => typeof x === "string" && /^#[0-9a-f]{6}$/i.test(x)).slice(0, MAX_RECENT_COLORS);
  } catch {
    return [];
  }
}
function saveRecentColors() {
  try {
    localStorage.setItem(RECENT_COLORS_KEY, JSON.stringify(recentTagColors.value));
  } catch {
    /* 存储空间不足或隐私模式，静默忽略 */
  }
}
/** 合并色板：recent 在前、预设在后（去重），截到 11 个；不在 recent 的自定义色也可能被追加到末尾 */
const displaySwatches = computed(() => {
  const seen = new Set<string>();
  const out: { hex: string; label: string; custom: boolean }[] = [];
  for (const hex of recentTagColors.value) {
    seen.add(hex.toLowerCase());
    out.push({ hex, label: t("term.swatch.recent"), custom: true });
  }
  for (const c of ACCENT_SWATCHES) {
    if (seen.has(c.hex.toLowerCase())) continue;
    seen.add(c.hex.toLowerCase());
    out.push({ hex: c.hex, label: swatchLabel(c), custom: false });
    if (out.length >= MAX_DISPLAY_COLORS) break;
  }
  return out.slice(0, MAX_DISPLAY_COLORS);
});
/** 把刚用过的 hex 挪到 recent 首位（去重、截断、持久化） */
function pushRecentColor(hex: string) {
  const h = hex.toLowerCase();
  // 预设色也允许进 recent（用户高频用某个预设色的话），但不必特意区分
  const list = [h, ...recentTagColors.value.filter((x) => x.toLowerCase() !== h)];
  recentTagColors.value = list.slice(0, MAX_RECENT_COLORS);
  saveRecentColors();
}
/** tab 当前应显示的标签色：预览色优先，其次才是已保存的颜色；都没有则返回 null */
const tabTagColor = (t: TermTab): string | null =>
  (preview.value?.tabId === t.id ? preview.value.color : null) ?? t.tagColor ?? null;
/** 只在该 tab 有颜色时绑定 CSS 变量，未设色让样式里的 var() 回退到主题 accent */
const tabStyle = (t: TermTab) => {
  const c = tabTagColor(t);
  return c ? { "--tab-tag-color": c } : null;
};

/** tab 前的 Nerd Fonts 图标：群发视图→喇叭、设置页→齿轮、反馈页→对话；其余按主机（优先用户自定义图标/颜色，反查 session 主机） */
const tabGlyph = (t: TermTab): number => {
  if (t.kind === "broadcast") return NERD.bullhorn;
  if (t.kind === "settings") return NERD.gear;
  if (t.kind === "feedback") return NERD.comment;
  if (t.kind === "dir-compare") return NERD.server;
  if (t.kind === "welcome") return NERD.robot;
  return hostGlyph(t.hostId ? (session.findHostById(t.hostId) ?? t) : t);
};
/** tab 图标颜色：用户给该标签单独设的颜色最优先，其次按主机品牌色；群发用喇叭色、设置/反馈/欢迎用主题强调色 */
const tabColor = (t: TermTab): string => {
  const own = tabTagColor(t);
  if (own) return own;
  if (t.kind === "broadcast") return glyphColor(NERD.bullhorn);
  if (
    t.kind === "settings" ||
    t.kind === "feedback" ||
    t.kind === "dir-compare" ||
    t.kind === "welcome"
  )
    return "var(--accent)";
  return hostGlyphColor(t.hostId ? (session.findHostById(t.hostId) ?? t) : t);
};

/**
 * 子标签显示文案：开启「主机子标签栏」后，标签栏只列当前主机的会话，
 * 自动生成的「序号. 主机名」里的主机名与标题栏主标签重复，这里改为「会话 N / 连接 N」：
 * - 本地 shell → 会话 N
 * - SSH → 连接 N
 * 用户自定义改名（不再匹配自动命名规则）、群发视图或关闭子标签模式时，保持原标题。
 * 设置 tab 的文案直接取 i18n，随界面语言切换实时更新。
 */
const subTabTitle = (tab: TermTab): string => {
  if (tab.kind === "settings") return t("settings.title");
  if (tab.kind === "feedback") return t("feedback.title");
  if (tab.kind === "dir-compare") return t("panel.dir-compare.title");
  if (tab.kind === "welcome") return t("welcome.tabTitle");
  if (!cfg.config.hostSubTabs || tab.kind === "broadcast") return tab.title;
  const host = tab.hostId ? session.findHostById(tab.hostId) : null;
  // 与连接列表共用同一套命名规则，保证两处显示一致
  return sessionTabLabel(tab.title, host?.name, !!tab.ssh, true);
};

defineOptions({ name: "PaneView" });

const props = defineProps<{ node: PaneNode }>();
const store = usePaneStore();
const session = useSessionStore();
const pinned = usePinnedStore();
const cfg = useConfigStore();

/**
 * TabBar 渲染列表：被隐藏主机的 tab 不展示标签，仅激活中的那个例外
 * （用户在连接列表点选该主机具体会话 → activateTab 激活 → 临时可见，切走即再次隐藏）。
 * 开启「主机子标签栏」后，只保留与当前 pane 活动标签同主机的会话（子标签）。
 * 显示区的 TerminalCanvas 循环【不做】此过滤——全部画布保持挂载 + v-show 切换，
 * 过滤会导致后台终端组件销毁重建、丢失输出订阅（性能红线，见 TerminalCanvas 挂载注释）。
 */
const barTabs = computed(() => {
  const n = props.node;
  if (n.kind !== "leaf") return [];
  // 设置页 / 反馈页 / 欢迎页只在标题栏顶层标签里体现，不占用子标签栏
  const visible = n.tabs.filter(
    (t) =>
      !isViewTab(t) &&
      !(t.hostId && store.hiddenHostTabs.has(t.hostId) && t.id !== n.activeTabId),
  );
  if (!cfg.config.hostSubTabs) return visible;
  // 子标签模式：以本 pane 活动标签所属主机为准，仅展示同主机会话
  const active = n.tabs.find((t) => t.id === n.activeTabId);
  if (!active) return visible;
  const key = store.hostKeyOf(active);
  return visible.filter((t) => store.hostKeyOf(t) === key);
});

/**
 * 是否显示本 pane 的子标签栏：设置页 / 反馈页 / 欢迎页激活时整块被页面内容占满，
 * 这些页面本身也不作为子标签出现，因此整条标签栏隐藏；切回终端后自动恢复。
 */
const showTabBar = computed(() => {
  const n = props.node;
  if (n.kind !== "leaf") return false;
  const active = n.tabs.find((t) => t.id === n.activeTabId) ?? n.tabs[0];
  return active ? !isViewTab(active) : true;
});

// ========== tab 内联改名（右键菜单入口，回车/失焦提交，Esc 取消） ==========
// 改名写入 TermTab.title，段3「会话」列表动态读取它，故两处天然联动
const vFocus = { mounted: (el: HTMLInputElement) => { el.focus(); el.select(); } };
const editingTabId = ref<string | null>(null);
const editingName = ref("");
const startTabRename = (t: TermTab) => {
  editingTabId.value = t.id;
  editingName.value = t.title;
};
const onTabClick = (paneId: string, t: TermTab) => {
  if (editingTabId.value === t.id) return;
  store.activateTab(paneId, t.id);
};
const commitTabRename = (t: TermTab) => {
  const name = editingName.value.trim();
  // 改名同步由 renameTab 内部派发 SESSION_META_EVENT，pinnedStore 订阅后即时落盘
  if (name) store.renameTab(t.id, name);
  editingTabId.value = null;
};

/**
 * 双击 tab 标题：按设置页 tabDoubleClickAction 分发
 * - duplicate（默认）：为该 tab 所属主机再开一个新会话
 * - rename：进入内联改名
 * - none：无动作
 */
const onTabTitleDblClick = (t: TermTab) => {
  // 设置 / 反馈 / 欢迎 tab 标题固定取 i18n，改名无意义；也没有主机可复制
  if (isViewTab(t)) return;
  const action = cfg.config.tabDoubleClickAction;
  if (action === "none") return;
  if (action === "rename") {
    startTabRename(t);
    return;
  }
  // duplicate
  if (!t.hostId) return;
  const host = session.allHosts.find((h) => h.id === t.hostId);
  if (!host) return;
  const newId = session.openHostNewTab(host);
  // 缺少凭据时 openHostNewTab 会改为打开补全弹窗并返回空串，此处不能激活空 tab
  if (newId && store.activePaneId) store.activateTab(store.activePaneId, newId);
};

/**
 * 是否已有一次「新建子标签」在等待异步目录解析落定（每个 PaneView 实例独立）。
 * 加号入口是异步的（PEB shell 要 invoke session_cwd）：期间用户可能连点或改切标签，
 * 用实例级布尔把「解析目录 → 建 tab」串成临界区，避免一次手势生成多个 tab、或用过期源标签复制。
 */
let newSubTabPending = false;

/**
 * 新建子标签的公共前置校验：空 pane 建默认终端；群发 / 页面型 / 无宿主标签忽略。
 * 返回 { paneId, source }，调用方据此决定用 live cwd 还是家目录。
 * 用 props.node 而非 store.activePaneId，保证新标签落在当前 pane（多分屏时更直觉）。
 */
const prepareNewSubTab = (): { paneId: string; source: TermTab } | null => {
  const n = props.node;
  if (n.kind !== "leaf") return null;
  const active = n.tabs.find((t) => t.id === n.activeTabId) ?? n.tabs[0];
  if (!active) {
    store.openDefaultTerminal(); // 空 pane：行为原样保留
    return null;
  }
  if (active.kind === "broadcast" || isViewTab(active) || !active.hostId) return null;
  return { paneId: n.id, source: active };
};

/**
 * 新建子标签统一编排：
 * - useLiveCwd=true（加号）：配置开启时先取源会话当前目录再复制；关闭时第三参省略，沿用创建时目录；
 * - useLiveCwd=false（双击空白）：第三参传 null → 家目录。
 * 两者都沿用 duplicateTab 的主机 / shell / SSH / 标签色继承语义。
 * 源标签在 await 前捕获，期间即使用户切了标签也复制点击那一刻的活动会话。
 */
const createSubTab = async (useLiveCwd: boolean) => {
  if (newSubTabPending) return;
  const prepared = prepareNewSubTab();
  if (!prepared) return;
  newSubTabPending = true;
  try {
    let cwdOverride: string | null | undefined;
    if (useLiveCwd) {
      // 配置关闭 → 不传第三参（沿用源 tab 创建时 cwd）；开启 → 传 live cwd，取不到为空串（家目录）
      cwdOverride = cfg.config.newTabInheritCwd
        ? await store.resolveLiveCwd(prepared.source)
        : undefined;
    } else {
      cwdOverride = null; // 双击空白：不指定目录 → 家目录
    }
    store.duplicateTab(prepared.paneId, prepared.source.id, cwdOverride);
  } finally {
    newSubTabPending = false; // 无论成败都释放，避免异常导致按钮永久失效
  }
};

/** 点右侧「+」：按配置决定是否沿用当前激活会话的目录 */
const onNewSubTabFromButton = () => void createSubTab(true);
/** 双击标签栏空白：始终在家目录新建 */
const onNewSubTabFromBlank = () => void createSubTab(false);
/** 群发 / 设置视图没有对应主机，加号置灰提示不可用；空 pane 允许新建默认终端 */
const canNewSubTab = computed(() => {
  const n = props.node;
  if (n.kind !== "leaf") return false;
  const active = n.tabs.find((t) => t.id === n.activeTabId) ?? n.tabs[0];
  return !active || (active.kind !== "broadcast" && !isViewTab(active));
});

// ========== tab 同 pane 内拖拽重排（视觉指示） ==========
/** 当前作为放置目标的 tab id（null = 无） */
const dropTargetTabId = ref<string | null>(null);
const onTabDragOver = (t: TermTab) => {
  dropTargetTabId.value = t.id;
};
const onTabDrop = (t: TermTab) => {
  dropTargetTabId.value = null;
  store.dropOnTab(props.node.id, t.id);
};
const clearDropTarget = () => {
  dropTargetTabId.value = null;
};
const cancelTabRename = () => {
  editingTabId.value = null;
};

// ========== 分割条拖拽（仅 split 分支） ==========

/** 正在拖拽的分割条所属 split id（null = 未拖拽） */
const draggingSplitId = ref<string | null>(null);

/** 分割条 pointerdown：锁定指针，开始拖拽 */
const onDividerDown = (e: PointerEvent, node: PaneNode) => {
  if (node.kind !== "split") return;
  draggingSplitId.value = node.id;
  (e.target as HTMLElement).setPointerCapture(e.pointerId);
  document.body.style.cursor = node.direction === "horizontal" ? "col-resize" : "row-resize";
  document.body.style.userSelect = "none";
  e.preventDefault();
};

/** 分割条 pointermove：按方向把鼠标位置换算成占比（以父 split 容器为基准） */
const onDividerMove = (e: PointerEvent) => {
  if (!draggingSplitId.value) return;
  const divider = e.currentTarget as HTMLElement;
  const parent = divider.parentElement;
  if (!parent) return;
  const rect = parent.getBoundingClientRect();
  // 按 split 方向取对应坐标轴换算占比（horizontal 左右分屏用 X，vertical 上下分屏用 Y）
  const isHorizontal = parent.classList.contains("dir-horizontal");
  const ratio = isHorizontal
    ? (e.clientX - rect.left) / rect.width
    : (e.clientY - rect.top) / rect.height;
  store.setSplitRatio(draggingSplitId.value, ratio);
};

/** 分割条拖拽结束：恢复光标与选区 */
const onDividerUp = () => {
  if (!draggingSplitId.value) return;
  draggingSplitId.value = null;
  document.body.style.cursor = "";
  document.body.style.userSelect = "";
};

// ========== tab 右键拆分菜单（仅 leaf 分支） ==========

/** 菜单状态：记录菜单针对的 tab 与屏幕坐标（null = 关闭） */
const menu = ref<{ tab: TermTab; x: number; y: number } | null>(null);

/** 打开右键菜单（顺带激活该 tab）。
 *  色板让菜单明显变高，等 DOM 渲染后按视口边界回收坐标，避免靠近屏幕右下角时菜单被裁掉。 */
const openTabMenu = (e: MouseEvent, tab: TermTab) => {
  menu.value = { tab, x: e.clientX, y: e.clientY };
  if (props.node.kind === "leaf") store.activateTab(props.node.id, tab.id);
  void nextTick(() => {
    const el = menuEl.value;
    if (!el || !menu.value) return;
    const rect = el.getBoundingClientRect();
    menu.value.x = Math.max(8, Math.min(menu.value.x, window.innerWidth - rect.width - 8));
    menu.value.y = Math.max(8, Math.min(menu.value.y, window.innerHeight - rect.height - 8));
  });
};

/** 关闭菜单（同时清掉 hover 预览，避免菜单收起后 tab 还留着未确认的颜色） */
const closeTabMenu = () => {
  menu.value = null;
  preview.value = null;
};

/** 菜单项点击：执行拆分后关闭菜单 */
const splitFromMenu = (direction: "horizontal" | "vertical") => {
  if (!menu.value || props.node.kind !== "leaf") return;
  store.splitTab(props.node.id, menu.value.tab.id, direction);
  closeTabMenu();
};

/** 菜单项点击：进入内联改名（复用双击改名同一套状态与提交逻辑） */
const renameFromMenu = () => {
  if (!menu.value) return;
  startTabRename(menu.value.tab);
  closeTabMenu();
};

/** 菜单项点击：复制当前 tab（相同 shell/目录/SSH 参数新开一个，插在原 tab 右侧） */
const duplicateFromMenu = () => {
  if (!menu.value || props.node.kind !== "leaf") return;
  store.duplicateTab(props.node.id, menu.value.tab.id);
  closeTabMenu();
};

/** tab 的会话 id：本地会话 = tab.id，SSH 会话 = tab.sessionId（与侧栏连接菜单同一取法） */
const tabSessionId = (tab: TermTab): string => tab.sessionId || tab.id;

/** 菜单项点击：固定 / 取消固定该 tab —— 与侧栏连接右键走同一套 pinnedStore 逻辑，
 *  保存主机 / shell / 目录 / 名字，下次启动自动恢复；群发 / 设置 tab 无会话，菜单项已禁用 */
const togglePinFromMenu = () => {
  if (!menu.value) return;
  const tab = menu.value.tab;
  if (tab.kind === "broadcast" || isViewTab(tab) || !tab.hostId) return;
  const sid = tabSessionId(tab);
  if (pinned.isPinned(sid)) pinned.unpinSession(sid);
  else pinned.pinSession(sid);
  closeTabMenu();
};

/** 显式关闭 tab（× 按钮）：终端 tab 同步关掉后端 PTY 会话；群发 / 设置视图 tab 无对应会话，仅关 tab */
const closeTabAndSession = (tab: TermTab) => {
  if (props.node.kind !== "leaf") return;
  if ((tab.kind ?? "terminal") === "terminal") {
    invoke("close_session", { sessionId: tab.sessionId, hostId: tab.hostId }).catch(() => {});
  }
  store.closeTab(props.node.id, tab.id);
};

/** 菜单项点击：关闭当前 tab（复用 × 按钮路径，终端 tab 同步关闭后端会话） */
const closeFromMenu = () => {
  if (!menu.value) return;
  closeTabAndSession(menu.value.tab);
  closeTabMenu();
};

// ========== tab 标签颜色（色板直接平铺在右键菜单里） ==========
/** hover / 键盘聚焦色块：把颜色临时预览到菜单所指的 tab 上，先看效果再决定要不要点 */
const previewSwatch = (hex: string) => {
  if (menu.value) preview.value = { tabId: menu.value.tab.id, color: hex };
};
/** 离开色块：恢复成该 tab 已保存的颜色 */
const clearSwatchPreview = () => {
  preview.value = null;
};
/** 点击色块 / 清除颜色：写入 store 后立即收起菜单；传 null 表示恢复默认。
   选中颜色（不论预设还是自定义）都会推入「最近使用」首位，下次打开菜单自动排在最前 */
const applyTabColor = (hex: string | null) => {
  if (!menu.value) return;
  if (hex) pushRecentColor(hex);
  store.setTabColor(menu.value.tab.id, hex);
  closeTabMenu();
};

// ========== 激活 tab 自动滚入可视区（VSCode 行为） ==========
// tab 开多后标签会横向溢出：新开/切换的 tab 若在视口外，需要自动滚动，避免用户手动拖滚动条
const tabbarEl = ref<HTMLElement | null>(null);

/**
 * 让当前激活 tab 完整露出：左侧被裁则向左滚、右侧被裁则向右滚，
 * 仅做最小幅度滚动（已可见时不动），两端留 6px 与 tabbar 内边距一致。
 */
const revealActiveTab = () => {
  const bar = tabbarEl.value;
  if (!bar) return;
  const active = bar.querySelector<HTMLElement>(".t-tab.is-active");
  if (!active) return;
  const barRect = bar.getBoundingClientRect();
  const tabRect = active.getBoundingClientRect();
  const EDGE = 6;
  // 向左被裁：反向补齐左侧差值
  if (tabRect.left < barRect.left + EDGE) {
    bar.scrollLeft -= barRect.left + EDGE - tabRect.left;
    return;
  }
  // 向右被裁：正向补齐右侧差值
  if (tabRect.right > barRect.right - EDGE) {
    bar.scrollLeft += tabRect.right - (barRect.right - EDGE);
  }
};

// 只在 leaf 节点有 tabbar；nextTick 等新 tab 的 DOM 插入后再测量（否则量不到新标签）
watch(
  () => (props.node.kind === "leaf" ? props.node.activeTabId : null),
  () => nextTick(revealActiveTab),
  { immediate: true },
);

// ========== 全局监听：点击任意处 / Esc 关闭右键菜单（随实例卸载移除，避免树收缩后监听泄漏） ==========
/** 菜单 DOM 引用：用于区分「点在菜单内部」还是「点在菜单外」 */
const menuEl = ref<HTMLElement | null>(null);
/** 自定义颜色 picker 引用：模板里隐藏的 <input type="color">，通过 ref.click() 打开 */
const customColorPicker = ref<HTMLInputElement | null>(null);
/** color picker 打开期间置 true：临时屏蔽全局 pointerdown 关闭菜单逻辑，
 *  避免系统调色板关闭瞬间触发的 document pointerdown 被误判为"点在菜单外" */
const colorPickerOpen = ref(false);
const onGlobalPointerDown = (e: PointerEvent) => {
  // color picker 打开期间一律忽略：原生调色板是独立窗口，关闭瞬间浏览器会把焦点还给 document，
  // 此时触发的 pointerdown target 为 html/body，不应关闭右键菜单
  if (colorPickerOpen.value) return;
  // 点在菜单内部时不能关闭：捕获阶段先关会让 Vue 在 pointerup 前移除菜单 DOM，导致菜单项 click 落空
  if (menuEl.value && e.target instanceof Node && menuEl.value.contains(e.target)) return;
  closeTabMenu();
};
const onGlobalKeyDown = (e: KeyboardEvent) => {
  if (e.key === "Escape") closeTabMenu();
};
window.addEventListener("pointerdown", onGlobalPointerDown, true); // 捕获阶段：先于 tab 点击关闭
window.addEventListener("keydown", onGlobalKeyDown);

// ========== tab 溢出时的左右滚动箭头 ==========
/** 箭头显隐：仅在对应方向还有未露出的 tab 时显示 */
const canScrollLeft = ref(false);
const canScrollRight = ref(false);
/** 是否存在横向溢出：决定两侧箭头是否出现（无溢出时完全不渲染） */
const hasTabOverflow = ref(false);
/** 单次点击的滚动步长（约 3 个标签宽度） */
const TAB_SCROLL_STEP = 180;

const updateTabScrollHints = () => {
  const bar = tabbarEl.value;
  if (!bar) return;
  const max = bar.scrollWidth - bar.clientWidth;
  hasTabOverflow.value = max > 1;
  canScrollLeft.value = bar.scrollLeft > 1;
  canScrollRight.value = max > 1 && bar.scrollLeft < max - 1;
};

/** 点击箭头：固定步长平滑滚动（滚动事件会回头刷新箭头显隐） */
const scrollTabs = (dir: -1 | 1) => {
  tabbarEl.value?.scrollBy({ left: dir * TAB_SCROLL_STEP, behavior: "smooth" });
};

/**
 * tab 栏滚轮：鼠标停在标签上时，垂直滚轮转为水平滚动（VSCode 风格）。
 * - 内容未溢出时不拦截，避免无意义地吞掉滚轮；
 * - 触控板横向滚动（|deltaX| 占优）交给浏览器原生处理，避免重复滚动；
 * - deltaMode 0=像素 / 1=行 / 2=页，统一折算成像素再改 scrollLeft。
 */
const onTabWheel = (e: WheelEvent) => {
  const bar = tabbarEl.value;
  if (!bar || bar.scrollWidth - bar.clientWidth <= 1) return;
  if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
  const delta = e.deltaY;
  if (!delta) return;
  e.preventDefault();
  const factor = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? bar.clientWidth : 1;
  bar.scrollLeft += delta * factor;
};

/** tab 增删/改名会改变总宽度，重新判断箭头显隐 */
watch(
  () =>
    props.node.kind === "leaf"
      ? props.node.tabs.map((t) => `${t.id}:${t.title}`).join("|")
      : "",
  () => nextTick(updateTabScrollHints),
);

// tab 栏不显示滚动条：原生条压成 0 高，滚动完全由滚轮 onTabWheel / 左右箭头驱动。
/** tab 栏宽度变化（窗口缩放 / 侧栏开合 / 箭头出现占位）时刷新箭头显隐 */
let tabbarResizeObserver: ResizeObserver | null = null;
watch(tabbarEl, (el) => {
  tabbarResizeObserver?.disconnect();
  tabbarResizeObserver = null;
  if (el) {
    tabbarResizeObserver = new ResizeObserver(updateTabScrollHints);
    tabbarResizeObserver.observe(el);
    nextTick(updateTabScrollHints);
  }
});

onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeyDown);
  tabbarResizeObserver?.disconnect();
});
</script>

<template>
  <!-- 分裂节点：两个子树 + 中间可拖拽分割条 -->
  <div v-if="node.kind === 'split'" class="pane-split" :class="`dir-${node.direction}`">
    <section class="split-child" :style="{ flexBasis: `${node.ratio * 100}%` }">
      <PaneView :node="node.children[0]" />
    </section>
    <div
      class="split-divider"
      @pointerdown="onDividerDown($event, node)"
      @pointermove="onDividerMove"
      @pointerup="onDividerUp"
      @pointercancel="onDividerUp"
    />
    <section class="split-child" :style="{ flexBasis: `${(1 - node.ratio) * 100}%` }">
      <PaneView :node="node.children[1]" />
    </section>
  </div>

  <!-- 叶子节点：TabBar + Canvas 显示区 -->
  <div
    v-else
    class="pane-leaf"
    :class="{ 'is-active': node.id === store.activePaneId }"
    @pointerdown="store.activatePane(node.id)"
  >
    <!-- Tab Bar：tab 点击激活 / × 关闭 / 可拖拽 / 右键拆分菜单
      tab 溢出时左右两端出现滚动箭头（仅溢出方向显示），点击按固定步长平滑滚动 -->
    <div v-if="showTabBar" class="tabbar-wrap">
      <!-- 仅在 tab 溢出时出现；到边界不隐藏而是禁用，避免连点时误触最右 tab 的关闭按钮 -->
      <template v-if="hasTabOverflow">
        <button
          class="tab-arrow is-left"
          :disabled="!canScrollLeft"
          :title="t('term.tabbar.scrollLeft')"
          @click="scrollTabs(-1)"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M10 3 L5 8 L10 13" />
          </svg>
        </button>
      </template>
      <div
        ref="tabbarEl"
        class="pane-tabbar"
        :class="{ 'has-overflow': hasTabOverflow }"
        @scroll="updateTabScrollHints"
        @wheel="onTabWheel"
        @dblclick.self="onNewSubTabFromBlank"
      >
        <!-- barTabs：过滤被隐藏主机的 tab（激活中的例外），见 script 内 barTabs 注释 -->
        <div
          v-for="tab in barTabs"
          :key="tab.id"
          class="t-tab"
          :class="{ 'is-active': tab.id === node.activeTabId, 'is-drop-target': dropTargetTabId === tab.id, 'is-dead': tab.disconnected === true }"
          :style="tabStyle(tab)"
          :draggable="editingTabId !== tab.id"
          :title="isViewTab(tab) ? subTabTitle(tab) : tab.title"
          @click="onTabClick(node.id, tab)"
          @dragstart="store.beginTabDrag(node.id, tab.id, $event)"
          @dragend="store.endTabDrag(); clearDropTarget()"
          @dragover.prevent="onTabDragOver(tab)"
          @dragleave="clearDropTarget"
          @drop.stop="onTabDrop(tab)"
          @contextmenu.prevent="openTabMenu($event, tab)"
        >
          <input
            v-if="editingTabId === tab.id"
            v-model="editingName"
            v-focus
            class="t-rename"
            :size="Math.max(4, editingName.length || 4)"
            @click.stop
            @keydown.enter="commitTabRename(tab)"
            @keydown.esc="cancelTabRename"
            @blur="commitTabRename(tab)"
          />
          <template v-else>
            <span class="t-ico" :style="tabColor(tab) ? { color: tabColor(tab) } : null">{{ nf(tabGlyph(tab)) }}</span>
            <span class="t-title" @dblclick="onTabTitleDblClick(tab)">{{ subTabTitle(tab) }}</span>
            <!-- SSH 断开标记：远程断线后 tab 保留（激活自动重连），红点提示状态 -->
            <span v-if="tab.disconnected" class="t-dead-dot" :title="t('term.tab.disconnected')" />
          </template>
          <span class="t-close" :title="t('term.tab.close')" @click.stop="closeTabAndSession(tab)">×</span>
        </div>
        <!-- 新建子标签：紧跟最后一个标签（浏览器式），标签溢出时随标签条一起滚动 -->
        <button
          class="tab-new"
          :disabled="!canNewSubTab"
          :title="canNewSubTab ? t('term.tab.newSubTab') : t('term.tab.newSubTabDisabled')"
          @click="onNewSubTabFromButton"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M8 3 V13 M3 8 H13" />
          </svg>
        </button>
      </div>
      <template v-if="hasTabOverflow">
        <button
          class="tab-arrow is-right"
          :disabled="!canScrollRight"
          :title="t('term.tabbar.scrollRight')"
          @click="scrollTabs(1)"
        >
          <svg viewBox="0 0 16 16" aria-hidden="true">
            <path d="M6 3 L11 8 L6 13" />
          </svg>
        </button>
      </template>
    </div>

    <!-- 终端显示区：每个 tab 一个 TerminalCanvas（v-show 保持后台会话持续渲染/输出），+ 拖放落点判定 -->
    <div
      class="pane-body"
      @dragover="store.dragOverPane(node.id, $event)"
      @dragleave="store.dragLeavePane(node.id)"
      @drop.prevent="store.dropOnPane(node.id)"
    >
      <template v-for="t in node.tabs" :key="t.id">
        <!-- 群发视图 / 设置页 tab：独立分块组件（无单会话，不挂 TerminalCanvas）；其余 tab 仍为 TerminalCanvas。
        //  全部挂载 + v-show 切换可见，保留后台终端 tab 的输出订阅（与原有 v-show 语义一致） -->
        <BroadcastView v-if="t.kind === 'broadcast'" v-show="t.id === node.activeTabId" />
        <SettingsPage v-else-if="t.kind === 'settings'" v-show="t.id === node.activeTabId" />
        <FeedbackPage v-else-if="t.kind === 'feedback'" v-show="t.id === node.activeTabId" />
        <DirComparePanel v-else-if="t.kind === 'dir-compare'" v-show="t.id === node.activeTabId" />
        <!-- 欢迎标签：与主区空态共用 WelcomeView（应用介绍 + 常用快捷键），打开连接时被新 tab 顶替 -->
        <WelcomeView v-else-if="t.kind === 'welcome'" v-show="t.id === node.activeTabId" />
        <TerminalCanvas
          v-else
          v-show="t.id === node.activeTabId"
          :session-id="t.sessionId"
          :shell="t.shell"
          :cwd="t.cwd"
          :host-id="t.hostId"
          :session-name="t.title"
          :ssh="t.ssh"
          :disconnected="t.disconnected === true"
          :ssh-error="t.sshError"
          :active="t.id === node.activeTabId && node.id === store.activePaneId"
        />
      </template>
      <div v-if="!node.tabs.length" class="canvas-empty">{{ t("term.pane.empty") }}</div>

      <!-- tab 拖放放置指示（边缘分屏区 / 中心移动区） -->
      <div
        v-if="store.dropHint?.paneId === node.id"
        class="drop-indicator"
        :class="`edge-${store.dropHint.edge}`"
      />
    </div>

    <!-- tab 右键菜单（Teleport 到 body，避免被 overflow 裁剪） -->
    <Teleport to="body">
      <div
        v-if="menu"
        ref="menuEl"
        class="tab-ctx-menu"
        :style="{ left: `${menu.x}px`, top: `${menu.y}px` }"
        @pointerdown.stop
      >
        <button
          class="ctx-item"
          :disabled="menu.tab.kind === 'broadcast' || isViewTab(menu.tab)"
          @click="togglePinFromMenu"
        >{{ pinned.isPinned(tabSessionId(menu.tab)) ? t("sessions.unpin") : t("sessions.pin") }}</button>
        <button
          class="ctx-item"
          :disabled="isViewTab(menu.tab)"
          @click="renameFromMenu"
        >{{ t("term.ctx.rename") }}</button>
        <div class="ctx-sep" />
        <!-- 标签颜色：色板直接平铺在一级菜单里，hover 即预览、点击即应用，比二级子菜单少一层交互 -->
        <div class="ctx-label">{{ t("term.ctx.tagColor") }}</div>
        <div class="tag-swatches">
          <!-- 最多 11 个色板（最近使用优先、预设色板兜底）+ 最后 1 格是自定义颜色按钮 = 12 格 / 2 行 -->
          <button
            v-for="c in displaySwatches"
            :key="c.hex"
            type="button"
            class="tag-swatch"
            :class="{ sel: menu.tab.tagColor === c.hex }"
            :style="{ background: c.hex }"
            :title="c.label"
            :aria-label="t('term.ctx.tagColorAria', { label: c.label })"
            @mouseenter="previewSwatch(c.hex)"
            @mouseleave="clearSwatchPreview"
            @focus="previewSwatch(c.hex)"
            @blur="clearSwatchPreview"
            @click="applyTabColor(c.hex)"
          ></button>
          <!-- 第 12 格：自定义颜色 -->
          <input
            ref="customColorPicker"
            type="color"
            class="tag-swatch tag-swatch-custom"
            :title="t('term.ctx.customColor')"
            :aria-label="t('term.ctx.customColor')"
            :value="menu?.tab.tagColor ?? '#7aa2f7'"
            @focus="colorPickerOpen = true"
            @blur="colorPickerOpen = false"
            @change="applyTabColor(($event.target as HTMLInputElement).value)"
          />
        </div>
        <button
          class="ctx-item tag-clear"
          :disabled="!menu.tab.tagColor"
          @click="applyTabColor(null)"
        >{{ t("term.ctx.clearColor") }}</button>
        <div class="ctx-sep" />
        <button
          class="ctx-item"
          :disabled="menu.tab.kind === 'broadcast' || isViewTab(menu.tab)"
          :title="t('term.ctx.duplicateTitle')"
          @click="duplicateFromMenu"
        >{{ t("term.ctx.duplicate") }}</button>
        <button class="ctx-item" @click="closeFromMenu">{{ t("term.ctx.close") }}</button>
        <div class="ctx-sep" />
        <button class="ctx-item" @click="splitFromMenu('horizontal')">{{ t("term.ctx.splitRight") }}</button>
        <button class="ctx-item" @click="splitFromMenu('vertical')">{{ t("term.ctx.splitDown") }}</button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
/* ===== split：按方向排列两个子树，child 用 flex-basis 百分比控制占比 ===== */
.pane-split {
  display: flex;
  width: 100%;
  height: 100%;
  overflow: hidden;
}
.pane-split.dir-horizontal {
  flex-direction: row;
}
.pane-split.dir-vertical {
  flex-direction: column;
}
.split-child {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  flex-grow: 0;
  flex-shrink: 0;
}

/* 分割条：1px 视觉 + 5px 命中区（半透明延伸），hover 高亮 */
.split-divider {
  position: relative;
  flex: 0 0 1px;
  background: var(--border);
  z-index: 2;
}
.dir-horizontal > .split-divider {
  cursor: col-resize;
  margin: 0 -2px;
  width: 5px;
}
.dir-vertical > .split-divider {
  cursor: row-resize;
  margin: -2px 0;
  height: 5px;
}
.split-divider:hover {
  background: var(--accent);
}

/* ===== leaf：上 TabBar 下显示区 ===== */
.pane-leaf {
  display: flex;
  flex-direction: column;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: var(--bg-panel);
}

/* TabBar：VSCode 风格，活动 tab 顶部蓝条 */
/* 包裹层：左右箭头作为独立 flex 项占位，tabbar 自身负责横向滚动（箭头不遮挡 tab 内容） */
.tabbar-wrap {
  display: flex;
  align-items: stretch;
  flex-shrink: 0;
  /* 栏底分隔线放包裹层：tabbar 自身不带 border，标签下沿直接贴这条线；
     颜色用 --bg-base，让选中子标签和下方终端内容连成一体 */
  border-bottom: 1px solid var(--bg-base);
}
.tabbar-wrap .pane-tabbar {
  flex: 1 1 auto;
  min-width: 0;
}
/* 左右滚动箭头：与 tab 栏同高同底色，hover 提亮（仅在 tab 溢出时渲染） */
.tab-arrow {
  flex-shrink: 0;
  width: 20px;
  padding: 0;
  border: none;
  background: var(--bg-panel);
  color: var(--fg-muted);
  line-height: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: default;
  user-select: none;
}
.tab-arrow svg {
  width: 12px;
  height: 12px;
}
/* SVG chevron：线条箭头，比字符更规整、不同字体下也不会走形 */
.tab-arrow svg path {
  fill: none;
  stroke: currentColor;
  stroke-width: 1.5;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.tab-arrow:hover {
  background: var(--bg-panel);
  color: var(--fg);
}
/* 新建子标签按钮：紧跟最后一个标签（浏览器式），与滚动箭头同高同底色 */
.tab-new {
  flex-shrink: 0;
  width: 26px;
  padding: 0;
  border: none;
  background: var(--bg-panel);
  color: var(--fg-muted);
  line-height: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 6px;
  cursor: default;
  user-select: none;
}
.tab-new svg {
  width: 12px;
  height: 12px;
  transition: transform 0.12s ease;
}
.tab-new:active svg {
  /* 点击时加号直接放大，松手回弹 */
  transform: scale(1.4);
}
.tab-new svg path {
  fill: none;
  stroke: currentColor;
  stroke-width: 1.5;
  stroke-linecap: round;
}
.tab-new:hover {
  /* 与普通标签的悬停色一致 */
  background: var(--tab-hover-bg, var(--hover));
  color: var(--fg);
}
.tab-new:active:not(:disabled) {
  /* 按下时与选中标签同色，形成"按进去"的反馈 */
  background: var(--bg-base);
  color: var(--fg);
}
.tab-new:disabled {
  color: var(--fg-subtle);
}
.tab-new:disabled:hover {
  background: var(--bg-panel);
  color: var(--fg-subtle);
}
/* 滚到边界：按钮保留占位但禁用，避免箭头消失后连点误触最右 tab 的 × 关闭 */
.tab-arrow:disabled {
  color: var(--fg-subtle);
}
.tab-arrow:disabled:hover {
  background: var(--bg-panel);
  color: var(--fg-subtle);
}
.pane-tabbar {
  display: flex;
  align-items: stretch;
  gap: 1px;
  /* 顶部不留内边距：子标签直接贴住卡片上沿；左侧默认不留白，首个子标签与容器左缘齐平 */
  padding: 0 6px 0 0;
  /* 不用 --tabbar-bg（标题栏色）：主区是一张与标题栏之间留 2px 间隙的圆角卡片，
     若标签栏也用标题栏色，间隙和标签栏会连成一片，卡片上沿就看不出来。
     取 --bg-panel 对应 VSCode 的「编辑器组标签栏底色」，与标题栏和编辑区都不同。 */
  background: var(--bg-panel);
  overflow-x: auto;
  /* tab 栏不显示滚动条：横向滚动由滚轮 onTabWheel / 左右箭头驱动，无需拖拽滚动条 */
}
/* 溢出出现左右箭头时，首个子标签与左侧箭头之间留出呼吸间距 */
.pane-tabbar.has-overflow {
  padding-left: 6px;
}
/* Chromium/WebView2：原生条压成 0 高，完全隐藏 */
.pane-tabbar::-webkit-scrollbar {
  height: 0;
}
.pane-tabbar::-webkit-scrollbar-track {
  background: transparent;
}
.pane-tabbar::-webkit-scrollbar-thumb {
  background: transparent;
  border-radius: 3px;
}
/* 隐藏滚动条两端的三角形箭头按钮（原生样式的主要违和来源） */
.pane-tabbar::-webkit-scrollbar-button {
  display: none;
  width: 0;
  height: 0;
}
.t-tab {
  position: relative;
  display: flex;
  align-items: center;
  gap: 6px;
  /* 子标签栏高度收窄：垂直内边距 5px → 3px，行高压到 1.3 */
  padding: 3px 7px 3px 9px;
  max-width: 180px;
  font-size: calc(var(--ui-font-size) - 1px);
  line-height: 1.3;
  color: var(--fg-muted);
  /* 未选中标签：介于标签栏与选中色之间的过渡色，与主标签栏共用同一组主题变量 */
  background: var(--tab-inactive-bg, var(--bg-elevated));
  border: 1px solid transparent;
  border-bottom: none;
  border-radius: 6px 6px 0 0;
  cursor: default;
  user-select: none;
  white-space: nowrap;
}
.t-tab:hover {
  /* 悬停再向选中色靠近一步，反馈比未选中态更亮 */
  background: var(--hover);
  background: var(--tab-hover-bg, var(--hover));
}
.t-tab.is-active {
  color: var(--fg);
  /* 与主窗体/终端背景同色（深色主题更暗、浅色主题更亮），未选中标签用过渡色 */
  background: var(--bg-base);
  border-color: transparent;
  border-radius: 8px 8px 0 0;
}
.t-tab.is-drop-target {
  outline: 2px solid var(--accent);
  outline-offset: -2px;
  background: var(--hover);
}
.t-title {
  overflow: hidden;
  text-overflow: ellipsis;
}
/* SSH 断开态 tab：标题降透明 + 红点标记，激活该 tab 即自动重连 */
.t-tab.is-dead .t-title {
  opacity: 0.55;
}
.t-dead-dot {
  flex-shrink: 0;
  width: 6px;
  height: 6px;
  margin-left: 2px;
  border-radius: 50%;
  background: var(--danger);
}
/* tab 标题前的 Nerd Fonts 图标（linux 企鹅 / windows / 终端 / 喇叭），需本机装有 Nerd Font */
.t-ico {
  flex-shrink: 0;
  font-family: var(--nerd-font);
  font-size: var(--ui-font-size);
  color: var(--accent);
  line-height: 1;
}
.t-rename {
  flex: 0 1 auto;
  min-width: 40px;
  width: auto;
  background: var(--bg-base);
  border: 1px solid var(--accent);
  border-radius: 4px;
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  padding: 1px 4px;
  outline: none;
}
.t-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  border-radius: 4px;
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
  color: var(--fg-dim);
  flex-shrink: 0;
}
.t-close:hover {
  background: var(--border-strong);
  color: var(--fg);
}

/* 显示区：TerminalCanvas 占满（自带背景与绘制），拖放指示覆盖其上 */
.pane-body {
  position: relative;
  flex: 1;
  display: flex; /* 让 .term-body 的 flex:1 生效，撑满可用高度（否则高度塌陷溢出被裁剪） */
  flex-direction: column;
  min-height: 0;
  padding: 4px 0 4px 4px; /* 右边 0：让终端 canvas + 自绘 scrollbar 贴到窗口右边缘 */
  overflow: hidden;
  background: var(--bg-base);
}
.canvas-empty {
  position: absolute;
  inset: 4px 0 4px 4px;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: calc(var(--ui-font-size) - 1px);
  color: var(--fg-subtle);
  pointer-events: none;
}

/* 放置指示：中心=整块高亮，四边=对应半区高亮（蓝色半透明 + 描边） */
.drop-indicator {
  position: absolute;
  pointer-events: none;
  background: var(--accent-soft);
  border: 2px solid var(--accent);
  border-radius: 6px;
  z-index: 3;
}
.drop-indicator.edge-center {
  inset: 4px 0 4px 4px;
}
.drop-indicator.edge-left {
  left: 4px;
  top: 4px;
  bottom: 4px;
  width: 50%;
}
.drop-indicator.edge-right {
  right: 0;
  top: 4px;
  bottom: 4px;
  width: 50%;
}
.drop-indicator.edge-top {
  top: 4px;
  left: 4px;
  right: 0;
  height: 50%;
}
.drop-indicator.edge-bottom {
  bottom: 4px;
  left: 4px;
  right: 0;
  height: 50%;
}
</style>

<!-- 右键菜单：Teleport 到 body，需非 scoped 样式 -->
<style>
.tab-ctx-menu {
  position: fixed;
  z-index: 9999;
  min-width: 120px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
}
.ctx-item {
  display: block;
  width: 100%;
  padding: 6px 12px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--fg);
  font-size: calc(var(--ui-font-size) - 1px);
  text-align: left;
  cursor: default;
}
.ctx-item:hover {
  background: var(--border-strong);
}
/* 群发视图 tab 无单会话，复制项禁用（置灰且不响应 hover） */
.ctx-item:disabled {
  color: var(--fg-dim);
  cursor: default;
}
.ctx-item:disabled:hover {
  background: transparent;
}
/* 菜单分组分隔线：重命名 / 标签颜色 / 复制关闭 / 拆分各成一组 */
.ctx-sep {
  height: 1px;
  margin: 4px 6px;
  background: var(--border);
}
/* 标签色板：5 列两行铺满 9 色，选中态用外圈而不是叠色，浅色块同样看得清 */
.ctx-label {
  padding: 2px 12px 5px;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
}
.tag-swatches {
  display: grid;
  /* 固定 6 列：5 个预设色 + 1 个自定义按钮，避免预设数量变化后按钮错位 */
  grid-template-columns: repeat(6, 20px);
  gap: 6px;
  padding: 2px 12px 8px;
}
.tag-swatch {
  width: 20px;
  height: 20px;
  padding: 0;
  border: 1px solid rgba(127, 127, 127, 0.45);
  border-radius: 5px;
  cursor: default;
}
.tag-swatch:hover {
  transform: scale(1.12);
}
.tag-swatch.sel {
  outline: 2px solid var(--fg);
  outline-offset: 2px;
}
/* 自定义颜色按钮：直接把 input[type=color] 伪装成色板按钮，
   appearance:none 去掉原生颜色条，保留浏览器原生点击→弹 picker 的行为。
   棋盘格底 + 中央 "+" 图标，明确传达"自定义/添加"语义 */
.tag-swatch.tag-swatch-custom {
  -webkit-appearance: none;
  appearance: none;
  background:
    conic-gradient(#888 25%, #fff 0 50%, #888 0 75%, #fff 0)
    0 0 / 6px 6px;
  cursor: pointer;
  position: relative;
}
/* 中央 "+" 图标：让自定义按钮一眼区别于预设色板 */
.tag-swatch.tag-swatch-custom::before {
  content: "";
  position: absolute;
  inset: 0;
  background:
    linear-gradient(var(--fg-muted), var(--fg-muted)) center / 10px 2px no-repeat,
    linear-gradient(var(--fg-muted), var(--fg-muted)) center / 2px 10px no-repeat;
}
.tag-swatch.tag-swatch-custom:hover::before {
  background:
    linear-gradient(var(--fg), var(--fg)) center / 10px 2px no-repeat,
    linear-gradient(var(--fg), var(--fg)) center / 2px 10px no-repeat;
}
/* 点击/选中态：和预设色板一致的 hover / sel 效果 */
.tag-swatch.tag-swatch-custom:hover {
  transform: scale(1.12);
}
.tag-swatch.tag-swatch-custom:focus {
  outline: 2px solid var(--fg);
  outline-offset: 2px;
}
/* color input 内部的原生颜色预览方块（Chromium）：我们用棋盘格 + "+" 表示自定义，
   这个内部 UI 直接隐藏 */
.tag-swatch.tag-swatch-custom::-webkit-color-swatch-wrapper {
  padding: 0;
}
.tag-swatch.tag-swatch-custom::-webkit-color-swatch {
  border: none;
  background: transparent;
}
</style>
