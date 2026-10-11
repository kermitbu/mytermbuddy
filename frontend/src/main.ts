/**
 * MyTerm 前端入口
 *
 * 职责：创建 Vue app + 挂载 Pinia + 渲染 App.vue。
 * Phase 1 没有 invoke / event 订阅（零业务后端）。
 */
import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import "./nerd-font.css";

const app = createApp(App);
app.use(createPinia());
app.mount("#app");
