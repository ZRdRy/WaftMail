// The decision model and 待办事项 in the React window (`triage-…`, `todos…`, `todo-settings…`),
// reached as a person reaches them, with the backend's answers given here. The native client
// draws the same states from the same values (apps/waftmail/src/app/triage/demo.rs,
// app/todos/demo.rs, app/settings/decision/demo.rs). Nothing here talks to the network.
//
// - `triage-chips`: TypeSafe's decision model ready, the fixture's conversations sorted as
//   SAMPLE_TRIAGE says: the inbox's 待回复 and 分类 chips, the rows' badges, the reader's tag;
// - `triage-reply`, `triage-category`: 待回复, or 账单与订单, chosen;
// - `triage-dropdown`: the 分类 chip pressed; `triage-tag-menu`: the reader's tag pressed;
// - `triage-menu`: the first row's menu, down to 分类 and into its submenu;
// - `triage-compact`: 列表密度 紧凑单行;
// - `triage-settings[-state]`: AI 与安全 › 决策模型 (states as decision/demo.rs);
// - `todos[-state]`: 待办事项 (empty, filled, done, editing, typing, open);
// - `todo-settings[-noai]`: AI 模型 › 待办提取.
import type { InvokeArgs } from "@tauri-apps/api/core";
import { uiText } from "@/i18n";
import { useWaftmailStore } from "@/store/useWaftmailStore";

/** What the decision model concluded about each conversation (demo.rs `SAMPLE_TRIAGE`). */
const SAMPLE_TRIAGE: Record<string, [boolean, string]> = {
  t01: [false, "receipt"], t02: [false, "verification"], t03: [true, "people"], t04: [false, "notification"],
  t05: [false, "notification"], t06: [false, "receipt"], t07: [false, "receipt"], t08: [false, "receipt"],
  t09: [false, "notification"], t10: [false, "notification"], t11: [false, "newsletter"], t12: [true, "people"],
  t13: [false, "promotion"], t14: [false, "receipt"], t15: [false, "receipt"], t16: [true, "people"],
};

/** app/todos/demo.rs `SAMPLE_TODOS`. */
const SAMPLE_TODOS = [
  { id: "todo-1", messageId: null, threadId: null, sourceSubject: "", title: "整理 Q1 发布评审材料", dueOn: "2026-12-12", completed: false },
  { id: "todo-2", messageId: "t03-m1", threadId: "t03", sourceSubject: "Re: Q1 发布计划和评审时间", title: "确认 Q1 发布评审时间", dueOn: "2026-12-11", completed: false },
  { id: "todo-3", messageId: "t16-m1", threadId: "t16", sourceSubject: "Re: Re: Re: Migration window for the EU cluster", title: "Confirm the EU migration window", dueOn: null, completed: false },
  { id: "todo-4", messageId: "t12-m1", threadId: "t12", sourceSubject: "Photos from the coast trip", title: "Send Jordan the coast trip photos", dueOn: null, completed: false },
  { id: "todo-5", messageId: "t06-m1", threadId: "t06", sourceSubject: "Your Tidewater Shop order #TW-58213-0471", title: "Check the Tidewater order delivery", dueOn: null, completed: true },
  { id: "todo-6", messageId: null, threadId: null, sourceSubject: "", title: "续订域名", dueOn: "2026-12-08", completed: true },
];

const FRESH = {
  enabled: false, provider: "jev", baseUrl: "https://api.typesafe.ai/v1/systemone", model: "jev-latest",
  protocol: "systemone", reply: true, categories: true, sendCheck: true, phishing: true, hasApiKey: false,
};
const READY = { ...FRESH, enabled: true, hasApiKey: true };
const IDLE = { working: false, error: null, detail: null, failedAt: null, checkedAt: null, decided: 0 };
/** 2026-12-10 09:28 here (decision/demo.rs `checked_at`). */
const CHECKED_AT = new Date(2026, 11, 10, 9, 28).getTime();
const REFUSED = "决策模型请求失败 错误 (401): Incorrect API key provided";

/** Whether `demo` is one of these, and whether it shows the Settings dialog. */
export const isTriageDemo = (demo: string) => demo.startsWith("triage") || demo.startsWith("todo");
export const isTriageSettingsDemo = (demo: string) => demo.startsWith("triage-settings") || demo.startsWith("todo-settings");

