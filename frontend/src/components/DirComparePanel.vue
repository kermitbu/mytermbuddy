<!-- 组件职责：主区「文件穿梭」标签页内容——顶部子标签各自管理一对主机，
      每对主机左右两栏独立浏览目录，中间按钮列提供对比与穿梭/删除按钮，
      通过按钮或右键菜单复制/删除文件，并在底部展示同步进度。 -->
<script setup lang="ts">
/**
 * DirComparePanel —— 类 FreeCommander 的双栏文件穿梭与同步视图。
 *
 * - 顶部子标签：每个子标签管理一对主机，独立保存左右端点、路径、勾选、对比结果与进度；
 *   关掉最后一个子标签时连本面板的主标签一起关闭（与会话标签一致）。
 * - 左右端点下拉：本机 + 已管理 SSH 主机（SSH 主机显式构造 ssh 对象，不透传 Host；
 *   已打开但未纳入主机管理的会话不列出，选中主机统一走 sftp_prepare 按需建连）。
 * - 左右两栏完全独立：选择机器后自动列出根目录内容（Windows 本机展示「我的电脑」盘符列表，
 *   每个盘符即一条路径）；路径栏支持手工输入回车、上级按钮与目录行双击/右键「进入」，
 *   任一操作只刷新本侧列表与选择集，不触碰另一侧。
 * - 对比按钮固定在两栏中间按钮列顶部（与穿梭按钮同列同款圆角图标样式）；
 *   对比规则在设置中心「文件穿梭」分组配置，改规则后重新点击即生效。
 * - 文件行按 Nerd Font 图标区分目录/类型，与文件管理面板同一套图标与配色。
 * - 穿梭按钮 / 右键菜单：把选中文件复制到另一侧或删除。
 *
 * 性能：对比条目由 store 的 shallowReactive 子标签持有，组件只读不写深层字段；
 * 右键菜单 Teleport 到 body，全局 pointerdown 监听在 onUnmounted 对称移除。
 */
