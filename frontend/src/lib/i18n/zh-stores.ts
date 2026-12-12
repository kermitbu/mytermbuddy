/**
 * 中文文案分片：store 中会展示给用户的提示（会话 / 面板 / AI / 数据摆渡 / 命令历史 / 快速命令 / 固定项 / SSH 密钥）
 * 由 i18n.ts 合并进主字典；中文是源语言，英文分片必须与之一一对应。
 */
export const zhStores: Record<string, string> = {
  // ===== sessionStore =====
  "sessionStore.localEnvGroup": "本地环境",
  // ===== sessionStore：会话标题与主机命名 =====
  "sessionStore.tabLabel.connection": "连接",
  "sessionStore.tabLabel.session": "会话",
  "sessionStore.defaultConnectionName": "连接",
  "sessionStore.duplicateSuffix": " - 副本",
  "sessionStore.duplicateSuffixN": " - 副本{i}",

  // ===== paneStore：终端 tab 标题 =====
  "paneStore.defaultTabName": "终端",
  "paneStore.broadcastTabTitle": "群发 ({count})",

  // ===== aiStore：AI 模式提示 =====
  "ai.needSession": "请先打开一个终端会话",
  "ai.sessionClosed": "会话已关闭，请重新打开终端后再试",

  // ===== ferryStore：数据摆渡提示 =====
  "ferryStore.connectFailed": "连接 {name} 失败：{msg}",
  "ferryStore.needSource": "请先选择源端点",
  "ferryStore.needSourcePath": "请填写源路径",
  "ferryStore.needTarget": "请至少选择一个目标端点",
  "ferryStore.needTargetPath": "请填写每个目标的目标路径",
  "ferryStore.startFailed": "启动摆渡失败：{msg}",
  "ferryStore.cancelFailed": "取消失败：{msg}",
  "ferryStore.resolveFailed": "决策提交失败：{msg}",
  "ferryStore.listDirFailed": "读取目录失败：{msg}",
  "ferryStore.cancelled": "摆渡已取消",
  "ferryStore.finishedWithFailures": "摆渡结束：{count} 个目标失败",
  "ferryStore.done": "摆渡完成",
  "ferryStore.failed": "摆渡失败：{msg}",

  // ===== quickCommandStore：首次种子数据 =====
  "quickCmdStore.seedGroupSys": "系统状态",
  "quickCmdStore.seedGroupNet": "网络",
  "quickCmdStore.seedUptime": "运行时长",
  "quickCmdStore.seedDisk": "磁盘占用",
  "quickCmdStore.seedMemory": "内存",
  "quickCmdStore.seedPorts": "监听端口",
  "quickCmdStore.seedProcesses": "实时进程",
};
