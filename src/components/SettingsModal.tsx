import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { normalizeUiLanguage, UI_LANGUAGES } from "@/i18n/languages";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
  type ChangeEvent,
  type ClipboardEvent,
  type FocusEvent,
  type KeyboardEvent,
} from "react";
import { isTauri } from "@tauri-apps/api/core";
import { AnimatePresence, motion } from "motion/react";
import { ModalDialog } from "@/components/ModalDialog";
import {
  X,
  ChevronLeft,
  Sliders,
  Terminal,
  User,
  Users,
  Eye,
  PenLine,
  Sparkles,
  Languages,
  Keyboard,
  Info,
  Trash2,
  CheckCircle2,
  AlertCircle,
  KeyRound,
  RefreshCw,
  Pencil,
  Plus,
} from "lucide-react";
import { AgentAccessSettings } from "./AgentAccessSettings";
import { toast } from "sonner";
import { refreshSyncedAccountSettings, type SettingsTab, useWaftmailSelect, useWaftmailStore } from "@/store/useWaftmailStore";
import { PressButton } from "@/components/motion/PressButton";
import { DELETE_KEY, PRIMARY_MODIFIER } from "@/components/KeyCap";
import { AccountIcon } from "@/components/ProviderIcon";
import { NotificationPermissionRow } from "@/components/NotificationPermissionRow";
import { AiReplySettings } from "@/components/AiReplySettings";
import { DecisionSettings } from "@/components/DecisionSettings";
import { AI_PRESETS } from "@/lib/aiPresets";
import { KeyPageLink } from "@/components/KeyPageLink";
import { SlidingTabs } from "@/components/motion/SlidingTabs";
import {
  SETTINGS_CARD_CLASS,
  SettingsCard,
  SettingsNavRow,
  SettingsSelectRow,
  SettingsToggleRow,
} from "@/components/SettingsRows";
import { AiTodoSettings, TODO_SCAN_RANGES } from "@/components/AiTodoSettings";
import { aiReplyOf, startingTone } from "@/lib/aiReplyPresets";
import { isLocalService } from "@/lib/triage";
import { AccountPasswordForm } from "@/components/AccountPasswordForm";
import { WebDavSettings } from "@/components/WebDavSettings";
import { ContactSettings } from "@/components/ContactSettings";
import waftIcon from "@/assets/providers/waft.png";
import { EASE_APPLE, SPRING_SNAPPY } from "@/lib/motion";
import { api, type AccountProfileFields } from "@/lib/tauri";
import { syncRangeDays, syncRangeOptions, syncRangeValue } from "@/lib/syncRange";
import type { DesktopUpdater } from "@/hooks/useDesktopUpdater";
import { formatBytes } from "@/lib/emailSanitizer";
import {
  interfaceTranslationTarget,
  languageLabel,
  TRANSLATION_LANGUAGES,
  translationConfigRequest,
} from "@/lib/emailTranslator";
import { cn } from "@/lib/cn";
import { mailboxGroups, mailboxName } from "@/lib/mailboxOrganization";
import type {
  Account,
  AiProviderConfig,
  AiTestResult,
  SaveAiConfigRequest,
  SaveTranslationConfigRequest,
  TranslationConfig,
  TranslationTestResult,
} from "@/types/mail";
import { MACHINE_TEXT } from "@/lib/machineText";