function decisionConfig(demo: string) {
  if (demo.startsWith("todo")) return null;
  if (!demo.startsWith("triage-settings")) return READY;
  switch (demo.slice("triage-settings".length).replace(/^-/, "")) {
    case "": return FRESH;
    case "key": case "refused": return { ...READY, hasApiKey: false };
    case "custom":
      return { ...READY, provider: "custom", baseUrl: "http://localhost:11434/v1", model: "qwen3:4b", protocol: "chat", hasApiKey: false };
    default: return READY;
  }
}

function decisionStatus(demo: string) {
  switch (demo) {
    case "triage-settings-ready": return { ...IDLE, checkedAt: CHECKED_AT, decided: 12 };
    case "triage-settings-working": return { ...IDLE, working: true };
    case "triage-settings-failure":
      return { ...IDLE, error: "决策模型拒绝了 API 密钥，请更新密钥", detail: REFUSED, failedAt: CHECKED_AT };
    default: return IDLE;
  }
}

type Handler = (command: string, args?: InvokeArgs) => Promise<unknown>;

/** The backend's answers for these demos, around the harness's own (`inner`). */
export function triageIpc(demo: string, inner: Handler): Handler {
  if (!isTriageDemo(demo)) return inner;
  const sorted = demo.startsWith("triage") && !demo.startsWith("triage-settings");
  let todos = demo === "todos" || demo.startsWith("todo-settings") ? [] : SAMPLE_TODOS.map((t) => ({ ...t }));
  // What opening a conversation marked read, as the backend keeps it for the next list read.
  const read = new Set<string>();
  return async (command, args) => {
    const a = (args ?? {}) as Record<string, unknown>;
    if (command === "mutate_threads") {
      const req = (a.req ?? {}) as { threadIds?: string[]; action?: string };
      if (req.action === "read") for (const id of req.threadIds ?? []) read.add(id);
    }
    switch (command) {
      case "get_decision_config": return decisionConfig(demo);
      case "get_decision_status": return decisionStatus(demo);
      case "decision_backfill": return demo === "triage-settings-backfill";
      case "save_decision_config": {
        const { apiKey: _key, ...saved } = (a.req ?? {}) as Record<string, unknown>;
        return { ...saved, hasApiKey: (decisionConfig(demo) as { hasApiKey?: boolean } | null)?.hasApiKey ?? false };
      }
      case "test_decision_connection":
        return demo === "triage-settings-refused"
          ? { ok: false, message: REFUSED, detail: "", latencyMs: 0 }
          : { ok: true, message: "连接成功（模型：jev-latest）", detail: "", latencyMs: 0 };
      case "get_triage_counts": {
        const counts = { reply: 0, categories: {} as Record<string, number> };
        for (const [reply, category] of Object.values(SAMPLE_TRIAGE)) {
          if (reply) counts.reply += 1;
          counts.categories[category] = (counts.categories[category] ?? 0) + 1;
        }
        return counts;
      }
      case "list_mail_todos": return todos.filter((t) => !t.completed).concat(todos.filter((t) => t.completed));
      case "get_ai_config":
        if (demo.startsWith("todo-settings")) {
          const ready = demo === "todo-settings";
          return { enabled: ready, providerPreset: "deepseek", baseUrl: "https://api.deepseek.com/v1", model: "deepseek-flash", autoAnalyzePhishing: false, hasApiKey: ready };
        }
        break;
      case "add_mail_todo": {
        const id = `todo-${todos.length + 1}`;
        todos = [{ id, messageId: null, threadId: null, sourceSubject: "", title: String(a.title ?? ""), dueOn: null, completed: false }, ...todos];
        return id;
      }
    }
    const answer = await inner(command, args);
    if (command === "get_settings" && demo === "todo-settings") {
      return { ...(answer as object), autoExtractTodos: true, todoScanHours: 48 };
    }
    if (!sorted) return answer;
    const triage = (id: string) => ({ needsReply: SAMPLE_TRIAGE[id]?.[0] ?? false, triageCategory: SAMPLE_TRIAGE[id]?.[1] ?? null });
    if (command === "list_threads" && Array.isArray(answer)) {
      const filter = a.triage as string | null | undefined;
      return answer.map((s: { id: string; isUnread?: boolean }) => ({ ...s, ...triage(s.id), ...(read.has(s.id) ? { isUnread: false } : {}) }))
        .filter((s) => !filter || (filter === "reply" ? s.needsReply : s.triageCategory === filter));
    }
    if (command === "get_thread_detail" && answer && typeof answer === "object") {
      const detail = answer as { summary: { id: string } };
      return { ...detail, summary: { ...detail.summary, ...triage(detail.summary.id) } };
    }
    return answer;
  };
}

