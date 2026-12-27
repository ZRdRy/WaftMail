// The page opens GitHub's latest release until the current installers are known.
import { t } from "./i18n";

const REPO = "peng2132/WaftMail";

export type Os = "mac" | "win" | "linux" | "ios" | "android" | "other";
type AssetKey = "dmg" | "dmg-intel" | "exe" | "deb" | "appimage";

interface Asset {
  url: string;
  size: number;
}

interface Release {
  tag: string;
  date: string;
  assets: Partial<Record<AssetKey, Asset>>;
}

const MATCH: Record<AssetKey, RegExp> = {
  dmg: /_aarch64\.dmg$/i,
  "dmg-intel": /_x64\.dmg$/i,
  exe: /_x64-setup\.exe$/i,
  deb: /_amd64\.deb$/i,
  appimage: /_amd64\.AppImage$/i,
};

/** On a phone WeChat opens pages but downloads no apps. The page behind the QR code (/app/) shows the way out of it. */
export const inWeChat = /Android.*MicroMessenger/i.test(navigator.userAgent);

/**
 * Where the phone apps can be had. The iPhone app stays empty until Apple has approved it: then paste
 * its address in the App Store here, and every "in review" on the page becomes a link to it. The
 * Android package is on this website (scripts/publish.mjs).
 */
export const PHONE_APPS: Record<"ios" | "android", string> = {
  ios: "",
  android: inWeChat ? "/app/" : `/android/${import.meta.env.VITE_ANDROID_FILE}`,
};

/** macOS and Linux visitors choose their installer in the download list. */
const PRIMARY: Partial<Record<Os, AssetKey>> = { win: "exe" };

export const isPhone = (os: Os): os is "ios" | "android" => os === "ios" || os === "android";

export function detectOs(): Os {
  const ua = navigator.userAgent;
  if (/iPhone|iPad|iPod/i.test(ua)) return "ios";
  if (/Android/i.test(ua)) return "android";
  // An iPad asks for desktop pages and calls itself a Mac; only one of them has a touch screen.
  if (/Mac/i.test(ua)) return navigator.maxTouchPoints > 1 ? "ios" : "mac";
  if (/Win/i.test(ua)) return "win";
  if (/Linux|X11/i.test(ua)) return "linux";
  return "other";
}

const megabytes = (bytes: number) => `${(bytes / 1e6).toFixed(1)} MB`;

function paint(release: Release, os: Os) {
  document.querySelectorAll<HTMLAnchorElement>("a[data-asset]").forEach((a) => {
    const asset = release.assets[a.dataset.asset as AssetKey];
    if (!asset) return;
    a.href = asset.url;
    const size = a.querySelector<HTMLElement>("[data-size]");
    if (size) size.textContent = megabytes(asset.size);
  });
  document.querySelectorAll<HTMLElement>("[data-version]").forEach((el) => (el.textContent = release.tag));
  document.querySelectorAll<HTMLElement>("[data-released]").forEach((el) => (el.textContent = release.date));
  paintPrimary(os, release);
}

/** The hero and letter buttons: a direct download where there is one obvious file, else the list. */
function paintPrimary(os: Os, release?: Release) {
  const key = PRIMARY[os];
  document.querySelectorAll<HTMLAnchorElement>("a[data-download]").forEach((a) => {
    // A desktop installer is no use on a phone. Until its app is out the button leads to the phone section.
    if (isPhone(os)) {
      const store = PHONE_APPS[os];
      a.setAttribute("href", store || "#phone");
      if (!store) a.querySelector("path")?.setAttribute("d", "M8 3v10M4 9l4 4 4-4");
      return;
    }
    if (!key) {
      a.setAttribute("href", "#installers");
      return;
    }
    const url = release?.assets[key]?.url ?? document.querySelector<HTMLAnchorElement>(`a[data-asset="${key}"]`)?.href;
    if (url) a.href = url;
  });
}

function fromApi(data: unknown): Release | null {
  const d = data as { tag_name?: string; published_at?: string; assets?: Array<{ name: string; size: number; browser_download_url: string }> };
  if (!d?.tag_name || !/^v\d+\.\d+\.\d+$/.test(d.tag_name) || !Array.isArray(d.assets)) return null;
  const builtTag = `v${import.meta.env.VITE_DESKTOP_VERSION}`;
  if (d.tag_name.localeCompare(builtTag, "en", { numeric: true }) < 0) return null;
  const assets: Release["assets"] = {};
  const prefix = `https://github.com/${REPO}/releases/download/${d.tag_name}/`;
  for (const key of Object.keys(MATCH) as AssetKey[]) {
    const hit = d.assets.find((a) => MATCH[key].test(a.name) &&
      a.browser_download_url === prefix + a.name && Number.isFinite(a.size) && a.size > 0);
    if (!hit) return null;
    assets[key] = { url: hit.browser_download_url, size: hit.size };
  }
  return { tag: d.tag_name, date: (d.published_at ?? "").slice(0, 10), assets };
}