function AccountStoragePanel({ accounts, days }: { accounts: Account[]; days?: number | null }) {
  const eligible = accounts.filter((account) => account.provider !== "demo" && !account.serverConfig.pop3
    && !(account.authMethod === "oauth" && (account.provider === "gmail" || account.provider === "outlook")));
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState<string>();
  const [info, setInfo] = useState<{ id: string; value: Awaited<ReturnType<typeof api.localStorageInfo>> }>();
  const [confirm, setConfirm] = useState<"attachments" | "bodies">();
  const [busy, setBusy] = useState(false);
  const accountId = eligible.find((account) => account.id === selected)?.id ?? eligible[0]?.id;
  const storage = info?.id === accountId ? info?.value : undefined;

  useEffect(() => {
    if (!open || !accountId) return;
    let cancelled = false;
    api.localStorageInfo(accountId).then((value) => {
      if (!cancelled) setInfo({ id: accountId, value });
    }).catch((error) => {
      if (!cancelled) toast.error(uiDiagnostic(error));
    });
    return () => { cancelled = true; };
  }, [accountId, days, open]);

  if (!accountId) return null;
  const clear = async () => {
    if (!confirm || busy) return;
    setBusy(true);
    try {
      const result = await api.clearLocalStorage(accountId, confirm === "bodies");
      setConfirm(undefined);
      if (result.reclaimedBytes > 0) {
        toast.success(uiText("已释放 {0} 本地空间", formatBytes(result.reclaimedBytes)));
      } else if (result.attachments + result.bodies === 0) {
        toast.info(uiText("当前没有可清理的本地副本"));
      } else {
        toast.success(uiText("已清理本地内容，数据库空间可供复用"));
      }
      setInfo({ id: accountId, value: await api.localStorageInfo(accountId) });
    } catch (error) {
      toast.error(uiDiagnostic(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <SettingsCard>
      <div className="flex items-center justify-between gap-3 px-4 py-2.5">
        <span className="text-[12.5px] text-[var(--waftmail-ink)]">{uiText("本地存储")}</span>
        <PressButton size="sm" disabled={busy} aria-expanded={open} onClick={() => {
          setOpen(!open);
          setConfirm(undefined);
        }}>
          {open ? uiText("收起") : uiText("管理")}
        </PressButton>
      </div>
      {open && (
        <div className="border-t border-[var(--waftmail-border-subtle)]">
          {eligible.length > 1 && (
            <SettingsSelectRow title={uiText("账号")} value={accountId}
              options={eligible.map((account) => ({ value: account.id, label: account.email }))}
              onChange={(id) => {
                if (busy) return;
                setConfirm(undefined);
                setSelected(id);
              }}
            />
          )}
          <div className="space-y-2 px-4 py-2.5 text-[12px] text-[var(--waftmail-ink-2)]">
            <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
              <span>{uiText("附件缓存")} {storage ? formatBytes(storage.attachmentBytes) : "…"}</span>
              <PressButton size="sm" disabled={busy || !storage?.attachmentBytes}
                onClick={() => setConfirm("attachments")}>{uiText("清理附件缓存")}</PressButton>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
              <span>{uiText("同步范围外的正文")} {storage && days ? formatBytes(storage.olderBodyBytes) : ""}</span>
              <PressButton size="sm" disabled={busy || !((days && storage?.olderBodies) || storage?.reclaimableDbBytes)}
                onClick={() => setConfirm("bodies")}>{uiText("清理旧邮件正文")}</PressButton>
            </div>
            {!days && <p>{uiText("选择有限的同步范围后可清理旧邮件正文")}</p>}
            {confirm && (
              <div className="space-y-2 rounded-lg border border-[var(--waftmail-border-subtle)] p-2.5">
                <p>{confirm === "attachments"
                  ? uiText("清理已核实可重新下载的附件。再次打开时需联网。")
                  : uiText("保留邮件列表和主题搜索。再次打开正文时需联网。")}</p>
                <div className="flex flex-wrap gap-2">
                  <PressButton size="sm" disabled={busy} onClick={() => setConfirm(undefined)}>
                    {uiText("取消")}
                  </PressButton>
                  <PressButton size="sm" variant="danger" disabled={busy} onClick={() => void clear()}>
                    {busy ? uiText("清理中…") : uiText("确认清理")}
                  </PressButton>
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </SettingsCard>
  );
}

type NavId =
  | "general"
  | "accounts"
  | "contacts"
  | "reading"
  | "compose"
  | "ai"
  | "translation"
  | "shortcuts"
  | "agent"
  | "about";


/** macOS keeps a running app in the Dock; elsewhere a closed window goes to the tray. */
const USES_DOCK = typeof navigator !== "undefined" && /^Mac/i.test(navigator.platform);

type AiDetail = "reply" | "todos";

/** A feature's page slides in from the right; going back, the AI page slides in from the left. */
const AI_PAGE = {
  enter: (direction: number) => ({ opacity: 0, x: direction * 22 }),
  shown: { opacity: 1, x: 0, transition: { duration: 0.24, ease: EASE_APPLE } },
  leave: (direction: number) => ({
    opacity: 0,
    x: direction * -14,
    transition: { duration: 0.12, ease: EASE_APPLE },
  }),
};

/**
 * Once a page is on screen, scroll to where it should start: a feature's page at its top, the AI page
 * where it was left. Someone moving by keyboard lands on the back button, or on the row they came from.
 */
function PageArrival({
  area,
  scroll,
  focus,
}: {
  area: RefObject<HTMLDivElement | null>;
  scroll: RefObject<number | null>;
  focus: RefObject<string | null>;
}) {
  useLayoutEffect(() => {
    const top = scroll.current;
    const target = focus.current;
    scroll.current = null;
    focus.current = null;
    const box = area.current;
    if (top === null || !box) return; // Not a move between the AI pages.
    box.scrollTop = top;
    const into = target ? box.querySelector<HTMLElement>(target) : null;
    if (into) into.focus({ preventScroll: true });
    // The focused control left with the old page: keep focus on this page, not on the whole window.
    else if (!document.activeElement || document.activeElement === document.body)
      box.querySelector<HTMLElement>("[data-ai-page]")?.focus({ preventScroll: true });
  }, [area, scroll, focus]);
  return null;
}

function normalizeTab(t: SettingsTab): NavId {
  if (t === "privacy") return "reading";
  if (t === "aiReply" || t === "aiTodos") return "ai";
  if (
    t === "general" ||
    t === "accounts" ||
    t === "contacts" ||
    t === "reading" ||
    t === "compose" ||
    t === "ai" ||
    t === "translation" ||
    t === "shortcuts" ||
    t === "about"
  ) {
    return t;
  }
  return "general";
}

type TranslationField =
  | "deeplEndpoint"
  | "microsoftRegion"
  | "customBaseUrl"
  | "customModel"
  | "apiKey";

interface TranslationFieldNote {
  field: TranslationField;
  provider: string;
  state: "working" | "ok" | "error";
  message: string;
  latencyMs?: number;
  /** A key the service check rejected; it can still be kept, for example while offline. */
  unverifiedKey?: string;
}

const TRANSLATION_INPUT_CLASS =
  "w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]";

/** Enter saves a field right away and keeps the cursor in it. */
function onEnter(commit: (value: string) => void) {
  return (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") commit(event.currentTarget.value);
  };
}

function TranslationFieldStatus({
  note,
  field,
  provider,
  onKeepKey,
}: {
  note: TranslationFieldNote | null;
  field: TranslationField;
  provider: string;
  onKeepKey?: (key: string) => void;
}) {
  if (!note || note.field !== field || note.provider !== provider) return null;
  const unverifiedKey = note.unverifiedKey;
  return (
    <div
      className={cn(
        "flex items-start gap-1.5 pt-0.5 text-[11px] leading-snug",
        note.state === "ok" && "text-[var(--waftmail-green)]",
        note.state === "error" && "text-[var(--waftmail-red)]",
        note.state === "working" && "text-[var(--waftmail-ink-3)]"
      )}
    >
      {note.state === "ok" ? (
        <CheckCircle2 className="w-3 h-3 mt-px shrink-0" />
      ) : note.state === "error" ? (
        <AlertCircle className="w-3 h-3 mt-px shrink-0" />
      ) : (
        <RefreshCw className="w-3 h-3 mt-px shrink-0 animate-spin" />
      )}
      <span className="min-w-0 break-words">{note.message}</span>
      {note.latencyMs ? (
        <span className="shrink-0 tabular-nums opacity-80">{note.latencyMs}ms</span>
      ) : null}
      {unverifiedKey && onKeepKey && (
        <button
          type="button"
          onClick={() => onKeepKey(unverifiedKey)}
          className="shrink-0 font-medium text-[var(--waftmail-accent-text)] hover:underline cursor-default"
        >
          {uiText("仍然保存")}
        </button>
      )}
    </div>
  );
}

/** Every option saves when it changes; typed fields save on blur, keys after a check. */
function TranslationSettings({ onOpenAi }: { onOpenAi: () => void }) {
  const locale = useUiLanguage();
  const { aiConfig, translationConfig, setTranslationConfig, setSettingsOpen } =
    useWaftmailSelect("aiConfig", "translationConfig", "setTranslationConfig", "setSettingsOpen");
  const [provider, setProvider] = useState(translationConfig?.provider || "google");
  const [targetLanguage, setTargetLanguage] = useState(translationConfig?.targetLanguage ?? "");
  const [autoMode, setAutoMode] = useState(translationConfig?.autoTranslate || "manual");
  const [deeplEndpoint, setDeeplEndpoint] = useState(translationConfig?.deeplEndpoint ?? "");
  const [msRegion, setMsRegion] = useState(translationConfig?.microsoftRegion || "global");
  const [customUrl, setCustomUrl] = useState(translationConfig?.customBaseUrl ?? "");
  const [customModel, setCustomModel] = useState(translationConfig?.customModel ?? "");
  const [keyInput, setKeyInput] = useState("");
  const [note, setNote] = useState<TranslationFieldNote | null>(null);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<TranslationTestResult | null>(null);
  const [clearingCache, setClearingCache] = useState(false);
  const writes = useRef<Promise<unknown>>(Promise.resolve());
  const touched = useRef(false);
  const mounted = useRef(true);
  const lastKey = useRef("");

  const showChoices = (cfg: TranslationConfig) => {
    setProvider(cfg.provider || "google");
    setTargetLanguage(cfg.targetLanguage ?? "");
    setAutoMode(cfg.autoTranslate || "manual");
  };

  useEffect(() => {
    let active = true;
    void api.getTranslationConfig().then((cfg) => {
      setTranslationConfig(cfg);
      if (!active || touched.current) return;
      showChoices(cfg);
      setDeeplEndpoint(cfg.deeplEndpoint || "");
      setMsRegion(cfg.microsoftRegion || "global");
      setCustomUrl(cfg.customBaseUrl || "");
      setCustomModel(cfg.customModel || "");
    }).catch(() => {});
    return () => { active = false; };
  }, [setTranslationConfig]);

  // Saves run one after another, each on top of the configuration saved before it.
  const enqueue = <T,>(job: () => Promise<T>): Promise<T> => {
    const run = writes.current.then(job);
    writes.current = run.catch(() => undefined);
    return run;
  };
  const savedConfig = async () =>
    useWaftmailStore.getState().translationConfig ?? (await api.getTranslationConfig());
  const save = (change: Partial<SaveTranslationConfigRequest>) =>
    enqueue(async () => {
      const cfg = await api.saveTranslationConfig(translationConfigRequest(await savedConfig(), change));
      setTranslationConfig(cfg);
      return cfg;
    });
  const showNote = (next: TranslationFieldNote | null) => {
    if (mounted.current) setNote(next);
  };

  const choose = (change: Partial<SaveTranslationConfigRequest>) => {
    touched.current = true;
    void save(change).catch((e) => {
      toast.error(uiDiagnostic(e));
      const cfg = useWaftmailStore.getState().translationConfig;
      if (cfg && mounted.current) showChoices(cfg);
    });
  };

  const commitField = (field: Exclude<TranslationField, "apiKey">, raw: string, shownFor = provider) => {
    const value = field === "microsoftRegion" ? raw.trim() || "global" : raw.trim();
    void enqueue(async () => {
      const cfg = await savedConfig();
      if ((cfg[field] ?? "") === value) return false;
      touched.current = true;
      showNote({ field, provider: shownFor, state: "working", message: uiText("正在保存…") });
      const change = { [field]: value } as Partial<SaveTranslationConfigRequest>;
      setTranslationConfig(await api.saveTranslationConfig(translationConfigRequest(cfg, change)));
      return true;
    }).then((changed) => {
      if (changed) showNote({ field, provider: shownFor, state: "ok", message: uiText("已保存") });
    }).catch((e) => {
      if (mounted.current) {
        setNote({ field, provider: shownFor, state: "error", message: uiDiagnostic(e) });
      } else {
        toast.error(uiDiagnostic(e));
      }
    });
  };

  // A pasted or entered key is tried against the service first, so a typo never replaces a
  // working key. Custom models are checked once their address and model name are saved.
  const commitKey = (raw: string, keepUnverified = false, shownFor = provider) => {
    const key = raw.trim();
    if (!key || (!keepUnverified && key === lastKey.current)) return;
    lastKey.current = key;
    showNote({
      field: "apiKey",
      provider: shownFor,
      state: "working",
      message: keepUnverified ? uiText("正在保存…") : uiText("正在验证密钥…"),
    });
    const reject = (message: string) => {
      if (mounted.current) {
        setNote({ field: "apiKey", provider: shownFor, state: "error", message, unverifiedKey: key });
      } else {
        toast.error(message, {
          action: { label: uiText("翻译设置"), onClick: () => setSettingsOpen(true, "translation") },
        });
      }
    };
    void enqueue(async () => {
      const cfg = await savedConfig();
      const request = translationConfigRequest(cfg, { apiKey: key });
      const checkable =
        cfg.provider !== "custom_llm" || Boolean(cfg.customBaseUrl.trim() && cfg.customModel.trim());
      const check = keepUnverified || !checkable ? null : await api.testTranslationConfig(request);
      if (check && !check.ok) return check;
      setTranslationConfig(await api.saveTranslationConfig(request));
      return check ?? true;
    }).then((result) => {
      if (result !== true && !result.ok) {
        reject(uiDiagnostic(result.message));
        return;
      }
      if (mounted.current) setKeyInput((current) => (current.trim() === key ? "" : current));
      showNote({
        field: "apiKey",
        provider: shownFor,
        state: "ok",
        message: result === true ? uiText("密钥已保存") : uiText("密钥有效，已保存"),
        latencyMs: result === true ? undefined : result.latencyMs,
      });
    }).catch((e) => reject(uiDiagnostic(e)));
  };

  // Leaving the tab or closing settings keeps whatever was typed but not yet confirmed.
  const pending = useRef({ deeplEndpoint, msRegion, customUrl, customModel, keyInput, provider });
  pending.current = { deeplEndpoint, msRegion, customUrl, customModel, keyInput, provider };
  const flush = useRef(() => {});
  flush.current = () => {
    const typed = pending.current;
    commitField("deeplEndpoint", typed.deeplEndpoint, typed.provider);
    commitField("microsoftRegion", typed.msRegion, typed.provider);
    commitField("customBaseUrl", typed.customUrl, typed.provider);
    commitField("customModel", typed.customModel, typed.provider);
    if (typed.keyInput.trim()) commitKey(typed.keyInput, false, typed.provider);
  };
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      flush.current();
    };
  }, []);

  const clearKey = () => {
    lastKey.current = "";
    setKeyInput("");
    setNote(null);
    void save({ apiKey: "" })
      .then(() => toast.success(uiText("已清除翻译服务 API Key")))
      .catch((e) => toast.error(uiDiagnostic(e)));
  };

  const testNow = () => {
    setTesting(true);
    setTestResult(null);
    const key = keyInput.trim() || null;
    void enqueue(async () =>
      api.testTranslationConfig(translationConfigRequest(await savedConfig(), { apiKey: key }))
    )
      .then((result) => { if (mounted.current) setTestResult(result); })
      .catch((e) => {
        if (mounted.current) {
          setTestResult({ ok: false, translatedSample: "", message: String(e), latencyMs: 0 });
        }
      })
      .finally(() => { if (mounted.current) setTesting(false); });
  };

  const hasSavedKey = translationConfig?.provider === provider && translationConfig.hasApiKey;
  const keyInputProps = {
    type: "password",
    autoComplete: "off",
    spellCheck: false,
    value: keyInput,
    onChange: (e: ChangeEvent<HTMLInputElement>) => setKeyInput(e.target.value),
    onBlur: (e: FocusEvent<HTMLInputElement>) => commitKey(e.currentTarget.value),
    onPaste: (e: ClipboardEvent<HTMLInputElement>) => {
      const input = e.currentTarget;
      window.setTimeout(() => commitKey(input.value));
    },
    onKeyDown: onEnter((value) => commitKey(value)),
    className: TRANSLATION_INPUT_CLASS,
  };
  const keyStatus = (
    <TranslationFieldStatus
      note={note}
      field="apiKey"
      provider={provider}
      onKeepKey={(key) => commitKey(key, true)}
    />
  );
  const clearKeyButton = hasSavedKey && (
    <button
      type="button"
      onClick={clearKey}
      className="text-[11px] text-[var(--waftmail-red)] hover:underline cursor-default"
    >
      {uiText("清除密钥")}
    </button>
  );
  const fieldStatus = (field: TranslationField) => (
    <TranslationFieldStatus note={note} field={field} provider={provider} />
  );

  return (
    <>
      <SettingsCard>
        <SettingsSelectRow
          title={uiText("默认翻译为")}
          description={uiText("点击工具栏「翻译」按钮或按 T 时使用的默认目标语言")}
          value={targetLanguage === "auto" ? "" : targetLanguage}
          onChange={(value) => {
            setTargetLanguage(value);
            choose({ targetLanguage: value });
          }}
          options={[
            {
              value: "",
              label: uiText(
                "跟随界面语言（{0}）",
                languageLabel(interfaceTranslationTarget(locale))
              ),
            },
            ...TRANSLATION_LANGUAGES.map((l) => ({
              value: l.code,
              label: languageLabel(l.code),
            })),
          ]}
        />
        <SettingsSelectRow
          title={uiText("自动翻译策略")}
          description={uiText("仅对非垃圾邮件且正文与目标语言不同的邮件生效")}
          value={autoMode}
          onChange={(value) => {
            setAutoMode(value);
            choose({ autoTranslate: value });
          }}
          options={[
            { value: "manual", label: uiText("仅手动点击翻译") },
            { value: "always", label: uiText("自动翻译外语邮件") },
          ]}
        />
      </SettingsCard>

      <SettingsCard>
        <SettingsSelectRow
          title={uiText("翻译引擎")}
          description={uiText("保留邮件原有排版、链接与图片位置；密钥由本机系统加密保存")}
          value={provider}
          onChange={(value) => {
            setProvider(value);
            setKeyInput("");
            setTestResult(null);
            setNote(null);
            lastKey.current = "";
            choose({ provider: value });
          }}
          options={[
            {
              value: "google",
              label: uiText("Google 翻译（免配置 · 免费）"),
            },
            {
              value: "ai",
              label: uiText("复用当前「AI 助手」（术语更自然）"),
            },
            { value: "deepl", label: uiText("DeepL API（需 API Key）") },
            {
              value: "microsoft",
              label: uiText("微软翻译 Azure Translator"),
            },
            {
              value: "custom_llm",
              label: uiText("自定义 OpenAI 兼容模型"),
            },
          ]}
        />

        <div className="px-4 py-3.5 space-y-3">
          {provider === "google" && (
            <div className="rounded-[10px] bg-[var(--waftmail-settings-bg)] px-3 py-2.5 text-[12px] text-[var(--waftmail-ink-2)] leading-relaxed">
              {uiText("客户端自动按段落与内联标签占位符切分邮件正文，直连 Google 翻译，翻译后原位还原链接、加粗与图片，无需填写任何密钥。")}
            </div>
          )}

          {provider === "ai" && (
            <div className="rounded-[10px] bg-[var(--waftmail-settings-bg)] px-3 py-2.5 flex items-center justify-between gap-3 text-[12px]">
              <div className="text-[var(--waftmail-ink-2)] min-w-0">
                {aiConfig?.enabled ? (
                  <span>
                    {uiText("当前复用模型：")}
                    <strong className="text-[var(--waftmail-ink)] font-medium">
                      {aiConfig.model}
                    </strong>
                  </span>
                ) : (
                  <span className="text-[var(--waftmail-amber)]">
                    {uiText("尚未在「AI 与安全」中启用并配置模型")}
                  </span>
                )}
              </div>
              <PressButton size="sm" onClick={onOpenAi}>
                {uiText("前往配置 AI")}
              </PressButton>
            </div>
          )}

          {provider === "deepl" && (
            <div className="space-y-3">
              <div className="space-y-1">
                <div className="flex items-center justify-between">
                  <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                    {uiText("DeepL 认证密钥")}
                  </label>
                  {clearKeyButton}
                </div>
                <input
                  {...keyInputProps}
                  placeholder={
                    hasSavedKey
                      ? uiText("••••••••（已保存）")
                      : uiText("填写 Free (:fx) 或 Pro Auth Key")
                  }
                />
                {keyStatus}
              </div>
              <div className="space-y-1">
                <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                  {uiText("自定义接口地址（可选，留空自动识别 Free / Pro）")}
                </label>
                <input {...MACHINE_TEXT}
                  value={deeplEndpoint}
                  onChange={(e) => setDeeplEndpoint(e.target.value)}
                  onBlur={(e) => commitField("deeplEndpoint", e.currentTarget.value)}
                  onKeyDown={onEnter((value) => commitField("deeplEndpoint", value))}
                  placeholder="https://api-free.deepl.com/v2/translate"
                  className={TRANSLATION_INPUT_CLASS}
                />
                {fieldStatus("deeplEndpoint")}
              </div>
            </div>
          )}

          {provider === "microsoft" && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <div className="space-y-1">
                <div className="flex items-center justify-between">
                  <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                    {uiText("订阅密钥")}
                  </label>
                  {clearKeyButton}
                </div>
                <input
                  {...keyInputProps}
                  placeholder={
                    hasSavedKey ? uiText("••••••••（已保存）") : "Azure Translator Key"
                  }
                />
                {keyStatus}
              </div>
              <div className="space-y-1">
                <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                  {uiText("区域 Region（全局填 global）")}
                </label>
                <input {...MACHINE_TEXT}
                  value={msRegion}
                  onChange={(e) => setMsRegion(e.target.value)}
                  onBlur={(e) => commitField("microsoftRegion", e.currentTarget.value)}
                  onKeyDown={onEnter((value) => commitField("microsoftRegion", value))}
                  placeholder="global / eastasia"
                  className={TRANSLATION_INPUT_CLASS}
                />
                {fieldStatus("microsoftRegion")}
              </div>
            </div>
          )}

          {provider === "custom_llm" && (
            <div className="space-y-3">
              <div className="space-y-1">
                <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                  {uiText("API Base URL（OpenAI 兼容接口）")}
                </label>
                <input {...MACHINE_TEXT}
                  value={customUrl}
                  onChange={(e) => setCustomUrl(e.target.value)}
                  onBlur={(e) => commitField("customBaseUrl", e.currentTarget.value)}
                  onKeyDown={onEnter((value) => commitField("customBaseUrl", value))}
                  placeholder="https://api.deepseek.com/v1"
                  className={TRANSLATION_INPUT_CLASS}
                />
                {fieldStatus("customBaseUrl")}
              </div>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <div className="space-y-1">
                  <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                    {uiText("模型名称")}
                  </label>
                  <input {...MACHINE_TEXT}
                    value={customModel}
                    onChange={(e) => setCustomModel(e.target.value)}
                    onBlur={(e) => commitField("customModel", e.currentTarget.value)}
                    onKeyDown={onEnter((value) => commitField("customModel", value))}
                    placeholder="deepseek-flash / qwen3.5:9b"
                    className={TRANSLATION_INPUT_CLASS}
                  />
                  {fieldStatus("customModel")}
                </div>
                <div className="space-y-1">
                  <div className="flex items-center justify-between">
                    <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                      {uiText("API 密钥")}
                    </label>
                    {clearKeyButton}
                  </div>
                  <input
                    {...keyInputProps}
                    placeholder={
                      hasSavedKey ? uiText("••••••••（已保存）") : uiText("本地模型可留空")
                    }
                  />
                  {keyStatus}
                </div>
              </div>
            </div>
          )}

          {testResult && (
            <div
              className={cn(
                "rounded-[8px] px-3 py-2 text-[11.5px] space-y-1",
                testResult.ok
                  ? "bg-[rgba(22,163,74,0.1)] text-[var(--waftmail-green)]"
                  : "bg-[rgba(220,38,38,0.1)] text-[var(--waftmail-red)]"
              )}
            >
              <div className="flex items-center gap-2">
                {testResult.ok ? (
                  <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                ) : (
                  <AlertCircle className="w-3.5 h-3.5 shrink-0" />
                )}
                <span className="flex-1 truncate font-medium">
                  {uiDiagnostic(testResult.message)}
                </span>
                {testResult.latencyMs > 0 && (
                  <span className="tabular-nums opacity-80">{testResult.latencyMs}ms</span>
                )}
              </div>
              {testResult.ok && testResult.translatedSample && (
                <div className="text-[var(--waftmail-ink-2)] pl-5">
                  {uiText("试译结果：{0}", testResult.translatedSample)}
                </div>
              )}
            </div>
          )}

          <div className="flex items-center justify-end gap-2 pt-0.5">
            <PressButton variant="subtle" size="sm" disabled={testing} onClick={testNow}>
              {testing ? uiText("测试中…") : uiText("测试翻译")}
            </PressButton>
          </div>
        </div>
      </SettingsCard>

      <SettingsCard>
        <div className="flex items-center justify-between gap-4 px-4 py-3 min-h-[46px]">
          <div className="min-w-0">
            <div className="text-[13px] text-[var(--waftmail-ink)]">
              {uiText("本地翻译缓存")}
            </div>
            <div className="text-[11px] text-[var(--waftmail-ink-3)] mt-0.5">
              {uiText("译文保存在本地 SQLite（30 天自动过期，上限 1 万条），切换回原文零延迟")}
            </div>
          </div>
          <PressButton
            size="sm"
            className="shrink-0 whitespace-nowrap"
            disabled={clearingCache}
            onClick={async () => {
              setClearingCache(true);
              try {
                const count = await api.clearTranslationCache();
                toast.success(
                  count > 0
                    ? uiText("已清除 {0} 条翻译缓存", count)
                    : uiText("暂无本地翻译缓存")
                );
              } catch (e) {
                toast.error(uiDiagnostic(e));
              } finally {
                setClearingCache(false);
              }
            }}
          >
            {clearingCache ? uiText("清理中…") : uiText("清除缓存")}
          </PressButton>
        </div>
      </SettingsCard>
    </>
  );
}

export function SettingsModal({ updater }: { updater: DesktopUpdater }) {
  const locale = useUiLanguage();
  const {
    settingsOpen,
    settingsTab,
    setSettingsOpen,
    settings,
    updateSettings,
    aiConfig,
    setAiConfig,
    decisionConfig,
    accounts,
    syncNow,
    refreshAll,
    setAddAccountOpen,
    reauthorizingId,
    reauthorizeAccount,
  } = useWaftmailSelect(
    "settingsOpen",
    "settingsTab",
    "setSettingsOpen",
    "settings",
    "updateSettings",
    "aiConfig",
    "setAiConfig",
    "decisionConfig",
    "accounts",
    "syncNow",
    "refreshAll",
    "setAddAccountOpen",
    "reauthorizingId",
    "reauthorizeAccount"
  );
  // Lightweight mode: Waft in the macOS menu bar instead of the Dock.
  const inMenuBar = USES_DOCK && isTauri() && Boolean(settings.menuBarMode);

  const [tab, setTab] = useState<NavId>(() => normalizeTab(settingsTab));
  // Whether the menu bar has room for the icon; without it Waft keeps its Dock icon.
  const [menuBarRoom, setMenuBarRoom] = useState<boolean | null>(null);
  useEffect(() => {
    if (!settingsOpen || !inMenuBar || tab !== "general") {
      setMenuBarRoom(null);
      return;
    }
    let live = true;
    const check = () => {
      void api.menuBarIconInView().then((room) => {
        if (live) setMenuBarRoom(room);
      }).catch(() => {});
    };
    // macOS places a new item a moment after it appears; look again when Waft comes back
    // to the front, after the user may have rearranged the menu bar.
    const timer = window.setTimeout(check, 900);
    window.addEventListener("focus", check);
    return () => {
      live = false;
      window.clearTimeout(timer);
      window.removeEventListener("focus", check);
    };
  }, [settingsOpen, inMenuBar, tab]);
  const iconInMenuBar = inMenuBar && menuBarRoom !== false;
  // A longer range has older mail to fetch: sync now rather than at the next round.
  const changeSyncRange = async (days: number | null) => {
    await updateSettings({ syncWindowDays: days });
    void api.syncAccount(null).catch(() => undefined);
  };
  const [allowedSenders, setAllowedSenders] = useState<string[]>([]);
  const [cacheStats, setCacheStats] = useState<[number, number]>([0, 0]);
  const [removal, setRemoval] = useState<{
    id: string;
    counts: [number, number, number];
  } | null>(null);
  const [reviewOps, setReviewOps] = useState<
    Awaited<ReturnType<typeof api.reviewSyncOps>>
  >([]);
  const reviewStatus = useWaftmailStore((state) =>
    settingsOpen && tab === "accounts"
      ? Object.values(state.syncStatus)
          .filter((status) => status.state !== "syncing" && status.state !== "writing")
          .map((status) => [status.accountId, status.state, status.pendingOpsCount, status.detail].join("|"))
          .join("\n")
      : ""
  );
  useEffect(() => {
    if (!settingsOpen || tab !== "accounts") return;
    let active = true;
    api
      .reviewSyncOps()
      .then((items) => {
        if (active) setReviewOps(items);
      })
      .catch((e) => {
        if (active) toast.error(uiDiagnostic(e));
      });
    return () => {
      active = false;
    };
  }, [settingsOpen, tab, accounts, reviewStatus]);
  const [removing, setRemoving] = useState(false);
  const [editingAccId, setEditingAccId] = useState<string | null>(null);
  const [passwordAccId, setPasswordAccId] = useState<string | null>(null);
  const [editDisplayName, setEditDisplayName] = useState("");
  const [editAlias, setEditAlias] = useState("");
  const [editGroup, setEditGroup] = useState("");
  const editOriginal = useRef<AccountProfileFields | null>(null);
  const [profileSaving, setProfileSaving] = useState(false);
  const [editSignature, setEditSignature] = useState("");

  // Compose signature dedicated editor state
  const [sigAccId, setSigAccId] = useState<string>("");
  const [sigDisplayName, setSigDisplayName] = useState("");
  const [sigBody, setSigBody] = useState("");
  const [sigSaving, setSigSaving] = useState(false);
  const sigOriginal = useRef<(AccountProfileFields & { id: string }) | null>(null);

  // The AI page holds two services with a switch each: the chat model and the decision model.
  const [aiPane, setAiPane] = useState<"assistant" | "decision">("assistant");
  // Each AI feature is one row on the AI page; its settings open on a page of their own.
  const [aiDetail, setAiDetail] = useState<AiDetail | null>(null);
  const scrollArea = useRef<HTMLDivElement>(null);
  const aiPageScroll = useRef(0);
  const pendingScroll = useRef<number | null>(null);
  const pendingFocus = useRef<string | null>(null);
  const replySummary = () => {
    const prefs = aiReplyOf(settings);
    const tone = startingTone(prefs);
    const replies = uiText("{0} 个快捷回复", prefs.quickReplies.length);
    return tone ? replies + " · " + uiText("默认语气：{0}", tone.label || uiText("未命名")) : replies;
  };
  const todoSummary = () => {
    const range = TODO_SCAN_RANGES.find((r) => r.value === String(settings.todoScanHours));
    const when = settings.autoExtractTodos
      ? uiText("自动提取{0}的来信", range ? uiText(range.label) : "")
      : uiText("只在手动提取时");
    return when + " · " + (settings.todoRules?.trim() ? uiText("已自定义规则") : uiText("默认规则"));
  };
  // A click from the keyboard has no pointer presses: `event.detail` is 0.
  const openAiDetail = (detail: AiDetail, byKeyboard: boolean) => {
    aiPageScroll.current = scrollArea.current?.scrollTop ?? 0;
    pendingScroll.current = 0;
    pendingFocus.current = byKeyboard ? "[data-settings-back]" : null;
    setAiDetail(detail);
  };
  const closeAiDetail = (byKeyboard: boolean, top = aiPageScroll.current) => {
    pendingScroll.current = top;
    pendingFocus.current = byKeyboard && aiDetail ? `[data-ai-feature=${aiDetail}]` : null;
    setAiDetail(null);
  };

  // AI configuration draft state
  const [aiEnabled, setAiEnabled] = useState(false);
  const [aiPreset, setAiPreset] = useState("deepseek");
  const [aiBaseUrl, setAiBaseUrl] = useState("https://api.deepseek.com/v1");
  const [aiModel, setAiModel] = useState("deepseek-flash");
  const [aiAutoPhishing, setAiAutoPhishing] = useState(false);
  const [aiExtraBody, setAiExtraBody] = useState("");
  const [aiThinking, setAiThinking] = useState(false);
  const aiProviders = useRef<Record<string, AiProviderConfig>>({});
  const aiWrites = useRef<Promise<unknown>>(Promise.resolve());
  const aiProbe = useRef(0);
  const lastTestedKey = useRef("");
  const invalidateProbe = () => {
    aiProbe.current++;
    lastTestedKey.current = "";
    setAiTesting(false);
    setAiTestResult(null);
  };
  const [aiKeyInput, setAiKeyInput] = useState("");
  const [aiSaving, setAiSaving] = useState(false);
  const [aiTesting, setAiTesting] = useState(false);
  const [aiTestResult, setAiTestResult] = useState<AiTestResult | null>(null);

  useEffect(() => {
    if (!settingsOpen) return;
    setTab(normalizeTab(settingsTab));
    if (settingsTab === "ai" || settingsTab === "aiReply" || settingsTab === "aiTodos") setAiPane("assistant");
    setAiDetail(settingsTab === "aiReply" ? "reply" : settingsTab === "aiTodos" ? "todos" : null);
    invalidateProbe();
    setAiKeyInput("");
    void api.listAllowedImageSenders().then(setAllowedSenders);
    void api.getCacheStats().then(setCacheStats);
    let active = true;
    void aiWrites.current.then(() => api.getAiConfig()).then((cfg) => {
      if (!active) return;
      setAiConfig(cfg);
      setAiEnabled(cfg.enabled);
      setAiPreset(cfg.providerPreset || "deepseek");
      setAiBaseUrl(cfg.baseUrl);
      setAiModel(cfg.model);
      setAiAutoPhishing(cfg.autoAnalyzePhishing);
      setAiExtraBody(cfg.extraBody ?? "");
      setAiThinking(cfg.thinkingEnabled ?? false);
      aiProviders.current = { ...cfg.providerConfigs };
    });
    return () => {
      active = false;
      aiProbe.current++;
    };
  }, [settingsOpen, settingsTab, setAiConfig]);

  useEffect(() => {
    const target = accounts.find((a) => a.id === sigAccId) ?? accounts[0];
    if (!target) {
      sigOriginal.current = null;
      setSigAccId("");
      setSigDisplayName("");
      setSigBody("");
      return;
    }
    const original = sigOriginal.current;
    if (settingsOpen && tab === "compose" && original?.id === target.id &&
        (sigDisplayName !== original.displayName || sigBody !== original.signature)) {
      return;
    }
    sigOriginal.current = { id: target.id, displayName: target.displayName, signature: target.signature, alias: "", group: "" };
    setSigAccId(target.id);
    setSigDisplayName(target.displayName);
    setSigBody(target.signature);
  }, [accounts, sigAccId, sigDisplayName, sigBody, settingsOpen, tab]);

  // AI settings save as they change. The key is tested when pasted (or when the field is left)
  // and saved if it works, which also turns AI on: no separate save step.
  const aiRequest = (patch: Partial<SaveAiConfigRequest> = {}): SaveAiConfigRequest => ({
    enabled: aiEnabled,
    providerPreset: aiPreset,
    baseUrl: aiBaseUrl.trim(),
    model: aiModel.trim(),
    autoAnalyzePhishing: aiAutoPhishing,
    apiKey: null,
    extraBody: aiExtraBody.trim() || null,
    thinkingEnabled: aiThinking,
    ...patch,
  });

  const saveAi = async (patch: Partial<SaveAiConfigRequest> = {}, done?: string) => {
    const request = aiRequest(patch);
    if (request.providerPreset === "custom" && !request.baseUrl) return false;
    const pending = aiWrites.current.then(() => api.saveAiConfig(request));
    const settled = pending.catch(() => undefined);
    aiWrites.current = settled;
    setAiSaving(true);
    try {
      const saved = await pending;
      setAiConfig(saved);
      if (done) toast.success(done);
      return true;
    } catch (e) {
      toast.error(uiDiagnostic(e));
      return false;
    } finally {
      if (aiWrites.current === settled) setAiSaving(false);
    }
  };

  const clearAiKey = async () => {
    if (await saveAi({ apiKey: "" }, uiText("已清除 API Key"))) setAiKeyInput("");
  };

  const testAi = async (key = aiKeyInput.trim()) => {
    const probe = ++aiProbe.current;
    setAiTesting(true);
    setAiTestResult(null);
    lastTestedKey.current = key;
    try {
      const res = await api.testAiConnection(aiRequest({ enabled: true, apiKey: key || null }));
      if (probe !== aiProbe.current) return;
      setAiTestResult(res);
      if (res.ok && key && (await saveAi({ enabled: true, apiKey: key }, uiText("AI 已可用")))) {
        if (probe !== aiProbe.current) return;
        setAiEnabled(true);
        setAiKeyInput("");
      }
    } catch (e) {
      if (probe === aiProbe.current) setAiTestResult({ ok: false, message: String(e), latencyMs: 0 });
    } finally {
      if (probe === aiProbe.current) setAiTesting(false);
    }
  };

  const saveUntestedKey = async () => {
    const key = aiKeyInput.trim();
    if (key && (await saveAi({ enabled: true, apiKey: key }, uiText("AI 配置已保存")))) {
      setAiEnabled(true);
      setAiKeyInput("");
      setAiTestResult(null);
    }
  };

  // Arriving here from a feature that needs AI: with no key yet, the key field has focus.
  const aiKeyField = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!settingsOpen || tab !== "ai" || !aiConfig || aiConfig.hasApiKey || aiPreset === "ollama") return;
    const frame = window.requestAnimationFrame(() => aiKeyField.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, [settingsOpen, tab, aiConfig?.hasApiKey, aiPreset]);

  const navItems: Array<{ id: NavId; label: string; icon: typeof Sliders }> = [
    { id: "general", label: uiText("通用"), icon: Sliders },
    { id: "accounts", label: uiText("账号"), icon: User },
    { id: "contacts", label: uiText("联系人"), icon: Users },
    { id: "reading", label: uiText("阅读"), icon: Eye },
    { id: "compose", label: uiText("撰写与签名"), icon: PenLine },
    { id: "ai", label: uiText("AI 与安全"), icon: Sparkles },
    { id: "translation", label: uiText("翻译"), icon: Languages },
    { id: "shortcuts", label: uiText("快捷键"), icon: Keyboard },
    ...(isTauri()
      ? [{ id: "agent" as const, label: uiText("Agent 访问"), icon: Terminal }]
      : []),
    { id: "about", label: uiText("关于"), icon: Info },
  ];

  const zoomValue = String(settings.textZoom);
  const zoomOptions = [
    { value: "0.9", label: uiText("较小 (90%)") },
    { value: "1", label: uiText("默认") },
    { value: "1.1", label: uiText("舒适 (110%)") },
    { value: "1.25", label: uiText("大号 (125%)") },
  ];
  if (!zoomOptions.some((option) => option.value === zoomValue)) {
    zoomOptions.push({ value: zoomValue, label: `${Math.round(settings.textZoom * 100)}%` });
  }

  const selectionPairs = [
    [uiText("连续多选"), uiText("⇧+点击 / ⇧↑↓")],
    [uiText("选择或取消当前会话"), "X"],
    [uiText("全选已加载的会话"), PRIMARY_MODIFIER + "A"],
    [uiText("移到文件夹"), "V"],
  ];
  const shortcutPairs =
    settings.shortcutPreset === "gmail"
      ? [
          [uiText("上一封 / 下一封"), "K / J"],
          [uiText("归档完成"), "E"],
          [uiText("稍后处理（↵ 沿用上次时间，数字键直选）"), "L"],
          [uiText("标为未读"), "⇧I"],
          [uiText("星标"), "S"],
          ...selectionPairs,
          [uiText("翻译邮件 / 显示原文"), "T"],
          [uiText("回复 / 回复全部 / 转发"), "R / A / F"],
          [uiText("AI 回复"), "I"],
          [uiText("移至废纸篓"), DELETE_KEY],
          [uiText("写新邮件"), "C"],
          [uiText("命令与秒搜面板"), PRIMARY_MODIFIER + "K"],
        ]
      : [
          [uiText("上一封 / 下一封"), "↑ / ↓"],
          [uiText("归档完成"), "E"],
          [uiText("稍后处理（↵ 沿用上次时间，数字键直选）"), "L"],
          [uiText("切换已读 / 未读"), "U"],
          [uiText("星标"), "S"],
          ...selectionPairs,
          [uiText("翻译邮件 / 显示原文"), "T"],
          [uiText("回复 / 回复全部 / 转发"), "R / ⇧R / F"],
          [uiText("AI 回复"), "I"],
          [uiText("移至废纸篓"), DELETE_KEY],
          [uiText("写新邮件"), "C"],
          [uiText("命令与秒搜面板"), PRIMARY_MODIFIER + "K"],
        ];

  return (
    <ModalDialog
      open={settingsOpen}
      onOpenChange={setSettingsOpen}
      label={uiText("Waft 设置")}
      backdropClassName="z-[220] bg-black/32"
      panelClassName="w-full max-w-[820px] h-[590px] max-h-[86vh] flex overflow-hidden rounded-[18px] border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-settings-bg)] shadow-[var(--waftmail-modal-shadow)]"
    >
            {/* macOS System Settings Sidebar */}
            <aside className="w-[196px] shrink-0 border-r border-[var(--waftmail-border)] bg-[var(--waftmail-settings-sidebar)] px-2.5 pt-4 pb-3 flex flex-col justify-between select-none">
              <div className="space-y-0.5">
                {navItems.map((item) => {
                  const Icon = item.icon;
                  const active = tab === item.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      aria-current={active ? "page" : undefined}
                      onClick={() => {
                        setTab(item.id);
                        setAiDetail(null);
                      }}
                      className={cn(
                        "relative z-10 w-full min-h-[34px] flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 text-[13px] cursor-default transition-colors",
                        active
                          ? "text-[var(--waftmail-ink)] font-medium"
                          : "text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)]"
                      )}
                    >
                      {active && (
                        <motion.span
                          layoutId="settings-nav-pill"
                          transition={SPRING_SNAPPY}
                          className="absolute inset-0 -z-10 rounded-[9px] bg-[var(--waftmail-settings-nav-active)]"
                        />
                      )}
                      <Icon
                        className={cn(
                          "w-[16px] h-[16px] shrink-0",
                          active ? "text-[var(--waftmail-ink)]" : "text-[var(--waftmail-ink-2)]"
                        )}
                      />
                      <span className="flex-1 min-w-0 text-left leading-tight">{item.label}</span>
                    </button>
                  );
                })}
              </div>

              <div className="px-2.5 text-[11px] text-[var(--waftmail-ink-3)] tabular-nums">
                {uiText("Waft · {0} 个账号", accounts.length)}
              </div>
            </aside>

            {/* Clean macOS Form Canvas */}
            <div className="flex-1 flex flex-col min-w-0 bg-[var(--waftmail-settings-bg)]">
              <div className="h-12 px-7 flex items-center justify-between shrink-0">
                <h3 className="text-[14px] font-semibold tracking-[-0.01em] text-[var(--waftmail-ink)]">
                  {navItems.find((n) => n.id === tab)?.label}
                </h3>
                <PressButton
                  size="icon"
                  tooltip={uiText("关闭设置")}
                  onClick={() => setSettingsOpen(false)}
                  className="w-7 h-7 rounded-full text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-settings-control)]"
                >
                  <X className="w-4 h-4" />
                </PressButton>
              </div>

              <div ref={scrollArea} className="flex-1 overflow-y-auto waftmail-scroll px-7 pb-7 pt-1">
                  <motion.div
                    key={tab}
                    initial={{ opacity: 0.92, y: 4 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.14, ease: EASE_APPLE }}
                    className="space-y-5"
                  >
                    {tab === "general" && (
                      <>
                        <SettingsCard>
                          <SettingsSelectRow
                            title={uiText("界面语言")}
                            value={settings.language}
                            onChange={(language) =>
                              void updateSettings({ language: normalizeUiLanguage(language) })
                            }
                            options={[...UI_LANGUAGES]}
                          />
                          <SettingsSelectRow
                            title={uiText("外观主题")}
                            value={settings.theme}
                            onChange={(v) =>
                              void updateSettings({
                                theme: v as "system" | "light" | "dark",
                              })
                            }
                            options={[
                              { value: "system", label: uiText("跟随系统") },
                              { value: "light", label: uiText("浅色外观") },
                              { value: "dark", label: uiText("深色外观") },
                            ]}
                          />
                          <SettingsSelectRow
                            title={uiText("列表密度")}
                            value={settings.listDensity}
                            onChange={(v) =>
                              void updateSettings({
                                listDensity: v as "card" | "list",
                              })
                            }
                            options={[
                              { value: "card", label: uiText("卡片视图") },
                              { value: "list", label: uiText("紧凑单行") },
                            ]}
                          />
                          <SettingsToggleRow
                            title={uiText("打开邮件时自动标为已读")}
                            checked={settings.markReadOnOpen}
                            onChange={(v) =>
                              void updateSettings({ markReadOnOpen: v })
                            }
                          />
                          <SettingsToggleRow
                            title={uiText("新邮件通知")}
                            description={uiText("Waft 在后台时通过系统提醒新邮件")}
                            checked={settings.newMailNotifications}
                            onChange={(v) => void updateSettings({ newMailNotifications: v })}
                          />
                          <NotificationPermissionRow />
                          {USES_DOCK && isTauri() && (
                            <SettingsToggleRow
                              title={uiText("在屏幕顶部显示登录验证码")}
                              description={uiText("新的验证码从刘海处弹出，可一键复制；邮件服务商认可的发件人发来的登录链接可直接打开")}
                              checked={settings.signInNotch}
                              onChange={(v) => void updateSettings({ signInNotch: v })}
                            />
                          )}
                        </SettingsCard>

                        <SettingsCard>
                          <SettingsToggleRow
                            title={uiText("回复后自动归档会话")}
                            description={uiText("发送回复后将当前会话移出收件箱，保持收件箱清空")}
                            checked={settings.archiveAfterReply}
                            onChange={(v) =>
                              void updateSettings({ archiveAfterReply: v })
                            }
                          />
                          <SettingsToggleRow
                            title={uiText("移至废纸篓前显示确认")}
                            checked={settings.confirmBeforeTrash}
                            onChange={(v) =>
                              void updateSettings({ confirmBeforeTrash: v })
                            }
                          />
                        </SettingsCard>

                        <SettingsCard>
                          <SettingsToggleRow
                            title={uiText("关闭窗口后继续在后台收信")}
                            description={
                              iconInMenuBar
                                ? uiText("点击关闭按钮只隐藏窗口，点菜单栏中的 Waft 图标即可重新打开")
                                : USES_DOCK
                                  ? uiText("点击关闭按钮只隐藏窗口，点程序坞中的 Waft 图标即可重新打开")
                                  : uiText("点击关闭按钮时缩到系统托盘，在托盘图标上可重新打开或退出")
                            }
                            checked={settings.closeToTray}
                            // Lightweight mode lives on with the window closed, so it goes with this.
                            onChange={(v) =>
                              void updateSettings(v ? { closeToTray: true } : { closeToTray: false, menuBarMode: false })
                            }
                          />
                          {USES_DOCK && isTauri() && (
                            <SettingsToggleRow
                              title={uiText("轻量模式")}
                              description={
                                menuBarRoom === false
                                  ? uiText("菜单栏太满，Waft 的图标被刘海挡住了，所以关窗后程序坞图标会保留。按住 ⌘ 把几个不常用的菜单栏图标拖出菜单栏，腾出位置就好")
                                  : uiText("在菜单栏显示 Waft 和未读邮件数；关闭窗口后，程序坞里不再留下图标")
                              }
                              checked={inMenuBar}
                              onChange={(v) =>
                                void updateSettings(v ? { menuBarMode: true, closeToTray: true } : { menuBarMode: false })
                              }
                            />
                          )}
                          <SettingsToggleRow
                            title={uiText("开机自动启动")}
                            description={uiText("登录系统时自动启动 Waft")}
                            checked={settings.launchAtLogin}
                            onChange={(v) => void updateSettings({ launchAtLogin: v })}
                          />
                          <SettingsToggleRow
                            title={uiText("启动时最小化到后台")}
                            description={
                              iconInMenuBar
                                ? uiText("启动时不弹出主窗口，需要时点击菜单栏图标打开")
                                : USES_DOCK
                                  ? uiText("启动时不弹出主窗口，需要时点击程序坞图标打开")
                                  : uiText("启动时不弹出主窗口，直接在系统托盘后台收信")
                            }
                            checked={settings.startMinimized}
                            onChange={(v) => void updateSettings({ startMinimized: v })}
                          />
                        </SettingsCard>
                      </>
                    )}

                    {tab === "agent" && <AgentAccessSettings accounts={accounts} />}

                    {tab === "reading" && (
                      <>
                        <SettingsCard>
                          <SettingsToggleRow
                            title={uiText("阻止远程图片")}
                            checked={settings.blockRemoteImages}
                            onChange={(v) =>
                              void updateSettings({ blockRemoteImages: v })
                            }
                          />
                          <SettingsToggleRow
                            title={uiText("阻止跟踪器")}
                            checked={settings.blockTrackers}
                            onChange={(v) =>
                              void updateSettings({ blockTrackers: v })
                            }
                          />
                          <SettingsToggleRow
                            title={uiText("打开邮件时自动获取 AI 复核意见")}
                            description={uiText("向所选服务发送发件域名、脱敏摘录和链接域名。风险等级由本地规则判断。")}
                            checked={aiAutoPhishing}
                            onChange={(v) => {
                              setAiAutoPhishing(v);
                              void saveAi({ autoAnalyzePhishing: v });
                            }}
                          />
                          <SettingsToggleRow
                            title={uiText("深色模式下调暗邮件")}
                            checked={settings.darkenMessages}
                            onChange={(v) =>
                              void updateSettings({ darkenMessages: v })
                            }
                          />
                        </SettingsCard>

                        <SettingsCard>
                          <SettingsSelectRow
                            title={uiText("文字大小")}
                            value={zoomValue}
                            onChange={(v) =>
                              void updateSettings({ textZoom: Number(v) })
                            }
                            options={zoomOptions}
                          />
                          <div className="px-4 py-3">
                            <div
                              style={{
                                fontSize: `${Math.round(13.5 * settings.textZoom * 10) / 10}px`,
                              }}
                              className="text-[var(--waftmail-ink-2)] leading-relaxed transition-[font-size] duration-150"
                            >
                              {uiText("阅读字号预览：安静、清晰、跟手 —— Waft（支持 {0}+ / {0}- 缩放）。", PRIMARY_MODIFIER)}
                            </div>
                          </div>
                        </SettingsCard>

                        {allowedSenders.length > 0 && (
                          <SettingsCard>
                            <div className="px-4 py-2.5 text-[12px] font-medium text-[var(--waftmail-ink-2)]">
                              {uiText("旧版图片许可记录 ({0})", allowedSenders.length)}
                            </div>
                            {allowedSenders.map((s) => (
                              <div
                                key={s}
                                className="flex items-center justify-between px-4 py-2.5 text-[12.5px]"
                              >
                                <span className="text-[var(--waftmail-ink)] truncate">
                                  {s}
                                </span>
                                <button
                                  type="button"
                                  onClick={async () => {
                                    await api.revokeImageSender(s);
                                    setAllowedSenders((prev) =>
                                      prev.filter((x) => x !== s)
                                    );
                                  }}
                                  className="text-[12px] text-[var(--waftmail-red)] hover:underline cursor-default"
                                >
                                  {uiText("移除")}
                                </button>
                              </div>
                            ))}
                          </SettingsCard>
                        )}
                      </>
                    )}

                    {tab === "contacts" && <ContactSettings />}

                    {tab === "compose" && (
                      <>
                        <SettingsCard>
                          <SettingsSelectRow
                            title={uiText("撤销发送缓冲")}
                            description={uiText("点击发送后预留可撤回的时间窗口")}
                            value={String(settings.sendDelaySeconds)}
                            onChange={(v) =>
                              void updateSettings({
                                sendDelaySeconds: Number(v),
                              })
                            }
                            options={[
                              { value: "0", label: uiText("立即发送") },
                              { value: "5", label: uiText("5 秒") },
                              { value: "10", label: uiText("10 秒") },
                            ]}
                          />
                        </SettingsCard>

                        {accounts.length > 0 && (
                          <SettingsCard>
                            <SettingsSelectRow
                              title={uiText("默认签名账号")}
                              value={sigAccId}
                              onChange={setSigAccId}
                              options={accounts.map((a) => ({
                                value: a.id,
                                label: a.email,
                              }))}
                            />
                            <div className="px-4 py-3.5 space-y-3">
                              <div className="space-y-1">
                                <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                                  {uiText("发件人显示名称")}
                                </label>
                                <input
                                  value={sigDisplayName}
                                  onChange={(e) => setSigDisplayName(e.target.value)}
                                  className="w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]"
                                />
                              </div>
                              <div className="space-y-1">
                                <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                                  {uiText("默认邮件签名")}
                                </label>
                                <textarea
                                  rows={3}
                                  value={sigBody}
                                  onChange={(e) => setSigBody(e.target.value)}
                                  placeholder={uiText("此致\nAlex Chen")}
                                  className="w-full rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 py-2 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)] resize-none"
                                />
                              </div>
                              <div className="flex justify-end">
                                <PressButton
                                  variant="primary"
                                  size="sm"
                                  disabled={sigSaving || !sigAccId}
                                  onClick={async () => {
                                    const acc = accounts.find((a) => a.id === sigAccId);
                                    const original = sigOriginal.current;
                                    if (!acc || original?.id !== acc.id) return;
                                    setSigSaving(true);
                                    try {
                                      await api.editAccountProfile(acc.id, original, {
                                        ...original,
                                        displayName: sigDisplayName === original.displayName ? original.displayName : sigDisplayName.trim() || acc.email,
                                        signature: sigBody,
                                      });
                                      sigOriginal.current = null;
                                      await refreshAll();
                                      toast.success(uiText("已保存签名设置"));
                                    } catch (error) {
                                      toast.error(uiDiagnostic(error));
                                    } finally {
                                      setSigSaving(false);
                                    }
                                  }}
                                >
                                  {sigSaving ? uiText("保存中…") : uiText("保存签名")}
                                </PressButton>
                              </div>
                            </div>
                          </SettingsCard>
                        )}
                      </>
                    )}

                    {tab === "ai" && (
                      <AnimatePresence mode="wait" initial={false} custom={aiDetail ? 1 : -1}>
                      <motion.div
                        key={aiDetail ?? "main"}
                        custom={aiDetail ? 1 : -1}
                        variants={AI_PAGE}
                        initial="enter"
                        animate="shown"
                        exit="leave"
                        data-ai-page={aiDetail ?? "main"}
                        tabIndex={-1}
                        className="space-y-5 outline-none"
                      >
                      <PageArrival area={scrollArea} scroll={pendingScroll} focus={pendingFocus} />
                    {aiDetail ? (
                      <>
                        <div className="-mt-1 space-y-1.5">
                          <button
                            type="button"
                            data-settings-back
                            onClick={(event) => closeAiDetail(event.detail === 0)}
                            className="-ml-1.5 inline-flex h-7 items-center gap-0.5 rounded-[7px] pl-1 pr-2 text-[12.5px] text-[#007AFF] transition-colors hover:bg-[var(--waftmail-settings-control)] cursor-default"
                          >
                            <ChevronLeft className="h-4 w-4" />
                            {uiText("AI 模型")}
                          </button>
                          <div>
                            <h4 className="text-[17px] font-semibold tracking-[-0.015em] text-[var(--waftmail-ink)]">
                              {aiDetail === "reply" ? uiText("AI 回复") : uiText("待办提取")}
                            </h4>
                            <p className="mt-0.5 text-[11.5px] text-[var(--waftmail-ink-3)]">
                              {aiDetail === "reply"
                                ? uiText("起草回复时可选的快捷回复、语气，以及每次都要遵守的要求")
                                : uiText("什么时候提取待办，以及按什么规则提取")}
                            </p>
                          </div>
                        </div>
                        {aiDetail === "reply" ? (
                          <AiReplySettings cardClassName={SETTINGS_CARD_CLASS} />
                        ) : (
                          <AiTodoSettings
                            aiReady={aiEnabled && (!!aiConfig?.hasApiKey || isLocalService(aiBaseUrl))}
                            onSetUpAi={() => closeAiDetail(false, 0)}
                          />
                        )}
                      </>
                    ) : (
                    <>
                      <div>
                        <SlidingTabs
                          layoutId="settings-ai-pane"
                          value={aiPane}
                          onChange={setAiPane}
                          options={[
                            { id: "assistant", label: uiText("AI 模型"), on: aiEnabled },
                            { id: "decision", label: uiText("决策模型"), on: !!decisionConfig?.enabled },
                          ]}
                        />
                      </div>

                    {aiPane === "decision" && <DecisionSettings />}

                    {aiPane === "assistant" && (
                      <>
                        <SettingsCard>
                          <SettingsToggleRow
                            title={uiText("启用 AI 智能助手")}
                            description={uiText("支持钓鱼语义深检、一键智能回复与协同润色")}
                            checked={aiEnabled}
                            onChange={(v) => {
                              setAiEnabled(v);
                              void saveAi({ enabled: v });
                            }}
                          />
                          <SettingsToggleRow
                            title={uiText("打开邮件时自动获取 AI 复核意见")}
                            description={uiText("向所选服务发送发件域名、脱敏摘录和链接域名。风险等级由本地规则判断。")}
                            checked={aiAutoPhishing}
                            onChange={(v) => {
                              setAiAutoPhishing(v);
                              void saveAi({ autoAnalyzePhishing: v });
                            }}
                          />
                        </SettingsCard>

                        <SettingsCard>
                          <SettingsSelectRow
                            title={uiText("服务商预设")}
                            value={aiPreset}
                            onChange={(id) => {
                              aiProviders.current[aiPreset] = {
                                baseUrl: aiBaseUrl.trim(), model: aiModel.trim(),
                                extraBody: aiExtraBody.trim() || null, thinkingEnabled: aiThinking,
                              };
                              const preset = AI_PRESETS.find((p) => p.id === id);
                              const remembered = aiProviders.current[id];
                              const baseUrl = remembered?.baseUrl ?? preset?.baseUrl ?? "";
                              const model = remembered?.model ?? preset?.model ?? "";
                              const extraBody = remembered?.extraBody ?? null;
                              const thinkingEnabled = remembered?.thinkingEnabled ?? false;
                              setAiPreset(id);
                              setAiBaseUrl(baseUrl);
                              setAiModel(model);
                              setAiExtraBody(extraBody ?? "");
                              setAiThinking(thinkingEnabled);
                              setAiKeyInput("");
                              invalidateProbe();
                              void saveAi({ providerPreset: id, baseUrl: baseUrl.trim(), model: model.trim(), extraBody, thinkingEnabled });
                            }}
                            options={AI_PRESETS.map((p) => ({
                              value: p.id,
                              label: uiText(p.label),
                            }))}
                          />

                          <SettingsToggleRow
                            title={uiText("开启思考模式")}
                            description={uiText("为当前服务商单独保存。关闭时会请求模型关闭或减少思考。")}
                            checked={aiThinking}
                            onChange={(thinkingEnabled) => {
                              invalidateProbe();
                              setAiThinking(thinkingEnabled);
                              void saveAi({ thinkingEnabled });
                            }}
                          />

                          <div className="px-4 py-3.5 space-y-3">
                            <div className="space-y-1">
                              <label htmlFor="assistant-api-address" className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                                {uiText("API 基础地址")}
                              </label>
                              <input {...MACHINE_TEXT}
                                id="assistant-api-address"
                                aria-describedby={aiPreset === "custom" || aiPreset === "ollama" ? "assistant-api-address-hint" : undefined}
                                value={aiBaseUrl}
                                onChange={(e) => { invalidateProbe(); setAiBaseUrl(e.target.value); }}
                                onBlur={() => {
                                  if (aiBaseUrl.trim() !== (aiConfig?.baseUrl ?? "")) void saveAi();
                                }}
                                placeholder="https://api.deepseek.com/v1"
                                className="w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]"
                              />
                              {(aiPreset === "custom" || aiPreset === "ollama") && (
                                <p id="assistant-api-address-hint" className="text-[11px] leading-snug text-[var(--waftmail-ink-3)]">
                                  {uiText("本机模型可用 HTTP（例如 {0}），局域网和远程模型需用 HTTPS。", "http://localhost:11434/v1")}
                                </p>
                              )}
                            </div>

                            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                              <div className="space-y-1">
                                <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                                  {uiText("模型名称 Model")}
                                </label>
                                <input {...MACHINE_TEXT}
                                  value={aiModel}
                                  onChange={(e) => { invalidateProbe(); setAiModel(e.target.value); }}
                                  onBlur={() => {
                                    if (aiModel.trim() !== (aiConfig?.model ?? "")) void saveAi();
                                  }}
                                  placeholder="deepseek-flash / gpt-6-luna"
                                  className="w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]"
                                />
                              </div>

                              <div className="space-y-1">
                                <div className="flex items-center justify-between">
                                  <label className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                                    {uiText("API 密钥")}
                                  </label>
                                  {aiConfig?.hasApiKey && aiConfig.providerPreset === aiPreset && aiConfig.baseUrl === aiBaseUrl.trim() && (
                                    <button
                                      type="button"
                                      onClick={() => void clearAiKey()}
                                      className="text-[11px] text-[var(--waftmail-red)] hover:underline cursor-default"
                                    >
                                      {uiText("清除密钥")}
                                    </button>
                                  )}
                                </div>
                                <input
                                  ref={aiKeyField}
                                  type="password"
                                  value={aiKeyInput}
                                  onChange={(e) => {
                                    invalidateProbe();
                                    setAiKeyInput(e.target.value);
                                  }}
                                  onPaste={(e) => {
                                    const pasted = e.clipboardData.getData("text").trim();
                                    if (!pasted) return;
                                    e.preventDefault();
                                    setAiKeyInput(pasted);
                                    void testAi(pasted);
                                  }}
                                  onBlur={() => {
                                    const key = aiKeyInput.trim();
                                    if (key && key !== lastTestedKey.current && !aiTesting) void testAi(key);
                                  }}
                                  onKeyDown={(e) => {
                                    if (e.key === "Enter" && aiKeyInput.trim()) void testAi();
                                  }}
                                  placeholder={
                                    aiConfig?.hasApiKey &&
                                    aiConfig.providerPreset === aiPreset &&
                                    aiConfig.baseUrl === aiBaseUrl
                                      ? uiText("••••••••（已保存）")
                                      : aiPreset === "ollama"
                                        ? uiText("本地 Ollama 可留空")
                                        : "sk-..."
                                  }
                                  className="w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]"
                                />
                                <KeyPageLink service={aiPreset} />
                              </div>
                            </div>

                            {(aiPreset === "custom" || aiPreset === "ollama" || aiPreset === "anthropic" || aiExtraBody.trim() !== "") && (
                              <div className="space-y-1">
                                <label htmlFor="assistant-extra-body" className="text-[11.5px] text-[var(--waftmail-ink-3)]">
                                  {uiText("额外请求参数（JSON，可选）")}
                                </label>
                                <input {...MACHINE_TEXT}
                                  id="assistant-extra-body"
                                  aria-describedby="assistant-extra-body-hint"
                                  value={aiExtraBody}
                                  onChange={(e) => { invalidateProbe(); setAiExtraBody(e.target.value); }}
                                  onBlur={() => {
                                    if (aiExtraBody.trim() !== (aiConfig?.extraBody ?? "").trim()) void saveAi();
                                  }}
                                  placeholder='{"enable_thinking": false}'
                                  className="w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]"
                                />
                                <p id="assistant-extra-body-hint" className="text-[11px] leading-snug text-[var(--waftmail-ink-3)]">
                                  {uiText("填写渠道支持的思考字段，开关会自动切换其值。")}
                                </p>
                              </div>
                            )}

                            {aiTestResult && (
                              <div
                                className={cn(
                                  "rounded-[8px] px-3 py-2 text-[11.5px] flex items-center gap-2",
                                  aiTestResult.ok
                                    ? "bg-[rgba(22,163,74,0.1)] text-[var(--waftmail-green)]"
                                    : "bg-[rgba(220,38,38,0.1)] text-[var(--waftmail-red)]"
                                )}
                              >
                                {aiTestResult.ok ? (
                                  <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                                ) : (
                                  <AlertCircle className="w-3.5 h-3.5 shrink-0" />
                                )}
                                <span className="flex-1 truncate" title={aiTestResult.detail || undefined}>
                                  {uiDiagnostic(aiTestResult.message)}
                                </span>
                                {aiTestResult.latencyMs > 0 && (
                                  <span className="tabular-nums opacity-80">
                                    {aiTestResult.latencyMs}ms
                                  </span>
                                )}
                                {/* A key that fails the test (e.g. offline) can still be kept. */}
                                {!aiTestResult.ok && aiKeyInput.trim() && (
                                  <button
                                    type="button"
                                    disabled={aiSaving}
                                    onClick={() => void saveUntestedKey()}
                                    className="shrink-0 font-medium underline-offset-2 hover:underline cursor-default"
                                  >
                                    {uiText("仍然保存")}
                                  </button>
                                )}
                              </div>
                            )}

                            <div className="flex items-center justify-between gap-2 pt-0.5">
                              <span className="text-[11px] text-[var(--waftmail-ink-3)]">
                                {aiSaving
                                  ? uiText("保存中…")
                                  : uiText("粘贴密钥后会自动测试并保存，修改即生效")}
                              </span>
                              <PressButton
                                variant="subtle"
                                size="sm"
                                disabled={aiTesting}
                                onClick={() => void testAi()}
                              >
                                {aiTesting ? uiText("测试中…") : uiText("测试连接")}
                              </PressButton>
                            </div>
                          </div>
                        </SettingsCard>

                        <SettingsCard>
                          <div className="px-4 pt-3 pb-2">
                            <div className="text-[13px] font-medium text-[var(--waftmail-ink)]">{uiText("AI 功能")}</div>
                            <div className="mt-0.5 text-[11px] text-[var(--waftmail-ink-3)]">
                              {uiText("点进去设置每项功能怎么做")}
                            </div>
                          </div>
                          <SettingsNavRow
                            data-ai-feature="reply"
                            title={uiText("AI 回复")}
                            summary={replySummary()}
                            onClick={(event) => openAiDetail("reply", event.detail === 0)}
                          />
                          <SettingsNavRow
                            data-ai-feature="todos"
                            title={uiText("待办提取")}
                            summary={todoSummary()}
                            onClick={(event) => openAiDetail("todos", event.detail === 0)}
                          />
                        </SettingsCard>
                      </>
                    )}
                    </>
                    )}
                      </motion.div>
                      </AnimatePresence>
                    )}

                    {tab === "translation" && (
                      <TranslationSettings onOpenAi={() => setTab("ai")} />
                    )}

                    {tab === "shortcuts" && (
                      <>
                        <SettingsCard>
                          <SettingsSelectRow
                            title={uiText("快捷键方案")}
                            value={settings.shortcutPreset}
                            onChange={(v) =>
                              void updateSettings({
                                shortcutPreset: v as "modern" | "gmail",
                              })
                            }
                            options={[
                              { value: "modern", label: uiText("Waft 现代") },
                              { value: "gmail", label: uiText("Gmail 经典") },
                            ]}
                          />
                        </SettingsCard>

                        <SettingsCard>
                          {shortcutPairs.map(([label, key]) => (
                            <div
                              key={label}
                              className="flex items-center justify-between px-4 py-2.5 text-[12.5px]"
                            >
                              <span className="text-[var(--waftmail-ink)]">
                                {label}
                              </span>
                              <kbd className="rounded-[6px] bg-[var(--waftmail-settings-control)] px-2 py-0.5 font-mono text-[11px] text-[var(--waftmail-ink-2)]">
                                {key}
                              </kbd>
                            </div>
                          ))}
                        </SettingsCard>
                      </>
                    )}

                    {tab === "accounts" && (
                      <>
                        <SettingsCard>
                          {accounts.map((acc) => {
                            const isEditing = editingAccId === acc.id;
                            const group = settings.accountOrganization?.[acc.id]?.group;
                            return (
                              <div key={acc.id} className="px-4 py-3 space-y-2.5">
                                <div className="flex items-center justify-between gap-2">
                                  <div className="flex items-center gap-3 min-w-0">
                                    <span className="w-8 h-8 rounded-[9px] bg-[var(--waftmail-settings-bg)] border border-[var(--waftmail-border-subtle)] flex items-center justify-center shrink-0">
                                      <AccountIcon account={acc} size={19} />
                                    </span>
                                    <div className="min-w-0">
                                      <div className="flex items-center gap-1.5">
                                        <span className="text-[13px] font-medium text-[var(--waftmail-ink)] truncate">
                                          {mailboxName(acc, settings.accountOrganization)}
                                        </span>
                                        {group && <span title={group} className="max-w-[45%] truncate rounded bg-[var(--waftmail-wash)] px-1.5 py-0.5 text-[10px] text-[var(--waftmail-ink-3)]">{group}</span>}
                                        {acc.serverConfig?.receiveOnly && <span className="shrink-0 text-[11px] text-[var(--waftmail-ink-3)]">{uiText("仅收信")}</span>}
                                        {acc.needsReauth && (
                                          <span className="rounded bg-[rgba(217,119,6,0.14)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--waftmail-amber)]">
                                            {acc.authMethod === "password"
                                              ? uiText("需更新密码")
                                              : uiText("需重新授权")}
                                          </span>
                                        )}
                                      </div>
                                      <div className="text-[11.5px] text-[var(--waftmail-ink-3)] truncate">
                                        {acc.email}
                                        {acc.lastSyncedAt
                                          ? uiText(" · 同步于 {0}", new Date(
                                              acc.lastSyncedAt
                                            ).toLocaleTimeString(locale, {
                                              hour: "2-digit",
                                              minute: "2-digit",
                                            }))
                                          : ""}
                                      </div>
                                    </div>
                                  </div>

                                  <div className="flex items-center gap-0.5 shrink-0">
                                    {acc.authMethod === "oauth" && acc.needsReauth && (
                                      <PressButton
                                        size="icon"
                                        tooltip={reauthorizingId === acc.id ? uiText("等待浏览器授权") : uiText("重新授权")}
                                        disabled={reauthorizingId !== null}
                                        onClick={() => void reauthorizeAccount(acc)}
                                      >
                                        <KeyRound className="w-3.5 h-3.5" />
                                      </PressButton>
                                    )}
                                    {acc.authMethod === "password" && (
                                      <PressButton
                                        size="icon"
                                        tooltip={uiText("更新密码")}
                                        aria-expanded={passwordAccId === acc.id}
                                        className={cn(
                                          acc.needsReauth && "text-[var(--waftmail-amber)]"
                                        )}
                                        onClick={() =>
                                          setPasswordAccId(passwordAccId === acc.id ? null : acc.id)
                                        }
                                      >
                                        <KeyRound className="w-3.5 h-3.5" />
                                      </PressButton>
                                    )}
                                    <PressButton
                                      size="icon"
                                      tooltip={uiText("立即同步")}
                                      onClick={() => void syncNow(acc.id)}
                                    >
                                      <RefreshCw className="w-3.5 h-3.5" />
                                    </PressButton>
                                    <PressButton
                                      size="icon"
                                      tooltip={uiText("编辑邮箱")}
                                      disabled={profileSaving}
                                      onClick={() => {
                                        if (isEditing) {
                                          setEditingAccId(null);
                                        } else {
                                          setEditingAccId(acc.id);
                                          setEditDisplayName(acc.displayName);
                                          setEditSignature(acc.signature);
                                          setEditAlias(settings.accountOrganization?.[acc.id]?.alias ?? "");
                                          setEditGroup(group ?? "");
                                          editOriginal.current = {
                                            displayName: acc.displayName,
                                            signature: acc.signature,
                                            alias: settings.accountOrganization?.[acc.id]?.alias ?? "",
                                            group: group ?? "",
                                          };
                                        }
                                      }}
                                    >
                                      <Pencil className="w-3.5 h-3.5" />
                                    </PressButton>
                                    <PressButton
                                      variant="danger"
                                      size="icon"
                                      tooltip={uiText("移除账号")}
                                      onClick={async () => {
                                        try {
                                          setRemoval({
                                            id: acc.id,
                                            counts:
                                              await api.accountRemovalCounts(
                                                acc.id
                                              ),
                                          });
                                        } catch (error) {
                                          toast.error(uiDiagnostic(error));
                                        }
                                      }}
                                    >
                                      <Trash2 className="w-3.5 h-3.5" />
                                    </PressButton>
                                  </div>
                                </div>

                                {reviewOps
                                  .filter((op) => op.accountId === acc.id)
                                  .map((op) => (
                                    <div
                                      key={op.id}
                                      className="space-y-1 rounded-lg border border-[var(--waftmail-border-subtle)] p-3 text-sm"
                                    >
                                      <p>
                                        {uiText(
                                          "{0} · 待核对的操作：{1}",
                                          op.subject,
                                          ({
                                            read: uiText("设为已读"),
                                            unread: uiText("设为未读"),
                                            star: uiText("加星标"),
                                            unstar: uiText("取消星标"),
                                            answered: uiText("已回复"),
                                            saveSentCopy: uiText("保存服务器发件副本"),
                                            draftSync: uiText("草稿箱"),
                                            archive: uiText("归档"),
                                            unarchive: uiText("取消归档"),
                                            trash: uiText("移至废纸篓"),
                                            spam: uiText("标为垃圾邮件"),
                                            notSpam: uiText("不是垃圾邮件"),
                                            move: uiText("移动"),
                                          } as Record<string, string>)[op.action] ?? uiText("邮件操作"),
                                        )}
                                      </p>
                                      <p>{uiDiagnostic(op.reason)}</p>
                                      <div className="flex flex-wrap gap-2">
                                      {op.retryable && <PressButton
                                        size="sm"
                                        onClick={async () => {
                                          try {
                                            await api.retryReviewFlag(op.id);
                                            setReviewOps((items) => items.filter((item) => item.id !== op.id));
                                          } catch (error) {
                                            toast.error(uiDiagnostic(error));
                                          }
                                        }}
                                      >
                                        {uiText("重新提交")}
                                      </PressButton>}
                                      <PressButton
                                        size="sm"
                                        onClick={async () => {
                                          try {
                                            await api.dismissReviewOp(op.id);
                                            void useWaftmailStore.getState().refreshAll().catch((error) => toast.error(uiDiagnostic(error)));
                                            setReviewOps((items) =>
                                              items.filter(
                                                (item) => item.id !== op.id
                                              )
                                            );
                                            void syncNow(acc.id);
                                          } catch (error) {
                                            toast.error(uiDiagnostic(error));
                                          }
                                        }}
                                      >
                                        {op.action === "draftSync" ? uiText("关闭这条旧操作") : uiText("采用服务器状态")}
                                      </PressButton>
                                      </div>
                                    </div>
                                  ))}
                                <AnimatePresence initial={false}>
                                  {passwordAccId === acc.id && acc.authMethod === "password" && (
                                    <motion.div
                                      initial={{ opacity: 0, height: 0 }}
                                      animate={{ opacity: 1, height: "auto" }}
                                      exit={{ opacity: 0, height: 0 }}
                                      transition={{ duration: 0.15, ease: EASE_APPLE }}
                                      className="overflow-hidden"
                                    >
                                      <AccountPasswordForm
                                        account={acc}
                                        onDone={() => setPasswordAccId(null)}
                                        onCancel={() => setPasswordAccId(null)}
                                        className="pt-2.5 border-t border-[var(--waftmail-border-subtle)]"
                                      />
                                    </motion.div>
                                  )}
                                </AnimatePresence>
                                {removal?.id === acc.id && (
                                  <div
                                    role="alert"
                                    className="space-y-2 rounded-lg border border-[var(--waftmail-border-subtle)] p-3 text-sm"
                                  >
                                    <p>
                                      {uiText("移除 {0} 将清除本机缓存，包括 {1} 封草稿、{2} 封待处理投递和 {3} 项同步任务。", acc.email, ...removal.counts)}
                                    </p>
                                    <div className="flex gap-2">
                                      <PressButton
                                        size="sm"
                                        disabled={removing}
                                        onClick={() => setRemoval(null)}
                                      >
                                        {uiText("保留账号")}
                                      </PressButton>
                                      <PressButton
                                        size="sm"
                                        variant="danger"
                                        disabled={removing}
                                        onClick={async () => {
                                          setRemoving(true);
                                          try {
                                            await api.removeAccount(acc.id);
                                            setRemoval(null);
                                            await refreshAll();
                                            toast.success(
                                              uiText("已移除 {0}", acc.email)
                                            );
                                          } catch (error) {
                                            toast.error(uiDiagnostic(error));
                                          } finally {
                                            setRemoving(false);
                                          }
                                        }}
                                      >
                                        {uiText("确认移除")}
                                      </PressButton>
                                    </div>
                                  </div>
                                )}

                                <AnimatePresence initial={false}>
                                  {isEditing && (
                                    <motion.div
                                      initial={{ opacity: 0, height: 0 }}
                                      animate={{ opacity: 1, height: "auto" }}
                                      exit={{ opacity: 0, height: 0 }}
                                      transition={{ duration: 0.15, ease: EASE_APPLE }}
                                      className="overflow-hidden"
                                    >
                                      <div className="pt-2.5 border-t border-[var(--waftmail-border-subtle)] space-y-2.5">
                                        <div className="grid grid-cols-2 gap-2.5">
                                          <label className="min-w-0 space-y-1 text-[11px] text-[var(--waftmail-ink-3)]">
                                            <span>{uiText("邮箱别名")}</span>
                                            <input value={editAlias} onChange={(event) => setEditAlias(event.target.value)}
                                              maxLength={60} placeholder={acc.displayName || acc.email}
                                              className="h-8 w-full rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]" />
                                          </label>
                                          <label className="min-w-0 space-y-1 text-[11px] text-[var(--waftmail-ink-3)]">
                                            <span>{uiText("邮箱分组")}</span>
                                            <input value={editGroup} onChange={(event) => setEditGroup(event.target.value)}
                                              maxLength={40} list="waft-mailbox-groups" placeholder={uiText("不分组")}
                                              className="h-8 w-full rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]" />
                                          </label>
                                          <datalist id="waft-mailbox-groups">
                                            {mailboxGroups(accounts, settings.accountOrganization).map(([name]) =>
                                              name ? <option key={name} value={name} /> : null)}
                                          </datalist>
                                        </div>
                                        <div className="space-y-1">
                                          <label className="text-[11px] text-[var(--waftmail-ink-3)]">
                                            {uiText("发件人显示名称")}
                                          </label>
                                          <input
                                            value={editDisplayName}
                                            onChange={(e) =>
                                              setEditDisplayName(e.target.value)
                                            }
                                            className="w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] outline-none focus:border-[var(--waftmail-accent)]"
                                          />
                                        </div>
                                        <div className="space-y-1">
                                          <label className="text-[11px] text-[var(--waftmail-ink-3)]">
                                            {uiText("默认邮件签名")}
                                          </label>
                                          <textarea
                                            rows={2}
                                            value={editSignature}
                                            onChange={(e) =>
                                              setEditSignature(e.target.value)
                                            }
                                            placeholder={uiText("此致\nAlex Chen")}
                                            className="w-full rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 py-1.5 text-[12px] outline-none focus:border-[var(--waftmail-accent)] resize-none"
                                          />
                                        </div>
                                        <div className="flex justify-end gap-1.5">
                                          <PressButton
                                            size="sm"
                                            onClick={() => setEditingAccId(null)}
                                            disabled={profileSaving}
                                          >
                                            {uiText("取消")}
                                          </PressButton>
                                          <PressButton
                                            variant="primary"
                                            size="sm"
                                            disabled={profileSaving}
                                            onClick={async () => {
                                              const original = editOriginal.current;
                                              if (profileSaving || !original) return;
                                              setProfileSaving(true);
                                              try {
                                                await api.editAccountProfile(acc.id, original, {
                                                  displayName: editDisplayName === original.displayName ? original.displayName : editDisplayName.trim() || acc.email,
                                                  signature: editSignature,
                                                  alias: editAlias === original.alias ? original.alias : editAlias.trim(),
                                                  group: editGroup === original.group ? original.group : editGroup.trim(),
                                                });
                                                await Promise.all([refreshAll(), refreshSyncedAccountSettings()]);
                                                setEditingAccId(null);
                                                toast.success(uiText("已保存"));
                                              } catch (error) {
                                                toast.error(uiDiagnostic(error));
                                              } finally {
                                                setProfileSaving(false);
                                              }
                                            }}
                                          >
                                            {uiText(profileSaving ? "保存中…" : "保存资料")}
                                          </PressButton>
                                        </div>
                                      </div>
                                    </motion.div>
                                  )}
                                </AnimatePresence>
                              </div>
                            );
                          })}
                        </SettingsCard>

                        <div>
                          <PressButton
                            variant="subtle"
                            size="sm"
                            onClick={() => {
                              setSettingsOpen(false);
                              setAddAccountOpen(true);
                            }}
                            className="rounded-full px-3.5"
                          >
                            <Plus className="w-3.5 h-3.5" />
                            <span>{uiText("添加邮箱账号")}</span>
                          </PressButton>
                        </div>

                        <SettingsCard>
                          <SettingsSelectRow
                            title={uiText("同步邮件范围")}
                            description={uiText("只下载这段时间内收到的邮件，已下载的邮件会保留")}
                            value={syncRangeValue(settings.syncWindowDays)}
                            onChange={(value) => void changeSyncRange(syncRangeDays(value))}
                            options={syncRangeOptions(settings.syncWindowDays)}
                          />
                        </SettingsCard>
                        <AccountStoragePanel accounts={accounts} days={settings.syncWindowDays} />
                        <WebDavSettings />
                      </>
                    )}

                    {tab === "about" && (
                      <>
                        <SettingsCard>
                          <div className="px-4 py-4 flex items-center gap-3.5">
                            <img src={waftIcon} alt="" width={52} height={52} className="shrink-0" />
                            <div>
                              <div className="text-[14px] font-semibold text-[var(--waftmail-ink)]">
                                Waft
                              </div>
                              {updater.version && (
                                <div className="text-[12px] text-[var(--waftmail-ink-3)]">
                                  {uiText("版本 {0} · 安静的桌面邮箱客户端", updater.version)}
                                </div>
                              )}
                            </div>
                          </div>
                          {updater.supported && (
                            <div className="px-4 pb-3">
                              <PressButton
                                variant="subtle"
                                size="sm"
                                disabled={updater.checking || updater.installing}
                                onClick={() => void updater.checkForUpdate(true)}
                              >
                                {updater.checking ? uiText("正在检查更新…") : uiText("检查更新")}
                              </PressButton>
                            </div>
                          )}
                          <div className="flex items-center justify-between px-4 py-2.5 text-[13px]">
                            <span className="text-[var(--waftmail-ink)]">{uiText("本地已索引邮件")}</span>
                            <span className="text-[var(--waftmail-ink-2)] tabular-nums">
                              {uiText("{0} 封", cacheStats[0])}
                            </span>
                          </div>
                          <div className="flex items-center justify-between px-4 py-2.5 text-[13px]">
                            <span className="text-[var(--waftmail-ink)]">{uiText("本地正文缓存")}</span>
                            <span className="text-[var(--waftmail-ink-2)] tabular-nums">
                              {formatBytes(cacheStats[1])}
                            </span>
                          </div>
                        </SettingsCard>

                        <SettingsCard>
                          <div className="px-4 py-3 text-[12px] text-[var(--waftmail-ink-2)] leading-relaxed">
                            {uiText("邮箱凭据与 AI API Key 均由本机系统加密保存，邮件同步直连对应服务商 IMAP/SMTP 或官方 API，不经过任何第三方中转服务器。")}
                          </div>
                        </SettingsCard>
                      </>
                    )}
                  </motion.div>
              </div>
            </div>
    </ModalDialog>
  );
}
