// Chinese lives in the markup; this file holds the English for the same keys.
export type Lang = "zh" | "en";

const en: Record<string, string> = {
  skip: "Skip to content",
  "nav.label": "Page navigation",
  "nav.daily": "Everyday",
  "nav.phone": "Phone",
  "nav.privacy": "Privacy",
  "nav.download": "Download",
  "hero.kicker": "Open-source email client",
  "hero.title.a": "Email,",
  "hero.title.b": "a little lighter.",
  "hero.lede":
    "Waft is a fast, quiet email client. Bring your accounts into one app. Find a message, follow the conversation, and get back to writing.",
  "hero.phone": "Phone app",
  "hero.hint.mouse": "Click the envelope.",
  "hero.hint.touch": "Tap the envelope.",
  "hero.scroll": "Scroll down to everyday email",
  "daily.kicker": "Everyday email",
  "daily.title": "What you do every day, made easy.",
  "daily.lede": "Several accounts, one window. This one is live.",
  "desk.search.t": "Find",
  "desk.search.d": "Every subject and message, offline.",
  "desk.reply.t": "Write",
  "desk.reply.d": "Saved as you go, recipients checked.",
  "desk.snooze.t": "Snooze",
  "desk.snooze.d": "It comes back when you choose.",
  "desk.phish.t": "Verify",
  "desk.phish.d": "Bad links and trackers, pointed out.",
  "desk.translate.t": "Translate",
  "desk.translate.d": "Read foreign mail, polish your own.",
  "desk.todos.t": "To-dos",
  "desk.todos.d": "AI lists what a message asks for.",
  "desk.label": "Waft desktop demo",
  "desk.note": "The mail shown here is fictional.",
  "desk.big": "Enlarge",
  "phone.kicker": "Phone",
  "phone.title": "Just as light in your pocket.",
  "phone.lede": "The same Waft, rebuilt around one hand. The phone here is live.",
  "phone.open": "Open the phone demo",
  "phone.get": "Get the phone app",
  "phone.qr": "QR code for the phone app",
  "try.swipe.t": "Deal with it in a swipe",
  "try.swipe.d": "Archive, snooze, or delete unopened mail.",
  "try.code.t": "Codes come to you",
  "try.code.d": "They wait at the very top, one tap to copy.",
  "try.flow.t": "One at a time",
  "try.flow.d": "Unread mail, card by card, until it is gone.",
  "try.translate.t": "Translated in place",
  "try.translate.d": "Foreign mail in your language, and back.",
  "try.compose.t": "Let AI draft the reply",
  "try.compose.d": "Say the gist, get a draft, make it yours.",
  "try.phish.t": "A word of warning",
  "try.phish.d": "Fake senders and bad links, pointed out.",
  "scan.lead": "Scan with your phone",
  "scan.file": "or get the .apk file",
  "scan.store": "or open the App Store",
  "app.ios": "iPhone and iPad",
  "app.ios.needs": "iOS 26 or later",
  "app.review": "In review by Apple",
  "app.review.short": "In review",
  "app.ios.note": "iPhone and iPad",
  "app.android.needs": "10 or later",
  "app.android.note": "Phones and tablets",
  "privacy.kicker": "Data and privacy",
  "privacy.title": "Your mail stays between you and your mailbox.",
  "fact.0.t": "Kept on your devices",
  "fact.0.d": "Waft keeps its mail index and drafts on your own computer and phone.",
  "fact.1.t": "Protected by the system",
  "fact.1.d": "The operating system protects account credentials and service keys.",
  "fact.2.t": "Straight to your provider",
  "fact.2.d": "Mail sync connects directly to your email provider.",
  "fact.3.t": "AI on your terms",
  "fact.3.d":
    "AI is off by default and uses your own key. Translation runs when you ask for it, through Google unless you pick another service.",
  "dl.kicker": "Download",
  "dl.title": "This one is for you.",
  "dl.open": "Open the envelope",
  "dl.yours": "Your system",
  "dl.mac.apple": "Apple silicon",
  "dl.get.dmg": "Download for Apple silicon Macs",
  "dl.get.dmgIntel": "Download for Intel Macs",
  "dl.get.exe": "Download the Windows installer",
  "dl.get.deb": "Download the deb package",
  "dl.get.appimage": "Download the AppImage",
  "dl.get.apk": "Download the Android package",
  "dl.latest": "Latest release",
  "letter.close": "Put the letter away",
  "letter.hi": "Dear reader,",
  "letter.p1":
    "A letter used to be a small joy. Then letters became email, the email piled up, and opening the inbox began to feel like clocking in.",
  "letter.p2":
    "Waft would like to float some of that joy back to you. With your accounts in one place, you can find, read, and answer mail without hopping around.",
  "letter.p3":
    "Your mail is still yours. The index and drafts stay on your device, sync goes straight to your provider, and whether to use translation or AI, and whose, is your call.",
  "letter.p4": "It is open source and still getting better. If something gets in your way, write back to the address below.",
  "letter.bye": "May your inbox feel a little lighter.",
  "letter.from": "Write back to",
  "letter.ps": "P.S. The installer is enclosed.",
  "letter.ps.app": "P.S. The app is enclosed.",
  "letter.ps.review": "P.S. The iPhone app is in review by Apple.",
  "foot.tag": "The fast, quiet email client.",
  "foot.label": "Project links",
  "foot.issues": "Issues",
  "foot.contrib": "Contributing",
  "foot.security": "Security policy",
  "foot.privacy": "Privacy policy",
  "foot.contact": "Contact",
  "dl.cta.mac": "Download for macOS",
  "dl.cta.win": "Download for Windows",
  "dl.cta.linux": "Download for Linux",
  "dl.cta.ios": "iPhone app",
  "dl.cta.android": "Android app",
  "dl.cta.other": "Get Waft",
  "dl.store.ios": "Download for iPhone",
  "dl.store.android": "Download for Android",
  "apk.title": "Waft for Android",
  "apk.text": "The download has started. Open the file when it is done, and allow the installation when your phone asks.",
  "apk.again": "Download again",
  "apk.wechat.title": "Open this page in your browser",
  "apk.wechat.text": "WeChat can’t download apps. Tap ··· at the top right, then “Open in Browser”.",
  "meta.title": "Waft · Email, a little lighter",
  "meta.desc":
    "Waft is a fast, quiet email client for macOS, Windows, Linux, and your phone. Bring your accounts into one app. Open source.",
};

