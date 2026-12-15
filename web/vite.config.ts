import { defineConfig } from "vite";
import wasm from "vite-plugin-wasm";

export default defineConfig({
  plugins: [wasm()],
  worker: { format: "es", plugins: () => [wasm()] },
  base: "./",
  build: {
    target: "esnext",
    license: { fileName: "third-party-licenses-npm.md" },
    rollupOptions: { input: ["index.html", "playground/index.html", "playground/controller-lab/index.html"] },
  },
  optimizeDeps: { exclude: ["browser", "browser/playground"] },
});
