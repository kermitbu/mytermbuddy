/**
 * 反馈截图暂存：打开反馈页前先截取当前页面，再交给 FeedbackPage 消费。
 * 图片统一用 data URL（data:image/png;base64,...），与本地选择的图片格式一致。
 */
import { ref } from "vue";
import { invoke } from "@tauri-apps/api/core";

/** 单次反馈最多附带的截图数量（与后端 MAX_SHOTS 保持一致） */
export const MAX_SHOTS = 6;

/** 待反馈页接收的自动截图；FeedbackPage 消费后清空 */
export const pendingShots = ref<string[]>([]);

let capturing = false;

/** 截取当前主窗口；失败静默，不能因为截图失败而打不开反馈页 */
export const captureForFeedback = async (): Promise<void> => {
  if (capturing) return;
  capturing = true;
  try {
    const png = await invoke<string>("feedback_capture");
    pendingShots.value = [...pendingShots.value, `data:image/png;base64,${png}`].slice(-MAX_SHOTS);
  } catch {
    /* 截图失败：打开反馈页后可手动选择本地图片 */
  } finally {
    capturing = false;
  }
};
