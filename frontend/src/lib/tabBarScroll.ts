/**
 * 子标签栏横向滚动辅助：会话子标签栏（PaneView）与文件穿梭子标签栏（DirComparePanel）共用，
 * 保证两处的溢出箭头、滚轮横滚、激活标签自动滚入可视区的行为完全一致。
 *
 * 用法：在 setup 内调用并把返回的 ref / 事件挂到 `.pane-tabbar` 与两侧 `.tab-arrow` 上；
 * 组件卸载时自动断开 ResizeObserver。
 */
import { nextTick, onUnmounted, ref, watch, type Ref, type WatchSource } from "vue";

/** 单次点击箭头的滚动步长（约 3 个标签宽度） */
const TAB_SCROLL_STEP = 180;

export interface TabBarScrollOptions {
  /** 标签集合变化信号：tab 增删、标题或宽度相关字段变化后重新测量溢出与箭头显隐 */
  contentKey: WatchSource<unknown>;
  /** 激活标签变化信号：变化后把激活标签滚入可视区（不传则不自动滚动） */
  activeKey?: WatchSource<unknown>;
}

export interface TabBarScroll {
  /** 绑定到标签条元素（负责横向滚动与溢出测量） */
  tabbarEl: Ref<HTMLElement | null>;
  /** 是否存在横向溢出：决定两侧箭头是否渲染 */
  hasOverflow: Ref<boolean>;
  canScrollLeft: Ref<boolean>;
  canScrollRight: Ref<boolean>;
  /** 标签条 scroll 事件：重算箭头显隐 */
  updateScrollHints: () => void;
  /** 箭头点击：按固定步长平滑滚动 */
  scrollTabs: (dir: -1 | 1) => void;
  /** 标签条 wheel 事件：垂直滚轮转横向滚动 */
  onWheel: (e: WheelEvent) => void;
  /** 把激活标签完整滚入可视区 */
  revealActiveTab: () => void;
}

export function useTabBarScroll(options: TabBarScrollOptions): TabBarScroll {
  const tabbarEl = ref<HTMLElement | null>(null);
  const hasOverflow = ref(false);
  const canScrollLeft = ref(false);
  const canScrollRight = ref(false);

  const updateScrollHints = () => {
    const bar = tabbarEl.value;
    if (!bar) return;
    const max = bar.scrollWidth - bar.clientWidth;
    hasOverflow.value = max > 1;
    canScrollLeft.value = bar.scrollLeft > 1;
    canScrollRight.value = max > 1 && bar.scrollLeft < max - 1;
  };

  const scrollTabs = (dir: -1 | 1) => {
    tabbarEl.value?.scrollBy({ left: dir * TAB_SCROLL_STEP, behavior: "smooth" });
  };

  /**
   * 标签栏滚轮：鼠标停在标签上时，垂直滚轮转为水平滚动。
   * - 内容未溢出时不拦截，避免无意义地吞掉滚轮；
   * - 触控板横向滚动（|deltaX| 占优）交给浏览器原生处理，避免重复滚动；
   * - deltaMode 0=像素 / 1=行 / 2=页，统一折算成像素再改 scrollLeft。
   */
  const onWheel = (e: WheelEvent) => {
    const bar = tabbarEl.value;
    if (!bar || bar.scrollWidth - bar.clientWidth <= 1) return;
    if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    const delta = e.deltaY;
    if (!delta) return;
    e.preventDefault();
    const factor = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? bar.clientWidth : 1;
    bar.scrollLeft += delta * factor;
  };

  /**
   * 让当前激活标签完整露出：左侧被裁则向左滚、右侧被裁则向右滚，
   * 仅做最小幅度滚动（已可见时不动），两端留 6px 与标签条内边距一致。
   */
  const revealActiveTab = () => {
    const bar = tabbarEl.value;
    if (!bar) return;
    const active = bar.querySelector<HTMLElement>(".t-tab.is-active");
    if (!active) return;
    const barRect = bar.getBoundingClientRect();
    const tabRect = active.getBoundingClientRect();
    const EDGE = 6;
    if (tabRect.left < barRect.left + EDGE) {
      bar.scrollLeft -= barRect.left + EDGE - tabRect.left;
      return;
    }
    if (tabRect.right > barRect.right - EDGE) {
      bar.scrollLeft += tabRect.right - (barRect.right - EDGE);
    }
  };

  // 标签集合变化会改变总宽度：等 DOM 更新后再测量
  watch(options.contentKey, () => nextTick(updateScrollHints));

  if (options.activeKey) {
    // 等新激活标签的 DOM 落定后再测量：同时刷新溢出箭头，避免已可见标签不触发 scroll 时箭头残留
    watch(
      options.activeKey,
      () =>
        nextTick(() => {
          revealActiveTab();
          updateScrollHints();
        }),
      { immediate: true },
    );
  }

  // 标签条宽度变化（窗口缩放 / 侧栏开合 / 箭头出现占位）时刷新箭头显隐
  let resizeObserver: ResizeObserver | null = null;
  watch(tabbarEl, (el) => {
    resizeObserver?.disconnect();
    resizeObserver = null;
    if (el) {
      resizeObserver = new ResizeObserver(updateScrollHints);
      resizeObserver.observe(el);
      nextTick(updateScrollHints);
    }
  });

  onUnmounted(() => {
    resizeObserver?.disconnect();
    resizeObserver = null;
  });

  return {
    tabbarEl,
    hasOverflow,
    canScrollLeft,
    canScrollRight,
    updateScrollHints,
    scrollTabs,
    onWheel,
    revealActiveTab,
  };
}
