// The in-app update's states (`update-…`), reached as a person reaches them: the desktop's
// updater (useDesktopUpdater.ts) finds the update in update-demos.json with its automatic check
// 5 seconds after launch, the card's and the dialog's buttons are clicked, and the updater
// plugin's commands are answered here. Nothing checks or downloads anything. The native client
// draws the same states from the same file (apps/waftmail/src/app/updater/demo.rs).
//
// `update-ready`, `-downloading` (the download never ends), `-failed` (it fails),
// `-installing` (重启更新 pressed in the notes, the second check never answers, the notes
// closed), `-collapsed` (the sidebar folded), `-later` (稍后 pressed), `-notes` (更新内容
// pressed: two versions of history), `-notes-plain` (the plain notes only), `-notes-link` (no
// notes: 更新内容见发布页), `-notes-failed` (after a failed download), `-about` and
// `-about-checking` (Settings › 关于, nothing found; 检查更新 pressed, the check never answers).
//
// The spinners are stopped 0.3 s into their turn, as the native demos draw them.
import { uiText as t } from "@/i18n";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import fixture from "./update-demos.json";

let checks = 0;

const never = () => new Promise<never>(() => {});

export function isUpdateDemo(demo: string): boolean {
  return demo.startsWith("update-");
}

/** The updater plugin's commands for the update demos; undefined for anything else. */
export function updateAnswer(command: string, demo: string, currentVersion: string): unknown {
  if (!isUpdateDemo(demo)) return undefined;
  switch (command) {
    case "plugin:updater|check": {
      if (demo === "update-about-checking") return never();
      if (demo === "update-about") return null;
      // Asked again before installing: no answer, so 正在重启更新… stays.
      checks += 1;
      if (checks > 1) return never();
      const notes = demo === "update-notes-link" ? undefined : fixture.notes;
      const history = demo === "update-notes-plain" || demo === "update-notes-link" ? undefined : fixture.history;
      const asset = { url: "https://example.invalid/Waft.app.tar.gz", signature: "c2lnbmF0dXJl" };
      return {
        rid: 7, currentVersion, version: fixture.version, date: "2026-12-01T08:00:00Z", body: notes,
        rawJson: { version: fixture.version, notes, history, platforms: { "darwin-aarch64": asset } },
      };
    }
    case "plugin:updater|download":
      if (demo === "update-downloading") return never();
      if (demo === "update-failed" || demo === "update-notes-failed") throw new Error("signature verification failed");
      return 8;
    case "plugin:updater|install": return never();
    case "plugin:resources|close": return null;
    case "reserve_desktop_update": return never();
    case "release_desktop_update": return null;
    case "restart_after_update": return null;
    default: return undefined;
  }
}

function button(text: string, within: ParentNode = document): HTMLButtonElement | undefined {
  return Array.from(within.querySelectorAll<HTMLButtonElement>("button")).find((b) => b.textContent?.trim() === text);
}

export async function openUpdateDemo(demo: string) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  if (demo === "update-collapsed") useWaftmailStore.setState({ sidebarCollapsed: true });
  if (demo.startsWith("update-about")) {
    useWaftmailStore.getState().setSettingsOpen(true, "about");
    await pause(600);
    if (demo === "update-about-checking") button(t("检查更新"))?.click();
    await pause(300);
  } else {
    // The automatic check, 5 seconds after the update target is known.
    await pause(5600);
    const card = () => document.querySelector<HTMLElement>("[data-desktop-update]") ?? document;
    if (demo === "update-later") button(t("稍后"), card())?.click();
    if (demo.startsWith("update-notes")) button(t("更新内容"), card())?.click();
    if (demo === "update-installing") {
      button(t("重启更新"), card())?.click();
      await pause(400);
      const dialog = document.querySelector<HTMLElement>("[role=dialog]") ?? document;
      button(t("重启更新"), dialog)?.click();
      await pause(300);
      dialog.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    }
    await pause(700);
  }
  for (const a of document.getAnimations()) {
    if ((a as CSSAnimation).animationName === "spin") { a.pause(); a.currentTime = 300; }
  }
  await pause(100);
}
