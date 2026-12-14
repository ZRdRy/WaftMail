// The reader's SecurityCard in each of its states (`security-…`), reached as a person reaches
// them: the verdicts of fixtures/ui/security.json (made by the desktop's local rules from
// synthetic messages, see apps/waftmail/src/app/security/demo.rs) stored with the open
// message, the card's buttons clicked, and the app's commands answered here. The native client
// draws the same states from the same values. Nothing here talks to a mail server or the
// network.
//
// `security-<tone>`: tone `safe`, `caution` or `danger`, then `-modal` (查看详情 / the pill
// pressed), `-spam` (这封移入垃圾 pressed: the confirmation) or `-consent` (AI set up, AI 复核
// pressed: the consent question). `security-checking` (the local check never answers),
// `security-hints` (the decision model's hints on a safe mail; `-modal` too), `security-pass`
// (a caution verdict whose sender domain verifies), `security-fail` (a safe verdict whose
// sender check failed before), `security-list` (the list's shields).
import { uiText } from "@/i18n";
import { checksFor } from "@/lib/senderChecks";
import { useWaftmailStore } from "@/store/useWaftmailStore";
import type { SecurityAnalysis, ThreadDetail } from "@/types/mail";
import fixture from "../fixtures/ui/security.json";

/** The conversations the list demo flags (`securityRisk`), as demo.rs's `LIST_RISKS`. */
const LIST_RISKS: Record<string, "danger" | "caution"> = { t09: "danger", t05: "caution", t13: "caution" };

let current = "";
let look = { language: "zh-CN", theme: "light" };

function parts(demo: string): { tone: string; step: string } {
  const rest = demo.slice("security-".length);
  const at = rest.indexOf("-");
  return at < 0 ? { tone: rest, step: "" } : { tone: rest.slice(0, at), step: rest.slice(at + 1) };
}

function verdict(tone: string): SecurityAnalysis | null {
  const fx = fixture as unknown as Record<"safe" | "caution" | "danger", SecurityAnalysis>;
  switch (tone) {
    case "safe": case "fail": case "hints": return fx.safe;
    case "caution": case "pass": return fx.caution;
    case "danger": return fx.danger;
    default: return null;
  }
}

/** Before the window renders: which demo, and for `security-fail` the earlier failed check. */
export function prepareSecurityDemo(
  demo: string,
  message: { id: string; accountId: string; bodyVersion: number; fromEmail: string; subject: string; rfcMessageId: string },
  options: { language: string; theme: string },
) {
  current = demo.startsWith("security-") ? demo : "";
  look = options;
  try {
    localStorage.removeItem("waftmail.aiReviewConsent");
  } catch {}
  // A fresh database's 阻止远程图片 (off), as the native sample has it. The main window never
  // asks get_settings outside Tauri, so the store would keep its own default (on) and block
  // the pictures a safe or caution verdict shows.
  if (current) useWaftmailStore.setState((s) => ({ settings: { ...s.settings, blockRemoteImages: false } }));
  if (current && parts(current).tone === "fail") {
    const key = JSON.stringify([message.id, message.bodyVersion, message.fromEmail, message.subject, message.rfcMessageId]);
    checksFor(message.id, message.accountId).auth = { key, result: "providerDmarcFail" };
  }
}

/** The list demo's `securityRisk` of a conversation. */
export function securityRiskFor(threadId: string): "danger" | "caution" | undefined {
  return current && parts(current).tone === "list" ? LIST_RISKS[threadId] : undefined;
}

/** The commands the security demos answer; `undefined` leaves the command to main-window.tsx. */
export function securityAnswer(command: string, args: Record<string, unknown>, detail: (threadId: string) => ThreadDetail | null): unknown {
  if (!current) return undefined;
  const { tone, step } = parts(current);
  const analysis = verdict(tone);
  switch (command) {
    // The settings a fresh database answers (阻止远程图片 off), as the native client's sample
    // has them: the main window's own answer keeps the store's defaults, which block pictures
    // until the saved value arrives. A safe or caution verdict then shows the pictures.
    case "get_settings":
      return { ...useWaftmailStore.getState().settings, blockRemoteImages: false, language: look.language, theme: look.theme };
    case "get_thread_detail": {
      if (!analysis) return undefined;
      const d = detail(String(args.threadId));
      return d && { ...d, messages: d.messages.map((m) => ({ ...m, securityAnalysis: { ...analysis, messageId: m.id } })) };
    }
    case "analyze_email_security":
      if (tone === "checking") return new Promise(() => {});
      return analysis ? { ...analysis, messageId: String(args.messageId) } : undefined;
    case "verify_sender_domain":
      return tone === "pass" ? "providerDmarcPass" : tone === "fail" ? "providerDmarcFail" : "unknown";
    case "get_decision_config":
      return tone === "hints"
        ? {
          enabled: true, provider: "custom", baseUrl: "http://127.0.0.1:8080/v1", model: "decision-model", protocol: "chat",
          reply: false, categories: false, sendCheck: false, phishing: true, hasApiKey: false,
        }
        : undefined;
    case "get_message_triage":
      return tone === "hints" ? { source: "model", phishing: { urgent: 0.82, credentials: 0.91, impersonation: 0.4 } } : undefined;
    case "get_ai_config":
      return step === "consent"
        ? { enabled: true, providerPreset: "deepseek", baseUrl: "https://api.deepseek.com/v1", model: "deepseek-flash", autoAnalyzePhishing: false, hasApiKey: true }
        : undefined;
    default:
      return undefined;
  }
}

function buttonWith(label: string): HTMLButtonElement | undefined {
  return Array.from(document.querySelectorAll<HTMLButtonElement>('[data-tour="reader"] button'))
    .find((el) => el.textContent?.trim().endsWith(label) || el.textContent?.includes(label));
}

/** The demo's presses, once the window is ready. */
export async function openSecurityDemo(demo: string) {
  const { step } = parts(demo);
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  if (step === "modal") {
    // The alert bar's 查看详情, or the pill (not the toolbar's 稍后提醒, also a dialog button).
    const pill = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-tour="reader"] button[aria-haspopup="dialog"]'))
      .find((b) => b.classList.contains("rounded-full") && b.classList.contains("text-[11px]"));
    (buttonWith(uiText("查看详情")) ?? pill)?.click();
  } else if (step === "spam") {
    buttonWith(uiText("这封移入垃圾"))?.click();
  } else if (step === "consent") {
    buttonWith(uiText("AI 复核"))?.click();
  }
  await pause(600);
}
