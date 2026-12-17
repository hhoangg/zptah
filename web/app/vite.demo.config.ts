import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";
import { staticLibraryCss } from "./vite-plugins/staticLibraryCss.ts";
import { xtermStaticStyles } from "./vite-plugins/xtermStaticStyles.ts";

// The live demo of the landing page (src/features/demo/): the real app against the scripted in-browser MockDesktop.
// Like vite.preview.config.ts it has the S-08 patches and no Worker, router or PWA plugin, and it never writes into
// dist/client (the app's Worker assets): web/landing/build.mjs --target preview runs it into DEMO_OUT_DIR, served at /demo/.
export default defineConfig({
  base: "/demo/",
  publicDir: false,
  plugins: [react(), tailwindcss(), staticLibraryCss(), xtermStaticStyles()],
  resolve: {
    alias: [
      { find: "@", replacement: path.resolve(import.meta.dirname, "src") },
      { find: /^react-style-singleton$/, replacement: path.resolve(import.meta.dirname, "src/patches/style-singleton.ts") },
    ],
  },
  build: {
    outDir: process.env["DEMO_OUT_DIR"] ?? "dist-demo",
    emptyOutDir: true,
    rollupOptions: { input: path.resolve(import.meta.dirname, "src/features/demo/index.html") },
  },
});