// Strings that are set from script rather than read from the markup.
const zhExtra: Record<string, string> = {
  "dl.cta.mac": "下载 macOS 版",
  "dl.cta.win": "下载 Windows 版",
  "dl.cta.linux": "下载 Linux 版",
  "dl.cta.ios": "iPhone 版",
  "dl.cta.android": "安卓版",
  "dl.cta.other": "下载 Waft",
  "dl.store.ios": "下载 iPhone 版",
  "dl.store.android": "下载安卓版",
  "letter.ps.app": "附：App 随信寄到。",
  "letter.ps.review": "附：iPhone 版正在等 Apple 审核。",
  "app.ios.note": "iPhone、iPad",
  "scan.lead": "手机扫码下载",
  "scan.file": "或下载 .apk 文件",
  "scan.store": "或打开 App Store",
  "meta.title": "Waft · 让邮件轻一点",
};

const zh: Record<string, string> = { ...zhExtra };
const listeners: Array<(lang: Lang) => void> = [];
let current: Lang = "zh";

export function t(key: string): string {
  return (current === "en" ? en[key] : zh[key]) ?? zh[key] ?? key;
}

export function lang(): Lang {
  return current;
}

export function onLang(fn: (lang: Lang) => void) {
  listeners.push(fn);
}

function apply() {
  document.documentElement.lang = current === "zh" ? "zh-CN" : "en";
  document.querySelectorAll<HTMLElement>("[data-i18n]").forEach((el) => {
    el.textContent = t(el.dataset.i18n!);
    // A Chinese heading breaks after its comma. Not every Safari does that by itself.
    const comma = el.matches("h2") ? el.textContent.indexOf("，") + 1 : 0;
    if (comma) (el.firstChild as Text).splitText(comma).before(document.createElement("wbr"));
  });
  document.querySelectorAll<HTMLElement>("[data-i18n-attr]").forEach((el) => {
    const [attr, key] = el.dataset.i18nAttr!.split(":");
    el.setAttribute(attr, t(key));
  });
  document.title = t("meta.title");
  document.querySelector('meta[name="description"]')?.setAttribute("content", t("meta.desc"));

  const toggle = document.querySelector<HTMLElement>("[data-lang-toggle]");
  const label = document.querySelector<HTMLElement>("[data-lang-label]");
  if (toggle && label) {
    label.textContent = current === "zh" ? "EN" : "中文";
    toggle.setAttribute("aria-label", current === "zh" ? "Switch to English" : "切换到中文");
  }
}

export function initI18n() {
  // The markup is the Chinese source of truth: read it once before anything is replaced.
  document.querySelectorAll<HTMLElement>("[data-i18n]").forEach((el) => {
    zh[el.dataset.i18n!] = (el.textContent ?? "").replace(/\s+/g, " ").trim();
  });
  document.querySelectorAll<HTMLElement>("[data-i18n-attr]").forEach((el) => {
    const [attr, key] = el.dataset.i18nAttr!.split(":");
    zh[key] = el.getAttribute(attr) ?? "";
  });
  zh["meta.desc"] = document.querySelector('meta[name="description"]')?.getAttribute("content") ?? "";

  current = document.documentElement.lang.toLowerCase().startsWith("zh") ? "zh" : "en";
  apply();

  document.querySelector("[data-lang-toggle]")?.addEventListener("click", () => {
    current = current === "zh" ? "en" : "zh";
    try {
      localStorage.setItem("waft-lang", current);
    } catch {
      /* private mode: the choice simply does not persist */
    }
    apply();
    listeners.forEach((fn) => fn(current));
  });
}
