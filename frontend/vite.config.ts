import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

// Vite 配置 —— 遵循 CODING_STANDARD 9.9 节构建硬约束
export default defineConfig({
  plugins: [vue()],
  // 开发服务器：Tauri 在 1420 端口启动 WebView，Vite dev server 在 52173
  server: {
    port: 52173,
    strictPort: true,
  },
  build: {
    // esbuild 压缩（比 terser 快 10-20x）
    minify: "esbuild",
    // CSS 压缩
    cssMinify: true,
    // **禁止** release 带 source map（体积大 + eval 解析慢）
    sourcemap: false,
    // 目标 es2020，兼容主流桌面 WebView
    target: "es2020",
    // 输出到 Tauri 能识别的目录
    outDir: "dist",
    emptyOutDir: true,
  },
});