/** The iPhone app keeps its place on the page either way; its address turns "in review" into a download. */
function paintPhoneApps() {
  if (inWeChat) document.querySelectorAll<HTMLAnchorElement>('a[data-app="android"]').forEach((a) => (a.href = PHONE_APPS.android));
  if (!PHONE_APPS.ios) return;
  document.querySelectorAll<HTMLAnchorElement>('a[data-app="ios"]').forEach((a) => {
    a.href = PHONE_APPS.ios;
    a.rel = "noopener";
    a.querySelector("[data-app-review]")?.remove();
    const note = a.querySelector<HTMLElement>("[data-app-note]");
    if (!note) return;
    note.dataset.i18n = "app.ios.note";
    note.textContent = t(note.dataset.i18n);
  });
}

/**
 * At a computer a phone app is for the phone in the visitor's other hand: pointing at the button brings up the
 * QR code. A click puts nothing on the computer either; there is a line below the code for that.
 */
function offerScan() {
  document.querySelectorAll<HTMLAnchorElement>("a[data-app][href]").forEach((a) => {
    const here = a.dataset.app === "ios" ? "scan.store" : "scan.file";
    const spot = document.createElement("span");
    spot.className = "by-phone";
    a.replaceWith(spot);
    spot.append(a);
    spot.insertAdjacentHTML(
      "beforeend",
      `<span class="scan">
        <span class="scan-code" role="img" aria-label="${t("phone.qr")}" data-i18n-attr="aria-label:phone.qr"></span>
        <b data-i18n="scan.lead">${t("scan.lead")}</b>
        <a href="${a.getAttribute("href")}" data-i18n="${here}">${t(here)}</a>
      </span>`,
    );
    a.querySelector("path")?.setAttribute("d", "M2.7 2.7h3.6v3.6H2.7zM9.7 2.7h3.6v3.6H9.7zM2.7 9.7h3.6v3.6H2.7zM9.7 9.7h.01M13.3 9.7v1.2M9.7 13.3h1.2M13.3 13.3h.01");
    // Whoever uses the keyboard or a screen reader may not be able to scan, and still gets there directly.
    a.addEventListener("click", (event) => event.detail && event.preventDefault());
    const place = () => {
      const { top, bottom } = a.getBoundingClientRect();
      spot.classList.toggle("below", top < 270 && innerHeight - bottom > top);
    };
    spot.addEventListener("pointerenter", place);
    spot.addEventListener("focusin", place);
    spot.addEventListener("keydown", (event) => {
      if (event.key === "Escape") (document.activeElement as HTMLElement).blur();
    });
  });
}

export function initDownloads(os: Os) {
  // The visitor's own system comes first in the list.
  const mine = document.querySelector(`.platforms [data-os="${os}"]`);
  mine?.classList.add("yours");
  mine?.parentElement?.prepend(mine);
  // To a phone the letter brings the app, or word that it is on its way, not an installer.
  const postscript = document.querySelector<HTMLElement>('[data-i18n="letter.ps"]');
  if (postscript && isPhone(os)) {
    postscript.dataset.i18n = PHONE_APPS[os] ? "letter.ps.app" : "letter.ps.review";
    postscript.textContent = t(postscript.dataset.i18n);
  }
  paintPhoneApps();
  if (!isPhone(os) && window.matchMedia("(hover: hover) and (pointer: fine)").matches) offerScan();
  paintPrimary(os);

  const abort = new AbortController();
  const timer = window.setTimeout(() => abort.abort(), 7000);
  fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
    cache: "no-cache",
    headers: { Accept: "application/vnd.github+json" },
    signal: abort.signal,
  })
    .then((r) => (r.ok ? r.json() : null))
    .then((data) => {
      const release = fromApi(data);
      if (!release) return;
      paint(release, os);
    })
    // Keep the latest-release links when GitHub metadata is unavailable.
    .catch(() => undefined)
    .finally(() => window.clearTimeout(timer));
}
