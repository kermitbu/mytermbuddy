/**
 * MyTerm 前端入口
 *
 * 职责：创建 Vue app + 挂载 Pinia + 渲染 App.vue。
 * 本文件只挂载 Vue 应用；后端 invoke / event 订阅集中在 App.vue 与各 store。
 */
import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import "./theme/nerd-font.css";
import { installFastTooltip } from "./lib/fastTooltip";
import { vEscClose } from "./lib/escClose";

// 接管 title 悬停提示，覆盖原生约 0.5–1s 的延迟（见 fastTooltip.ts）
installFastTooltip();

const app = createApp(App);
app.use(createPinia());
// 全局指令：弹窗挂载期间按 Esc 关闭（见 escClose.ts）
app.directive("esc-close", vEscClose);
app.mount("#app");