const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
const press = (target: EventTarget, key: string) =>
  target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
const pointerDown = (el: Element | null | undefined) =>
  el?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, pointerType: "mouse" }));
const buttons = (root: ParentNode = document) => [...root.querySelectorAll<HTMLButtonElement>("button")];

function type(input: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = input instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, "value")?.set?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

/** Opens what `--demo` opens in the native client. */
export async function openTriageDemo(demo: string) {
  const store = useWaftmailStore.getState();
  if (demo.startsWith("triage-settings")) {
    store.setSettingsOpen(true, "ai");
    await pause(900);
    buttons(document.querySelector("[role=dialog]") ?? document).find((b) => b.textContent?.trim() === uiText("决策模型"))?.click();
    await pause(700);
    if (demo === "triage-settings-refused") {
      const key = document.querySelector<HTMLInputElement>('[role=dialog] input[type="password"]');
      if (key) {
        type(key, "sk-demo-refused-key");
        await pause(100);
        press(key, "Enter");
      }
      await pause(600);
    }
    return;
  }
  if (demo.startsWith("todo-settings")) {
    store.setSettingsOpen(true, "aiTodos");
    await pause(900);
    if (demo === "todo-settings") {
      for (const example of ["只提取需要我本人去做的事", "忽略营销、订阅和系统通知"]) {
        buttons(document.querySelector("[role=dialog]") ?? document).find((b) => b.textContent?.includes(uiText(example)))?.click();
        await pause(150);
      }
      // Out of the 400 ms the rules wait before they are saved.
      await pause(600);
    }
    return;
  }
  if (demo.startsWith("todos")) {
    store.setViewMode("todos");
    await pause(700);
    const row = (id: string) => document.querySelectorAll<HTMLButtonElement>(`[data-todo="${id}"] button`);
    if (demo === "todos-done") document.querySelectorAll<HTMLButtonElement>("[data-mail-todos] button[aria-pressed]")[1]?.click();
    if (demo === "todos-editing") row("todo-1")[1]?.click();
    if (demo === "todos-open") row("todo-2")[1]?.click();
    if (demo === "todos-typing") {
      const input = document.querySelector<HTMLInputElement>("[data-mail-todos] input");
      if (input) {
        input.focus();
        type(input, "准备周五的复盘");
      }
    }
    await pause(900);
    return;
  }
  if (demo === "triage-reply") await store.setTriageFilter("reply");
  if (demo === "triage-category") await store.setTriageFilter("receipt");
  if (demo === "triage-compact") useWaftmailStore.setState((s) => ({ settings: { ...s.settings, listDensity: "list" } }));
  if (demo === "triage-dropdown") {
    pointerDown(buttons().find((b) => b.getAttribute("aria-haspopup") === "menu" && b.textContent?.includes(uiText("分类"))));
  }
  if (demo === "triage-tag-menu") pointerDown(document.querySelector("[data-triage-tag]"));
  if (demo === "triage-menu") {
    // As the "menu" demo: keys in the menu don't reach the list's shortcuts.
    document.addEventListener("keydown", (e) => {
      if ((e.target as Element | null)?.closest?.("[role=menu]")) e.stopPropagation();
    });
    const first = [...document.querySelectorAll<HTMLElement>("[data-thread-id] > [role=button]")]
      .sort((x, y) => x.getBoundingClientRect().top - y.getBoundingClientRect().top)[0];
    first?.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 420, clientY: 200, button: 2 }));
    await pause(300);
    const content = document.querySelector<HTMLElement>("[role=menu]");
    if (content) {
      const items = [...content.querySelectorAll<HTMLElement>("[role^=menuitem]")];
      const target = items.findIndex((el) => el.textContent?.trim() === uiText("分类"));
      for (let i = 0; i <= target; i++) {
        press(document.activeElement ?? content, "ArrowDown");
        await pause(30);
      }
      press(document.activeElement ?? content, "ArrowRight");
      await pause(300);
    }
  }
  await pause(900);
}
