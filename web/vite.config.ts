import { defineConfig } from "vite";
import { version } from "../package.json";
import android from "./public/android/latest.json";
import { phoneLanguage } from "./phone-lang";

// Where the iPhone app is to be had: an invitation to the beta, until it is in the App Store.
const IPHONE_APP = "https://testflight.apple.com/join/9FqReZdN";

// Served from a domain root.
export default defineConfig({
  base: "/",
  // One set of scripts for the phone demo per language.
  plugins: [phoneLanguage()],
  define: {
    "import.meta.env.VITE_DESKTOP_VERSION": JSON.stringify(version),
    // These also for %VITE_…% in the pages.
    "import.meta.env.VITE_IPHONE_APP": JSON.stringify(IPHONE_APP),
    "import.meta.env.VITE_ANDROID_FILE": JSON.stringify(android.file),
    "import.meta.env.VITE_ANDROID_VERSION": JSON.stringify(android.version),
    "import.meta.env.VITE_ANDROID_SIZE": JSON.stringify(`${(android.size / 1e6).toFixed(1)} MB`),
  },
  // The demos show mailbox icons that belong to the app and live one folder up.
  server: { port: 4319, strictPort: false, fs: { allow: [".."] } },
  preview: { port: 4320 },
  build: {
    target: "es2022",
    // three.js is the bulk of the script; it loads once and is cached.
    chunkSizeWarningLimit: 700,
    rollupOptions: {
      input: {
        main: "index.html",
        try: "try/index.html",
        app: "app/index.html",
        privacy: "privacy.html",
        notFound: "404.html",
      },
    },
  },
});
