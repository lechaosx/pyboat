import { statSync } from "node:fs";
import { defineConfig, type Plugin } from "vite";
import wasm from "vite-plugin-wasm";

// Chats and social networks only show a link's picture when its address is
// complete, and only a deployment knows its own. Without one there is no picture.
const siteUrl = process.env["SITE_URL"];
const linkPicture: Plugin = {
  name: "link-picture",
  transformIndexHtml: (_, { path }) => siteUrl && path === "/index.html" ? [
    { tag: "meta", attrs: { property: "og:image", content: `${siteUrl.replace(/\/$/, "")}/preview.jpg` }, injectTo: "head" },
    { tag: "meta", attrs: { name: "twitter:card", content: "summary_large_image" }, injectTo: "head" },
  ] : [],
};

// Built together, pages load the code they share from a file of its own, which
// players would have to load too. So the game is built alone, and first.
const passes: Record<string, string[]> = {
  bench: ["bench/index.html", "bench/stage.html"],
  playground: ["playground/index.html", "playground/controller-lab/index.html"],
};

export default defineConfig(({ mode }) => ({
  plugins: [wasm(), linkPicture],
  worker: { format: "es", plugins: () => [wasm()] },
  base: "./",
  // A compressed download doesn't tell the page its full size.
  define: { ENGINE_BYTES: statSync(`${import.meta.dirname}/../crates/browser/pkg-production/browser_bg.wasm`, { throwIfNoEntry: false })?.size ?? 0 },
  build: {
    target: "esnext",
    license: { fileName: `third-party-licenses-npm${passes[mode] ? `-${mode}` : ""}.md` },
    emptyOutDir: !passes[mode],
    rollupOptions: { input: passes[mode] ?? "index.html" },
  },
  optimizeDeps: { exclude: ["browser", "browser/playground"] },
}));
