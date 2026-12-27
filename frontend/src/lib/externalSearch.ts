/**
 * externalSearch.ts —— 外部搜索引擎（交系统浏览器打开）的预设与网址模板处理。
 *
 * 与「搜索面板」（应用内按行搜索终端缓冲区）无关：这里只负责把终端选中内容拼成搜索引擎地址。
 * 配置只有一个字段 `externalSearchUrl`，预设只是「模板 + 名称」的快捷入口：选中预设即把模板写进
 * 配置，用户手改成别的网址时按域名展示名称。只存模板、不额外存引擎 id，避免「下拉值」与
 * 「网址」两份状态互相不同步。
 */
import { t } from "./i18n";

/** 模板里的关键词占位符 */
export const SEARCH_QUERY_TOKEN = "{q}";

/** 选中内容作为关键词的长度上限：超长会把 URL 撑爆，搜索引擎也只会报错 */
export const MAX_SEARCH_QUERY = 1000;

/** 预设搜索引擎：label 为 i18n 键，url 是可写入配置的完整模板 */
export interface SearchEnginePreset {
  id: string;
  label: string;
  url: string;
}

/** 常用搜索引擎预设（默认第一项为百度，与 Rust 默认配置一致） */
export const SEARCH_ENGINES: SearchEnginePreset[] = [
  { id: "baidu", label: "settings.externalSearch.engine.baidu", url: "https://www.baidu.com/s?wd={q}" },
  { id: "google", label: "settings.externalSearch.engine.google", url: "https://www.google.com/search?q={q}" },
  { id: "bing", label: "settings.externalSearch.engine.bing", url: "https://www.bing.com/search?q={q}" },
  { id: "sogou", label: "settings.externalSearch.engine.sogou", url: "https://www.sogou.com/web?query={q}" },
  { id: "so360", label: "settings.externalSearch.engine.so360", url: "https://www.so.com/s?q={q}" },
  { id: "duckduckgo", label: "settings.externalSearch.engine.duckduckgo", url: "https://duckduckgo.com/?q={q}" },
];

/** 默认模板（与 Rust `DEFAULT_EXTERNAL_SEARCH_URL` 一致）：百度 */
export const DEFAULT_SEARCH_URL = SEARCH_ENGINES[0].url;

/**
 * 网址模板是否可用：必须是 http(s) 且带 `{q}`。
 * 不合法时终端右键不展示外部搜索项，设置页就地提示——宁可少一个入口，
 * 也不要点了之后打开一个把关键词丢掉的页面。
 */
export const isValidSearchUrl = (url: string): boolean =>
  /^https?:\/\//i.test(url.trim()) && url.includes(SEARCH_QUERY_TOKEN);

/** 当前配置命中的预设（手改网址后返回 null） */
export const matchPreset = (url: string): SearchEnginePreset | null =>
  SEARCH_ENGINES.find((e) => e.url === url.trim()) ?? null;

/** 网址主机的展示名（去掉 www.）：自定义引擎用它在菜单里标识自己 */
export const hostName = (url: string): string => {
  try {
    // 模板本身不是合法 URL，先把占位符换成普通字符再解析
    const host = new URL(url.trim().replace(SEARCH_QUERY_TOKEN, "q")).hostname;
    return host.replace(/^www\./i, "");
  } catch {
    return "";
  }
};

/** 引擎展示名：预设用本地化名称，自定义用域名；都取不到返回空串（调用方用通用文案兜底） */
export const engineName = (url: string): string => {
  const preset = matchPreset(url);
  return preset ? t(preset.label) : hostName(url);
};

/**
 * 选中内容 → 搜索引擎关键词：去首尾空白、多行压成单空格（换行会让结果页关键词断开），
 * 超过上限截断。
 */
export const normalizeSearchQuery = (text: string): string =>
  text.replace(/\s*\n\s*/g, " ").trim().slice(0, MAX_SEARCH_QUERY);

/** 拼接最终打开的网址：只对关键词编码，模板其余部分（含查询参数名）保持用户所写；
 *  模板里出现多个 `{q}` 时全部替换 */
export const buildSearchUrl = (url: string, query: string): string =>
  url.trim().split(SEARCH_QUERY_TOKEN).join(encodeURIComponent(query));
