import { PHONE_APPS, detectOs, inWeChat } from "./download";
import { initI18n } from "./i18n";

const os = detectOs();
if (os === "android" || inWeChat) {
  let chosen: string | null = null;
  try {
    chosen = localStorage.getItem("waft-lang");
  } catch {
    /* private mode */
  }
  document.documentElement.lang = chosen ?? navigator.language;
  initI18n();
  document.getElementById(inWeChat ? "wechat" : "download")!.hidden = false;
  // Before that it would stop the page from loading.
  if (!inWeChat) addEventListener("load", () => (location.href = PHONE_APPS.android));
} else {
  location.replace(os === "ios" ? PHONE_APPS.ios : "/#phone");
}
