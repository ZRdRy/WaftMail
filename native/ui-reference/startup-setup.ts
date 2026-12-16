// Runs before src/main.tsx (imported first by startup.tsx): src/main.tsx renders as it loads, so
// the page's options (`window.__waftOptions`, written by export-ui-reference.mjs), the mocked
// desktop and the #root it renders into must be in place before it.
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

export interface StartupOptions {
  theme: "light" | "dark";
  language: string;
  demo?: string;
}

/** What `get_startup_issue` gives for each demo. */
export const STARTUP_ISSUES: Record<string, { stage: string; detail: string; databasePath: string | null }> = {
  "startup-failure": {
    stage: "打开邮件数据库",
    detail: "file is not a database",
    databasePath: "/Users/alex/Library/Application Support/Waft Test/waftmail.sqlite",
  },
  "startup-locate": {
    stage: "查找本地邮件数据",
    detail: "Permission denied (os error 13)",
    databasePath: null,
  },
};

const options = (window as { __waftOptions?: StartupOptions }).__waftOptions ?? { theme: "light", language: "zh-CN" };
try {
  // The language and theme the window last used, and no first-run introduction.
  localStorage.setItem("waftmail.ui-language", options.language);
  localStorage.setItem("waftmail.theme", options.theme);
  localStorage.setItem("waftmail.firstRun.intro", "1");
  localStorage.setItem("waftmail.firstRun.tour", "1");
} catch {}
mockWindows("main");
const issue = STARTUP_ISSUES[options.demo ?? ""] ?? null;
mockIPC(async (command) => {
  switch (command) {
    case "get_startup_issue": return issue;
    case "take_released_view": return null;
    // The database could not be opened: the settings can't be read either.
    case "get_settings":
      if (issue) throw new Error("邮件数据库不可用");
      return { language: options.language, theme: options.theme };
    // "render-error": an account comes back as null and the sidebar fails to draw it.
    case "list_accounts": return options.demo === "render-error" ? [null] : [];
    default: return null;
  }
}, { shouldMockEvents: true });
document.body.appendChild(document.createElement("div")).id = "root";