import { computed, nextTick, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import { useSessionStore } from "../stores/sessionStore";
import {
  useDirCompareStore,
  type CompareEndpoint,
  type DirCompareTab,
  type RemoteCandidate,
  type SideEntry,
  type SideName,
} from "../stores/dirCompareStore";
import { fileGlyph, fileGlyphColor, NERD, nf } from "../theme/nerdIcons";
import { t } from "../lib/i18n";
import { useTabBarScroll } from "../lib/tabBarScroll";

const session = useSessionStore();
const store = useDirCompareStore();
/** 当前激活子标签：模板内直接读写其状态，切换子标签即切换整组状态 */
const tab = computed<DirCompareTab>(() => store.activeTab);

/** 运行平台是否为 Windows：本机虚拟「我的电脑」盘符列表只在此成立 */
const IS_WINDOWS = /win/i.test(navigator.platform);

/** 候选：本机 + 已管理的 SSH 主机（已打开但未纳入主机管理的会话不列出） */
const endpoints = computed<CompareEndpoint[]>(() => {
  const out: CompareEndpoint[] = [
    { key: "local", kind: "local", label: t("dirCompare.local") },
  ];
  for (const host of session.allHosts) {
    if (host.hostType !== "ssh" || !host.address) continue;
    const candidate: RemoteCandidate = {
      key: `host:${host.id}`,
      kind: "host",
      label: host.name,
      hostId: host.id,
      connected: host.connected,
      ssh: {
        host: host.address.trim(),
        port: host.port || 22,
        user: (host.user || "").trim(),
        password: host.password || "",
        group: host.group ?? "",
        displayName: host.name,
        keyId: host.keyId,
        keyData: host.keyData,
        keyPassphrase: host.keyPassphrase,
        x11Forwarding: host.x11Forwarding,
        x11Display: host.x11Display,
        x11Cookie: host.x11Cookie,
      },
      credentialId: host.credentialId,
    };
    out.push({ key: candidate.key, kind: "remote", label: host.name, candidate });
  }
  return out;
});

/** key → 端点（下拉与 store action 共用同一份查找逻辑） */
const findEndpoint = (key: string): CompareEndpoint | undefined =>
  endpoints.value.find((e) => e.key === key);

const endpointOf = (side: SideName): CompareEndpoint | undefined =>
  findEndpoint(side === "left" ? tab.value.leftKey : tab.value.rightKey);

/** 路径占位：Windows 本机虚拟根提示「我的电脑」 */
const pathPlaceholder = (side: SideName): string => {
  const endpoint = endpointOf(side);
  const path = side === "left" ? tab.value.leftPath : tab.value.rightPath;
  if (endpoint?.kind === "local" && IS_WINDOWS && path === "") return t("dirCompare.thisPc");
  return t("dirCompare.pathPlaceholder");
};

/** 某侧是否已选择端点：未选时该侧输入/按钮禁用，列表区显示引导提示 */
const hasEndpoint = (side: SideName): boolean => !!endpointOf(side);

/** 同步进入开关：状态随子标签保存，切换子标签互不影响 */
const toggleSyncFollow = () => {
  tab.value.syncFollow = !tab.value.syncFollow;
};

/** 目标路径是否为 from 的直接子目录；是则返回子目录名，否则 null */
const directChildName = (from: string, target: string): string | null => {
  const base = from.replace(/\/+$/, "");
  const full = target.replace(/\/+$/, "");
  if (!full) return null;
  if (base) {
    if (!full.startsWith(`${base}/`)) return null;
    const rest = full.slice(base.length + 1);
    return rest && !rest.includes("/") ? rest : null;
  }
  // 根目录（POSIX "/"）：/name 视作直接子目录
  if (from === "/") {
    const rest = full.replace(/^\/+/, "");
    return rest && !rest.includes("/") ? rest : null;
  }
  return null;
};

/**
 * 单侧导航统一入口（双击进入 / 路径回车 / 右键「进入」）：
 * 先刷新本侧；若开启了同步进入且目标正是本侧当前目录的直接子目录，
 * 再让另一侧进入其当前目录下的同名子目录——另一侧没有同名目录就不做任何动作。
 * 只在「两侧当前所在目录的子目录」范围内匹配，不跨层猜测。
 */
const navigateSide = (side: SideName, endpoint: CompareEndpoint, target: string) => {
  const childName = directChildName(
    side === "left" ? tab.value.leftPath : tab.value.rightPath,
    target,
  );
  const otherSide: SideName = side === "left" ? "right" : "left";
  const otherEndpoint = endpointOf(otherSide);
  const follow =
    tab.value.syncFollow && childName && otherEndpoint
      ? entriesOf(otherSide).find((entry) => entry.isDir && entry.name === childName)
      : undefined;
  void store.browse(tab.value, side, endpoint, target);
  if (follow && otherEndpoint) {
    void store.browse(tab.value, otherSide, otherEndpoint, follow.path);
  }
};

/** 切换机器：清空本侧选择并自动列出根目录内容（只更新本侧） */
const onEndpointChange = (side: SideName, key: string) => {
  const endpoint = findEndpoint(key);
  if (!endpoint) return;
  clearSelectionOn(side);
  closeContextMenu();
  void store.selectEndpoint(tab.value, side, endpoint);
};

/** 输入路径回车：只刷新本侧目录（同步开启时另一侧跟随同名子目录） */
const openSidePath = (side: SideName) => {
  const endpoint = endpointOf(side);
  if (!endpoint) return;
  clearSelectionOn(side);
  closeContextMenu();
  navigateSide(side, endpoint, side === "left" ? tab.value.leftPath : tab.value.rightPath);
};

// ===== 每侧独立的选择集：左右同名条目互不影响（随子标签保存） =====
const selectionOf = (side: SideName): Set<string> =>
  side === "left" ? tab.value.selectedLeft : tab.value.selectedRight;
const hasSelection = (side: SideName): boolean => selectionOf(side).size > 0;
const isSelected = (side: SideName, rel: string) => selectionOf(side).has(rel);
const toggleSelect = (side: SideName, rel: string) =>
  store.toggleSelect(tab.value, side, rel);
const selectAllOn = (side: SideName) =>
  store.selectAll(tab.value, side, entriesOf(side));
const clearSelectionOn = (side: SideName) => store.clearSelection(tab.value, side);
const clearSelection = () => store.clearSelection(tab.value);

/** 某侧是否已全选：有条目且全部命中该侧选择集（全选后按钮要切换成取消） */
const isAllSelected = (side: SideName): boolean => {
  const entries = entriesOf(side);
  return entries.length > 0 && entries.every((entry) => selectionOf(side).has(entry.relPath));
};
/** 全选 / 取消全选切换：已全选则清空该侧选择，否则选中该侧当前列出的全部条目 */
const toggleSelectAll = (side: SideName) => {
  if (isAllSelected(side)) clearSelectionOn(side);
  else selectAllOn(side);
};

/** 显示隐藏文件开关：只刷新本侧当前目录（不触发同步跟随），并清空该侧旧选择 */
const toggleShowHidden = (side: SideName) => {
  const endpoint = endpointOf(side);
  if (!endpoint) return;
  const next = side === "left" ? !tab.value.showHiddenLeft : !tab.value.showHiddenRight;
  store.setShowHidden(tab.value, side, next);
  clearSelectionOn(side);
  closeContextMenu();
  void store.browse(
    tab.value,
    side,
    endpoint,
    side === "left" ? tab.value.leftPath : tab.value.rightPath,
  );
};

/** 每栏显示各自条目（浏览模式为当前目录子项，对比模式为各侧存在的配对条目） */
const entriesOf = (side: SideName): SideEntry[] =>
  side === "left" ? tab.value.leftEntries : tab.value.rightEntries;
const loadingOf = (side: SideName): boolean =>
  side === "left" ? tab.value.leftLoading : tab.value.rightLoading;

// ===== 栏头按钮可用性 =====
// 未选主机（或正在列目录）时这些按钮点了也不会有结果，统一置灰；
// 只有「显示隐藏」不依赖条目数——否则「目录里只有隐藏项、列表为空」时按钮被禁用，
// 用户永远没机会打开开关。

/** 上级：需已选主机，且当前路径确实有更上层（根 `/` 与盘符列表没有） */
const canGoUp = (side: SideName): boolean => {
  const endpoint = endpointOf(side);
  if (!endpoint) return false;
  const current = side === "left" ? tab.value.leftPath : tab.value.rightPath;
  return !!current && parentPath(current, endpoint) !== current;
};

/** 全选：需要已连接、不在加载中，且本侧确实有可勾选的条目 */
const canSelectAll = (side: SideName): boolean =>
  hasEndpoint(side) && !loadingOf(side) && entriesOf(side).length > 0;

/** 显示隐藏：只要求已连接且不在加载中，允许在空目录里切换 */
const canToggleHidden = (side: SideName): boolean => hasEndpoint(side) && !loadingOf(side);

// ===== 列表虚拟滚动 =====
// 递归对比单侧最多收集 MAX_ENTRIES 条，一次性塞进 DOM 会让窗口长时间无响应；
// 这里只渲染可视区 ± 若干行，其余用占位高度撑开滚动条。
/** 行高（px）：必须与 .dc-row 的固定高度一致 */
const ROW_H = 22;
/** 可视区上下各多渲染几行，快速滚动时不露白 */
const OVERSCAN = 8;
const leftListEl = ref<HTMLElement | null>(null);
const rightListEl = ref<HTMLElement | null>(null);
const listViewport = reactive({
  left: { top: 0, height: 0 },
  right: { top: 0, height: 0 },
});

/** 读取某侧滚动位置与可视高度（滚动、尺寸变化时调用） */
const measureList = (side: SideName) => {
  const el = side === "left" ? leftListEl.value : rightListEl.value;
  if (!el) return;
  listViewport[side].top = el.scrollTop;
  listViewport[side].height = el.clientHeight;
};

/** 某侧当前应渲染的下标区间（含 overscan） */
const visibleRange = (side: SideName): { start: number; end: number } => {
  const total = entriesOf(side).length;
  const vp = listViewport[side];
  // 首次挂载还没量到高度时按 600px 估算，避免先渲染一片空白
  const height = vp.height || 600;
  return {
    start: Math.max(0, Math.floor(vp.top / ROW_H) - OVERSCAN),
    end: Math.min(total, Math.ceil((vp.top + height) / ROW_H) + OVERSCAN),
  };
};

/** 某侧当前应渲染的条目（只有可视区内的行进入 DOM） */
const visibleEntries = (side: SideName): SideEntry[] => {
  const { start, end } = visibleRange(side);
  return entriesOf(side).slice(start, end);
};

/** 人类可读的文件大小 */
const formatSize = (bytes: number): string => {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
};

/** 目录行进入该目录：使用条目完整路径；同步开启时另一侧跟随同名子目录 */
const enterDir = (side: SideName, entry: SideEntry) => {
  if (!entry.isDir) return;
  const endpoint = endpointOf(side);
  if (!endpoint) return;
  clearSelectionOn(side);
  closeContextMenu();
  navigateSide(side, endpoint, entry.path);
};

/** 计算上一级路径：Windows 盘符根（C:/）的上一级是虚拟「我的电脑」空路径 */
const parentPath = (path: string, endpoint: CompareEndpoint): string => {
  if (!path) return path;
  if (endpoint.kind === "local" && IS_WINDOWS && /^[A-Za-z]:\/?$/.test(path)) return "";
  if (path === "/") return "/";
  const trimmed = path.replace(/\/+$/, "");
  const idx = trimmed.lastIndexOf("/");
  if (idx < 0) return "";
  if (idx === 0) return "/";
  const parent = trimmed.slice(0, idx);
  return /^[A-Za-z]:$/.test(parent) ? `${parent}/` : parent;
};

/** 返回上级目录：只刷新本侧 */
const goUp = (side: SideName) => {
  const endpoint = endpointOf(side);
  if (!endpoint) return;
  const current = side === "left" ? tab.value.leftPath : tab.value.rightPath;
  clearSelectionOn(side);
  closeContextMenu();
  void store.browse(tab.value, side, endpoint, parentPath(current, endpoint));
};

/** 把选中文件从 from 侧复制到 to 侧（选择集按侧独立） */
const copyTo = (from: SideName, to: SideName) => {
  const source = endpointOf(from);
  const target = endpointOf(to);
  if (!source || !target) return;
  const paths = [...selectionOf(from)];
  closeContextMenu();
  void store.shuttle(tab.value, source, from, target, paths);
};

/** 删除本侧选中文件（先二次确认）；右键菜单按点击侧调用 */
const deleteOn = (side: SideName) => {
  const endpoint = endpointOf(side);
  if (!endpoint) return;
  closeContextMenu();
  const paths = [...selectionOf(side)];
  if (!window.confirm(t("dirCompare.confirmDelete", { count: paths.length }))) return;
  void store.remove(tab.value, endpoint, side, paths).then((ok) => {
    if (ok) clearSelectionOn(side);
  });
};

/** 取消复制：二次确认后通知后端；已写入的文件保留，不回滚 */
const cancelCopy = () => {
  if (!tab.value.transferring) return;
  if (!window.confirm(t("dirCompare.confirmCancelCopy"))) return;
  void store.cancelTransfer(tab.value);
};

/**
 * 中间删除按钮：删除左右两侧所有已勾选条目。
 * 选择集按侧独立，但删除动作不区分左右——一次确认后两侧并行执行，
 * 避免出现「只有左侧选中才能删」的错觉。
 */
const deleteSelected = () => {
  closeContextMenu();
  const left = endpointOf("left");
  const right = endpointOf("right");
  const leftPaths = [...selectionOf("left")];
  const rightPaths = [...selectionOf("right")];
  const total = leftPaths.length + rightPaths.length;
  if (!total) return;
  if (!window.confirm(t("dirCompare.confirmDelete", { count: total }))) return;
  const jobs: Promise<void>[] = [];
  if (left && leftPaths.length) {
    jobs.push(
      store.remove(tab.value, left, "left", leftPaths).then((ok) => {
        if (ok) clearSelectionOn("left");
      }),
    );
  }
  if (right && rightPaths.length) {
    jobs.push(
      store.remove(tab.value, right, "right", rightPaths).then((ok) => {
        if (ok) clearSelectionOn("right");
      }),
    );
  }
  void Promise.all(jobs);
};

// ===== 子标签操作 =====

/** 子标签标题：左右主机名，未选择时显示占位文案 */
const tabTitle = (item: DirCompareTab): string => {
  const left = findEndpoint(item.leftKey)?.label ?? t("dirCompare.tabUnselected");
  const right = findEndpoint(item.rightKey)?.label ?? t("dirCompare.tabUnselected");
  return `${left} ⇄ ${right}`;
};
const addTab = () => {
  closeContextMenu();
  store.addTab();
};
/** 关掉最后一个子标签时通知 PaneView 关闭本面板所在的主标签（与会话标签关闭语义一致） */
const emit = defineEmits<{ (e: "close-panel"): void }>();
const closeTab = (id: string) => {
  closeContextMenu();
  if (store.closeTab(id)) emit("close-panel");
};

// 子标签栏横向滚动：与会话子标签栏共用 useTabBarScroll，溢出箭头与滚轮横滚行为一致
const {
  tabbarEl: dirTabbarEl,
  hasOverflow: hasTabOverflow,
  canScrollLeft,
  canScrollRight,
  updateScrollHints: updateTabScrollHints,
  scrollTabs,
  onWheel: onTabWheel,
} = useTabBarScroll({
  // 子标签标题由左右端点名拼成，端点变化同样会改变标签宽度
  contentKey: () =>
    store.tabs.map((item) => `${item.id}:${item.leftKey}:${item.rightKey}`).join("|"),
  // 新开 / 切换的子标签若在视口外，自动滚入可视区
  activeKey: () => store.activeTabId,
});

// ===== 右键菜单（全局挂载，避免被面板裁剪） =====
const ctx = ref<{
  x: number;
  y: number;
  rel: string;
  side: SideName;
  isDir: boolean;
} | null>(null);
const menuEl = ref<HTMLElement | null>(null);

const openContextMenu = (e: MouseEvent, entry: SideEntry, side: SideName) => {
  e.preventDefault();
  if (!isSelected(side, entry.relPath)) toggleSelect(side, entry.relPath);
  ctx.value = { x: e.clientX, y: e.clientY, rel: entry.relPath, side, isDir: entry.isDir };
};
const closeContextMenu = () => {
  ctx.value = null;
};

/** 右键菜单「进入」：仅目录条目出现，行为与双击一致（切到该目录后只刷新本侧） */
const enterFromMenu = () => {
  const menu = ctx.value;
  if (!menu) return;
  const entry = entriesOf(menu.side).find((e) => e.relPath === menu.rel);
  if (!entry || !entry.isDir) return;
  closeContextMenu();
  enterDir(menu.side, entry);
};
const onGlobalPointerDown = (e: PointerEvent) => {
  if (menuEl.value && e.target instanceof Node && menuEl.value.contains(e.target)) return;
  closeContextMenu();
};
const onGlobalKeyDown = (e: KeyboardEvent) => {
  if (e.key === "Escape") closeContextMenu();
};

/** 切换子标签时收起右键菜单，避免菜单继续操作上一个子标签的条目 */
watch(
  () => store.activeTabId,
  () => {
    closeContextMenu();
    // 子标签切换后两栏内容整体替换，滚动位置回到顶部再重算可视区
    if (leftListEl.value) leftListEl.value.scrollTop = 0;
    if (rightListEl.value) rightListEl.value.scrollTop = 0;
    nextTick(() => {
      measureList("left");
      measureList("right");
    });
  },
);

// 条目数量变化（浏览换目录 / 对比完成）后重算可视区，必要时让浏览器收起越界的 scrollTop
watch(
  () => [tab.value.leftEntries.length, tab.value.rightEntries.length],
  () =>
    nextTick(() => {
      measureList("left");
      measureList("right");
    }),
);

/** 列表尺寸观察器：分屏拖动 / 窗口缩放后重算可视区行数 */
let listResizeObserver: ResizeObserver | null = null;

onMounted(() => {
  window.addEventListener("pointerdown", onGlobalPointerDown, true);
  window.addEventListener("keydown", onGlobalKeyDown);
  measureList("left");
  measureList("right");
  listResizeObserver = new ResizeObserver(() => {
    measureList("left");
    measureList("right");
  });
  if (leftListEl.value) listResizeObserver.observe(leftListEl.value);
  if (rightListEl.value) listResizeObserver.observe(rightListEl.value);
});
onUnmounted(() => {
  window.removeEventListener("pointerdown", onGlobalPointerDown, true);
  window.removeEventListener("keydown", onGlobalKeyDown);
  listResizeObserver?.disconnect();
  listResizeObserver = null;
  void store.disposeAll();
});

/**
 * 总体进度：已完成条目 / 已发现条目。
 * 边展开边传时分母会随展开增长（百分比可能短暂回落），但反映的是整批任务的真实完成率；
 * 全部结束后固定 100%，取消/失败保留实际比例，避免把「已中止」画成满格。
 */
const progressPercent = (): number => {
  const p = tab.value.progress;
  if (!p) return 0;
  if (p.phase === "done") return 100;
  if (p.totalFiles <= 0) return 0;
  const done = p.files + p.links;
  return Math.min(100, Math.round((done / p.totalFiles) * 100));
};

/**
 * 底栏左侧文案：传输中显示当前文件路径；结束后按结果给「复制完成 / 已取消 / 已中止」。
 * 之前无条件用 `path || 复制完成`，失败时也会显示「复制完成」，与实际状态矛盾。
 */
const progressLabel = (): string => {
  const p = tab.value.progress;
  if (!p) return "";
  if (p.path) return p.path;
  switch (p.phase) {
    case "done":
      return t("dirCompare.done");
    case "cancelled":
      return t("dirCompare.cancelled");
    case "error":
      return t("dirCompare.stopped");
    default:
      return t("dirCompare.copying");
  }
};

/** 已用时长：`mm:ss`，超过 1 小时补 `h:` */
const formatDuration = (ms: number): string => {
  const total = Math.max(0, Math.round(ms / 1000));
  const pad = (v: number) => String(v).padStart(2, "0");
  const hours = Math.floor(total / 3600);
  const clock = `${pad(Math.floor((total % 3600) / 60))}:${pad(total % 60)}`;
  return hours > 0 ? `${hours}:${clock}` : clock;
};

/** 平均速度：按「累计已写字节 / 已用时长」折算，保留一位小数便于看小文件批量场景 */
const formatSpeed = (bytes: number, ms: number): string => {
  if (bytes <= 0 || ms <= 0) return "0 B/s";
  const units = ["B/s", "KB/s", "MB/s", "GB/s"];
  let value = bytes / (ms / 1000);
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
};

/**
 * 底部统计行：传输中给「已完成 x/总数 · 进行中 n · 已用 · 速度」，
 * 完成后给「条目数 · 总耗时 · 平均速度」。总数未知（仍在展开目录）时省略分母。
 */
const progressStat = (): string => {
  const p = tab.value.progress;
  if (!p) return "";
  const done = p.files + p.links;
  const time = formatDuration(p.elapsedMs);
  const speed = formatSpeed(p.moved, p.elapsedMs);
  if (p.phase === "done") return t("dirCompare.doneStat", { count: done, time, speed });
  return p.totalFiles > 0
    ? t("dirCompare.progressStat", {
        done,
        total: p.totalFiles,
        active: p.active,
        time,
        speed,
      })
    : t("dirCompare.progressStatNoTotal", { done, active: p.active, time, speed });
};
</script>

<template>
  <div class="dir-compare">
    <!-- 子标签条：与会话子标签完全同款（共用 tab-bar-shared.css 与 useTabBarScroll），
         每个子标签管理一对主机；溢出时同样出现左右滚动箭头 -->
    <div class="tabbar-wrap">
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
        ref="dirTabbarEl"
        class="pane-tabbar"
        :class="{ 'has-overflow': hasTabOverflow }"
        @scroll="updateTabScrollHints"
        @wheel="onTabWheel"
        @dblclick.self="addTab"
      >
        <div
          v-for="item in store.tabs"
          :key="item.id"
          class="t-tab"
          :class="{ 'is-active': item.id === store.activeTabId }"
          :title="tabTitle(item)"
          @click="store.setActiveTab(item.id)"
        >
          <span class="t-ico">⇄</span>
          <span class="t-title">{{ tabTitle(item) }}</span>
          <span
            class="t-close"
            :title="t('dirCompare.closeTab')"
            :aria-label="t('dirCompare.closeTab')"
            @click.stop="closeTab(item.id)"
          >×</span>
        </div>
        <button
          type="button"
          class="tab-new"
          :title="t('dirCompare.addTab')"
          :aria-label="t('dirCompare.addTab')"
          @click="addTab"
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

    <div class="dc-body">
    <div class="dc-panes">
      <!-- 左栏 -->
      <section class="dc-pane">
        <header class="dc-pane-head">
          <select
            class="dc-select"
            :class="{ 'is-placeholder': !tab.leftKey }"
            :value="tab.leftKey"
            @change="onEndpointChange('left', ($event.target as HTMLSelectElement).value)"
          >
            <option value="" disabled>{{ t("dirCompare.selectHost") }}</option>
            <option v-for="ep in endpoints" :key="ep.key" :value="ep.key">{{ ep.label }}</option>
          </select>
          <input
            v-model="tab.leftPath"
            class="dc-input"
            type="text"
            :placeholder="pathPlaceholder('left')"
            spellcheck="false"
            @keyup.enter="openSidePath('left')"
          />
          <button
            type="button"
            class="dc-icon-btn sm"
            :disabled="!canGoUp('left')"
            :title="t('dirCompare.up')"
            :aria-label="t('dirCompare.up')"
            @click="goUp('left')"
          >
            {{ nf(NERD.arrowUp) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn sm"
            :disabled="!canSelectAll('left')"
            :title="isAllSelected('left') ? t('dirCompare.clear') : t('dirCompare.selectAll')"
            :aria-label="isAllSelected('left') ? t('dirCompare.clear') : t('dirCompare.selectAll')"
            @click="toggleSelectAll('left')"
          >
            {{ nf(isAllSelected('left') ? NERD.square : NERD.checkSquare) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn sm"
            :class="{ 'is-on': tab.showHiddenLeft }"
            :disabled="!canToggleHidden('left')"
            :title="t('dirCompare.showHidden')"
            :aria-label="t('dirCompare.showHidden')"
            :aria-pressed="tab.showHiddenLeft"
            @click="toggleShowHidden('left')"
          >
            {{ nf(tab.showHiddenLeft ? NERD.eye : NERD.eyeSlash) }}
          </button>
        </header>
        <div ref="leftListEl" class="dc-list" @scroll="measureList('left')">
          <div v-if="loadingOf('left')" class="dc-empty">
            {{ t("dirCompare.loading") }}
          </div>
          <div v-else-if="!entriesOf('left').length" class="dc-empty">
            {{ t("dirCompare.empty") }}
          </div>
          <div
            v-else
            class="dc-vspacer"
            :style="{ height: entriesOf('left').length * ROW_H + 'px' }"
          >
            <div
              class="dc-vrows"
              :style="{ transform: `translateY(${visibleRange('left').start * ROW_H}px)` }"
            >
              <div
                v-for="entry in visibleEntries('left')"
                :key="entry.relPath"
                class="dc-row"
                :class="{ selected: isSelected('left', entry.relPath) }"
                :title="entry.path || entry.relPath"
                @click="toggleSelect('left', entry.relPath)"
                @dblclick="enterDir('left', entry)"
                @contextmenu="openContextMenu($event, entry, 'left')"
              >
                <input
                  type="checkbox"
                  class="dc-check"
                  :checked="isSelected('left', entry.relPath)"
                  @click.stop
                  @change="toggleSelect('left', entry.relPath)"
                />
                <span
                  class="dc-ico"
                  :style="{ color: fileGlyphColor(entry.name, entry.isDir, entry.isSymlink) }"
                >{{ fileGlyph(entry.name, entry.isDir, entry.isSymlink) }}</span>
                <span class="dc-name">{{ entry.name }}</span>
                <span class="dc-size">{{ entry.isDir ? "" : formatSize(entry.size) }}</span>
              </div>
            </div>
          </div>
        </div>
      </section>

      <!-- 中间：对比与穿梭按钮列（整体垂直居中） -->
      <div class="dc-center">
        <div class="dc-shuttle">
          <!-- 同步进入：开启后一侧进入子目录，另一侧跟随同名子目录（选中态用强调色） -->
          <button
            type="button"
            class="dc-icon-btn"
            :class="{ 'is-on': tab.syncFollow }"
            :aria-pressed="tab.syncFollow"
            :title="t('dirCompare.syncFollow')"
            :aria-label="t('dirCompare.syncFollow')"
            @click="toggleSyncFollow"
          >
            {{ nf(NERD.link) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn"
            :disabled="tab.transferring || !hasSelection('right')"
            :title="t('dirCompare.copyToLeft')"
            :aria-label="t('dirCompare.copyToLeft')"
            @click="copyTo('right', 'left')"
          >
            {{ nf(NERD.anglesLeft) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn"
            :disabled="tab.transferring || !hasSelection('left')"
            :title="t('dirCompare.copyToRight')"
            :aria-label="t('dirCompare.copyToRight')"
            @click="copyTo('left', 'right')"
          >
            {{ nf(NERD.anglesRight) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn danger"
            :disabled="tab.transferring || (!hasSelection('left') && !hasSelection('right'))"
            :title="t('dirCompare.deleteSelected')"
            :aria-label="t('dirCompare.deleteSelected')"
            @click="deleteSelected"
          >
            {{ nf(NERD.trash) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn"
            :disabled="tab.transferring"
            :title="t('dirCompare.clear')"
            :aria-label="t('dirCompare.clear')"
            @click="clearSelection"
          >
            {{ nf(NERD.eraser) }}
          </button>
        </div>
      </div>

      <!-- 右栏 -->
      <section class="dc-pane">
        <header class="dc-pane-head">
          <select
            class="dc-select"
            :class="{ 'is-placeholder': !tab.rightKey }"
            :value="tab.rightKey"
            @change="onEndpointChange('right', ($event.target as HTMLSelectElement).value)"
          >
            <option value="" disabled>{{ t("dirCompare.selectHost") }}</option>
            <option v-for="ep in endpoints" :key="ep.key" :value="ep.key">{{ ep.label }}</option>
          </select>
          <input
            v-model="tab.rightPath"
            class="dc-input"
            type="text"
            :placeholder="pathPlaceholder('right')"
            spellcheck="false"
            @keyup.enter="openSidePath('right')"
          />
          <button
            type="button"
            class="dc-icon-btn sm"
            :disabled="!canGoUp('right')"
            :title="t('dirCompare.up')"
            :aria-label="t('dirCompare.up')"
            @click="goUp('right')"
          >
            {{ nf(NERD.arrowUp) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn sm"
            :disabled="!canSelectAll('right')"
            :title="isAllSelected('right') ? t('dirCompare.clear') : t('dirCompare.selectAll')"
            :aria-label="isAllSelected('right') ? t('dirCompare.clear') : t('dirCompare.selectAll')"
            @click="toggleSelectAll('right')"
          >
            {{ nf(isAllSelected('right') ? NERD.square : NERD.checkSquare) }}
          </button>
          <button
            type="button"
            class="dc-icon-btn sm"
            :class="{ 'is-on': tab.showHiddenRight }"
            :disabled="!canToggleHidden('right')"
            :title="t('dirCompare.showHidden')"
            :aria-label="t('dirCompare.showHidden')"
            :aria-pressed="tab.showHiddenRight"
            @click="toggleShowHidden('right')"
          >
            {{ nf(tab.showHiddenRight ? NERD.eye : NERD.eyeSlash) }}
          </button>
        </header>
        <div ref="rightListEl" class="dc-list" @scroll="measureList('right')">
          <div v-if="loadingOf('right')" class="dc-empty">
            {{ t("dirCompare.loading") }}
          </div>
          <div v-else-if="!entriesOf('right').length" class="dc-empty">
            {{ t("dirCompare.empty") }}
          </div>
          <div
            v-else
            class="dc-vspacer"
            :style="{ height: entriesOf('right').length * ROW_H + 'px' }"
          >
            <div
              class="dc-vrows"
              :style="{ transform: `translateY(${visibleRange('right').start * ROW_H}px)` }"
            >
              <div
                v-for="entry in visibleEntries('right')"
                :key="entry.relPath"
                class="dc-row"
                :class="{ selected: isSelected('right', entry.relPath) }"
                :title="entry.path || entry.relPath"
                @click="toggleSelect('right', entry.relPath)"
                @dblclick="enterDir('right', entry)"
                @contextmenu="openContextMenu($event, entry, 'right')"
              >
                <input
                  type="checkbox"
                  class="dc-check"
                  :checked="isSelected('right', entry.relPath)"
                  @click.stop
                  @change="toggleSelect('right', entry.relPath)"
                />
                <span
                  class="dc-ico"
                  :style="{ color: fileGlyphColor(entry.name, entry.isDir, entry.isSymlink) }"
                >{{ fileGlyph(entry.name, entry.isDir, entry.isSymlink) }}</span>
                <span class="dc-name">{{ entry.name }}</span>
                <span class="dc-size">{{ entry.isDir ? "" : formatSize(entry.size) }}</span>
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>

    <!-- 同名文件冲突：只处理当前子标签发起的任务，这里就地确认 -->
    <div v-if="tab.pendingConflict" class="dc-conflict">
      <span class="dc-conflict-path">
        {{ t("dirCompare.conflict", { path: tab.pendingConflict.path }) }}
      </span>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict(tab, 'overwrite')">
        {{ t("dirCompare.overwrite") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict(tab, 'skip')">
        {{ t("dirCompare.skip") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict(tab, 'overwrite_all')">
        {{ t("dirCompare.overwriteAll") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict(tab, 'skip_all')">
        {{ t("dirCompare.skipAll") }}
      </button>
      <button type="button" class="dc-btn tiny" @click="store.resolveConflict(tab, 'cancel')">
        {{ t("dirCompare.cancelDecision") }}
      </button>
    </div>

    <!-- 底部进度区：第一行总体进度条，第二行「正在复制 + 实时统计」 -->
    <footer class="dc-bottom">
      <template v-if="tab.progress">
        <div class="dc-progress-line">
          <div class="dc-bar">
            <span :style="{ width: `${progressPercent()}%` }" />
          </div>
          <span class="dc-progress-pct">{{ progressPercent() }}%</span>
          <!-- 取消复制：只在传输进行中出现，二次确认后才通知后端 -->
          <button
            v-if="tab.transferring"
            type="button"
            class="dc-btn tiny"
            @click="cancelCopy"
          >
            {{ t("dirCompare.cancelCopy") }}
          </button>
        </div>
        <div class="dc-progress-line">
          <span class="dc-progress-path" :title="tab.progress.path">{{ progressLabel() }}</span>
          <span class="dc-progress-count">{{ progressStat() }}</span>
        </div>
      </template>
      <span v-else class="dc-hint">
        {{ t("dirCompare.hint") }}
        <!-- 中转说明单独一行：这是本面板的核心能力，混在操作提示里容易被忽略 -->
        <span class="dc-hint-relay">
          <span class="dc-relay-glyph">{{ nf(NERD.exchange) }}</span>
          {{ t("dirCompare.hintRelay") }}
        </span>
      </span>
    </footer>
    <div v-if="tab.notice" class="dc-notice">{{ tab.notice }}</div>
    </div>

    <!-- 右键菜单全局挂载 -->
    <Teleport to="body">
      <div
        v-if="ctx"
        ref="menuEl"
        class="dc-ctx-menu"
        :style="{ left: `${ctx.x}px`, top: `${ctx.y}px` }"
        @pointerdown.stop
        @contextmenu.prevent
      >
        <button
          v-if="ctx.isDir"
          type="button"
          class="dc-ctx-item"
          @click="enterFromMenu"
        >
          {{ t("dirCompare.enter") }}
        </button>
        <button
          type="button"
          class="dc-ctx-item"
          @click="copyTo(ctx.side, ctx.side === 'left' ? 'right' : 'left')"
        >
          {{ ctx.side === 'left' ? t("dirCompare.copyToRight") : t("dirCompare.copyToLeft") }}
        </button>
        <button type="button" class="dc-ctx-item danger" @click="deleteOn(ctx.side)">
          {{ t("dirCompare.deleteOnSide") }}
        </button>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.dir-compare {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  font-size: var(--ui-font-size);
  color: var(--fg);
}
/* 标签条贴住内容区上沿（与会话子标签一致），其余内容统一由内层留白 */
.dc-body {
  display: flex;
  flex: 1;
  flex-direction: column;
  min-height: 0;
  gap: 8px;
  padding: 10px 12px;
}

/* 底栏两行：第一行总体进度条 + 百分比，第二行「正在复制 + 实时统计」 */
.dc-bottom {
  display: flex;
  flex-direction: column;
  gap: 4px;
  flex-shrink: 0;
}
.dc-progress-line {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.dc-label,
.dc-hint {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
/* 「经本机中转」说明：独占一行并弱化，与上方操作提示区分开 */
.dc-hint-relay {
  display: block;
  margin-top: 2px;
  color: var(--fg-muted);
}
/* 仅图标用 Nerd 字体，避免整行（含中文）跟着换字体 */
.dc-relay-glyph {
  font-family: var(--nerd-font);
  margin-right: 4px;
}
/* 端点选择与路径输入：与文件管理顶部路径输入同款——透明底、仅下边框、聚焦加粗为强调色 */
.dc-select,
.dc-input {
  height: 26px;
  padding: 2px 2px 3px;
  background: transparent;
  border: none;
  border-bottom: 1px solid var(--border);
  border-radius: 0;
  color: var(--fg);
  font-family: inherit;
  font-size: calc(var(--ui-font-size) - 1px);
  outline: none;
  user-select: text;
  transition: border-color 0.15s ease, border-width 0.15s ease;
}
.dc-select {
  /* 原生下拉箭头需要右侧留白 */
  padding-right: 18px;
}
.dc-select:focus,
.dc-input:focus {
  border-bottom: 2px solid var(--accent);
  padding-bottom: 2px; /* 补偿加粗 1px，避免聚焦时文字上跳 */
}
.dc-input {
  flex: 1;
  min-width: 80px;
}
.dc-input::placeholder {
  color: var(--fg-dim);
  opacity: 0.7;
}
.dc-btn {
  background: var(--bg-elevated);
  color: var(--fg);
  border: 1px solid var(--border-strong);
  border-radius: 5px;
  padding: 5px 10px;
  cursor: pointer;
  font-size: calc(var(--ui-font-size) - 1px);
}
.dc-btn:hover:not(:disabled) {
  border-color: var(--accent);
}
.dc-btn.tiny {
  padding: 4px 7px;
}
.dc-btn:disabled,
.dc-icon-btn:disabled {
  opacity: 0.45;
  cursor: default;
}

/* 左右两栏 + 中间对比/穿梭：各栏独立 contain，避免一栏列表刷新引起全局重排 */
.dc-panes {
  display: flex;
  flex: 1;
  min-height: 0;
  gap: 8px;
  contain: layout;
}
.dc-pane {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  border: 1px solid var(--border-strong);
  border-radius: 6px;
  background: var(--bg-elevated);
  contain: paint;
}
.dc-pane-head {
  display: flex;
  gap: 5px;
  padding: 6px;
  border-bottom: 1px solid var(--border-strong);
  flex-shrink: 0;
}
.dc-list {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding: 2px 0;
}
/* 虚拟滚动：外层按条目数撑出完整高度产生真实滚动条，内层只放当前可视行 */
.dc-vspacer {
  position: relative;
}
.dc-vrows {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
}
.dc-row {
  display: flex;
  align-items: center;
  gap: 6px;
  /* 固定行高：虚拟滚动按 ROW_H=22px 换算可视区间，这里必须与之一致 */
  box-sizing: border-box;
  height: 22px;
  padding: 0 8px;
  cursor: default;
  user-select: none;
  border-left: 2px solid transparent;
}
.dc-row:hover {
  background: var(--border-strong);
}
.dc-row.selected {
  background: color-mix(in srgb, var(--accent) 18%, transparent);
}
.dc-check {
  flex-shrink: 0;
}
/* 未选端点时下拉显示占位项：文字弱化，避免看起来像已选好「本机」 */
.dc-select.is-placeholder {
  color: var(--fg-muted);
}
/* 文件/目录图标：与文件管理面板同一套 Nerd Font 字形，颜色由行内 fileGlyphColor 决定 */
.dc-ico {
  width: 16px;
  flex-shrink: 0;
  text-align: center;
  font-family: var(--nerd-font);
  font-size: calc(var(--ui-font-size) + 1px);
  line-height: 1;
}
.dc-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dc-size {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  flex-shrink: 0;
}
.dc-empty {
  padding: 16px;
  text-align: center;
  color: var(--fg-dim);
}

.dc-center {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  flex-shrink: 0;
}
.dc-shuttle {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: auto;
  margin-bottom: auto;
}
/* 图标按钮：沿用活动栏 dock 图标的观感——Nerd Font 字形、无边框无底色块，
   hover 提亮到正文前景色并轻微放大（与 ActivityBar 图标一致） */
.dc-icon-btn {
  width: 34px;
  height: 34px;
  border: none;
  background: transparent;
  color: var(--fg-dim);
  font-family: var(--nerd-font);
  font-size: 20px;
  line-height: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: default;
  transition: color 0.15s ease, transform 0.15s ease;
}
.dc-icon-btn:hover:not(:disabled) {
  color: var(--fg);
  transform: scale(1.12);
}
.dc-icon-btn.danger:hover:not(:disabled) {
  color: #f7768e;
}
/* 开关型按钮的选中态：与活动栏一致用强调色，不额外加底色块 */
.dc-icon-btn.is-on {
  color: var(--accent);
}
.dc-icon-btn.is-on:hover:not(:disabled) {
  color: var(--accent);
}
/* 栏头工具按钮（上级 / 全选）：同一套图标风格，尺寸压到与 26px 路径输入同高 */
.dc-icon-btn.sm {
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  font-size: 15px;
}

.dc-conflict {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
  padding: 6px;
  border: 1px solid #e0af68;
  border-radius: 6px;
}
.dc-conflict-path {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.dc-bottom {
  border-top: 1px solid var(--border-strong);
  padding-top: 6px;
}
/* 第二行的文件路径：占满左侧剩余宽度，长路径单行省略（完整路径放 title） */
.dc-progress-path {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
.dc-progress-count,
.dc-progress-pct {
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 2px);
  flex-shrink: 0;
}
.dc-bar {
  flex: 1;
  height: 8px;
  border-radius: 4px;
  background: var(--border-strong);
  overflow: hidden;
}
.dc-bar span {
  display: block;
  height: 100%;
  background: var(--accent);
  transition: width 0.1s linear;
}
.dc-notice {
  flex-shrink: 0;
  color: var(--fg-dim);
  font-size: calc(var(--ui-font-size) - 1px);
}
</style>

<!-- 右键菜单 Teleport 到 body，需非 scoped 样式 -->
<style>
.dc-ctx-menu {
  position: fixed;
  z-index: 9999;
  min-width: 150px;
  padding: 4px;
  background: var(--bg-elevated);
  border: 1px solid var(--border-strong);
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5);
}
.dc-ctx-item {
  display: block;
  width: 100%;
  padding: 6px 10px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--fg);
  text-align: left;
  cursor: default;
  font-size: calc(var(--ui-font-size) - 1px);
}
.dc-ctx-item:hover {
  background: var(--border-strong);
}
.dc-ctx-item.danger:hover {
  color: #f7768e;
}
</style>
