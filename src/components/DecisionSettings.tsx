import { useEffect, useRef, useState } from "react";
import { AlertCircle, Check, CheckCircle2, RotateCw } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { EASE_APPLE } from "@/lib/motion";
import { toast } from "sonner";
import { getUiLanguage, uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { KeyPageLink } from "@/components/KeyPageLink";
import { PressButton } from "@/components/motion/PressButton";
import { SettingsCard, SettingsSelectRow, SettingsToggleRow } from "@/components/SettingsRows";
import { api } from "@/lib/tauri";
import { cn } from "@/lib/cn";
import {
  DECISION_SERVICES,
  decisionDraftOf,
  decisionGap,
  isLocalService,
  switchDecisionService,
  type DecisionDraft,
  type DecisionServiceId,
} from "@/lib/triage";
import { useWaftmailSelect } from "@/store/useWaftmailStore";
import type { AiTestResult, DecisionConfig, DecisionStatus, SaveDecisionConfigRequest } from "@/types/mail";

const FIELD =
  "w-full h-8 rounded-[8px] border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)]";
const LABEL = "block text-[11.5px] leading-4 text-[var(--waftmail-ink-3)]";
const HINT = "text-[11px] leading-snug text-[var(--waftmail-ink-3)]";

const clock = (at: number) =>
  new Date(at).toLocaleTimeString(getUiLanguage(), { hour: "2-digit", minute: "2-digit" });

const requestOf = (draft: DecisionDraft, apiKey: string | null): SaveDecisionConfigRequest => ({
  enabled: draft.enabled,
  provider: draft.provider,
  baseUrl: draft.address.trim(),
  model: draft.model.trim(),
  protocol: draft.protocol,
  reply: draft.reply,
  categories: draft.categories,
  sendCheck: draft.sendCheck,
  phishing: draft.phishing,
  apiKey,
});

/**
 * Settings → AI → Decision model. A small, fast model that answers closed questions about
 * mail (does this need a reply, which kind is it), separate from the chat model next door:
 * its own switch, service and key. Everything saves as it changes; a pasted key is tested
 * and, if it works, saved. The enable switch stays a separate choice.
 */
export function DecisionSettings() {
  useUiLanguage();
  const { decisionConfig, setDecisionConfig } = useWaftmailSelect("decisionConfig", "setDecisionConfig");
  const [draft, setDraft] = useState<DecisionDraft>(() => decisionDraftOf(decisionConfig));
  const [keyInput, setKeyInput] = useState("");
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<AiTestResult | null>(null);
  const [backfilling, setBackfilling] = useState(false);
  const [stopping, setStopping] = useState(false);
  // How sorting in the background went last time.
  const [runtime, setRuntime] = useState<DecisionStatus | null>(null);
  const [showWorking, setShowWorking] = useState(false);
  const [retrying, setRetrying] = useState(false);

  const latest = useRef(draft);
  latest.current = draft;
  // What was typed for a service earlier in this visit, kept while another one is tried.
  const remembered = useRef<Partial<Record<DecisionServiceId, DecisionDraft>>>({});
  // Saves reach the backend in the order they were made.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const lastTestedKey = useRef("");
  const testVersion = useRef(0);
  const backfillVersion = useRef(0);
  const addressField = useRef<HTMLInputElement>(null);
  const keyField = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let active = true;
    const initialDraft = latest.current;
    const initialQueue = queue.current;
    void api
      .getDecisionConfig()
      .then((config) => {
        // A service choice saves immediately, but typed fields can still be uncommitted.
        if (!active || queue.current !== initialQueue) return;
        setDecisionConfig(config);
        setDraft((current) => current === initialDraft ? decisionDraftOf(config) : current);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [setDecisionConfig]);

  useEffect(() => {
    let mounted = true;
    const subscription = api.onDecisionBackfill((active) => {
      if (!mounted) return;
      backfillVersion.current += 1;
      setBackfilling(active);
      setStopping(false);
    });
    const version = backfillVersion.current;
    void api.decisionBackfill().then((active) => {
      if (mounted && backfillVersion.current === version) setBackfilling(active);
    }).catch(() => {});
    return () => {
      mounted = false;
      void subscription.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    let mounted = true;
    const subscription = api.onDecisionStatus((status) => {
      if (!mounted) return;
      setRuntime(status);
      if (!status.working) setRetrying(false);
    });
    void api.getDecisionStatus().then((status) => {
      if (mounted) setRuntime((current) => current ?? status);
    }).catch(() => {});
    return () => {
      mounted = false;
      void subscription.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  // A pass that ends at once (nothing waiting) is not worth a flicker of "working".
  useEffect(() => {
    if (!runtime?.working) {
      setShowWorking(false);
      return;
    }
    const timer = window.setTimeout(() => setShowWorking(true), 400);
    return () => window.clearTimeout(timer);
  }, [runtime?.working]);

  const retrySorting = async () => {
    setRetrying(true);
    try {
      await api.decisionRetry();
    } catch (e) {
      setRetrying(false);
      toast.error(uiDiagnostic(e));
    }
  };

  const toggleBackfill = async () => {
    const version = ++backfillVersion.current;
    if (backfilling) setStopping(true);
    try {
      await api.decisionBackfill(!backfilling);
      const active = await api.decisionBackfill();
      if (backfillVersion.current === version) {
        setBackfilling(active);
        if (!active) setStopping(false);
      }
    } catch (error) {
      setStopping(false);
      toast.error(uiDiagnostic(error));
    }
  };

  const save = (next: DecisionDraft, apiKey: string | null = null, done?: string) => {
    setSaving(true);
    const result = queue.current.then(async () => {
      try {
        const saved: DecisionConfig = await api.saveDecisionConfig(requestOf(next, apiKey));
        setDecisionConfig(saved);
        // The address comes back in its full form; the field keeps showing the short one.
        if (latest.current.provider === next.provider && latest.current.address === next.address) {
          setDraft((current) => ({ ...current, address: decisionDraftOf(saved).address }));
        }
        if (done) toast.success(done);
        return true;
      } catch (e) {
        toast.error(uiDiagnostic(e));
        return false;
      }
    });
    queue.current = result;
    void result.then(() => {
      if (queue.current === result) setSaving(false);
    });
    return result;
  };

  /** A switch or a choice: shown at once and saved at once. */
  const change = (patch: Partial<DecisionDraft>) => {
    const next = { ...latest.current, ...patch };
    setDraft(next);
    void save(next);
  };

  /** A text field: saved when it is left or Enter is pressed, if it differs from what is stored. */
  const commitText = () => {
    const stored = decisionDraftOf(decisionConfig);
    const current = latest.current;
    if (current.address.trim() !== stored.address || current.model.trim() !== stored.model) {
      setTestResult(null);
      void save(current);
    }
  };

  const choose = (id: DecisionServiceId) => {
    const current = latest.current;
    if (id === current.provider) return;
    remembered.current[current.provider] = current;
    const next = switchDecisionService(current, id, remembered.current[id]);
    setKeyInput("");
    setTestResult(null);
    lastTestedKey.current = "";
    testVersion.current += 1;
    setTesting(false);
    setDraft(next);
    void save(next);
  };

  const stored = decisionConfig && decisionConfig.provider === draft.provider ? decisionConfig : null;
  const hasKey = !!stored?.hasApiKey;
  const local = draft.provider === "custom" && isLocalService(draft.address);
  const needsAddress = draft.provider === "aliyun" || draft.provider === "custom";
  const gap = stored ? decisionGap(stored) : needsAddress ? "address" : "key";

  const test = async (key = keyInput.trim()) => {
    const current = latest.current;
    if (needsAddress && !current.address.trim()) {
      setTestResult({ ok: false, message: uiText("请先填写服务地址"), latencyMs: 0 });
      addressField.current?.focus();
      return;
    }
    if (!key && !hasKey && !local) {
      setTestResult({ ok: false, message: uiText("请先填入 API 密钥"), latencyMs: 0 });
      keyField.current?.focus();
      return;
    }
    setTesting(true);
    setTestResult(null);
    lastTestedKey.current = key;
    const version = ++testVersion.current;
    try {
      const result = await api.testDecisionConnection(requestOf({ ...current, enabled: true }, key || null));
      const next = latest.current;
      if (version !== testVersion.current || next.provider !== current.provider ||
          next.address !== current.address || next.model !== current.model || next.protocol !== current.protocol) return;
      setTestResult(result);
      if (result.ok && key) {
        if (await save(next, key, uiText("决策模型配置已保存")) && version === testVersion.current) {
          setKeyInput("");
        }
      }
    } catch (e) {
      if (version === testVersion.current) setTestResult({ ok: false, message: String(e), latencyMs: 0 });
    } finally {
      if (version === testVersion.current) setTesting(false);
    }
  };

  const saveUntestedKey = async () => {
    const key = keyInput.trim();
    if (!key) return;
    const next = latest.current;
    if (await save(next, key, uiText("决策模型配置已保存"))) {
      setKeyInput("");
      setTestResult(null);
    }
  };

  const clearKey = async () => {
    if (await save(latest.current, "", uiText("已清除 API Key"))) setKeyInput("");
  };

  const status = saving
    ? { tone: "quiet", text: uiText("保存中…") }
    : !draft.enabled
      ? { tone: "quiet", text: hasKey
        ? uiText("密钥已保存。开启后自动分拣新邮件")
        : uiText("粘贴密钥后会自动测试并保存，修改即生效") }
      : gap === "address"
        ? { tone: "todo", text: uiText("还差服务地址，填好后开始工作") }
        : gap === "model"
          ? { tone: "todo", text: uiText("还差模型名称，填好后开始工作") }
          : gap === "key"
            ? { tone: "todo", text: uiText("还差 API 密钥，填好后开始工作") }
            : showWorking || retrying
              ? { tone: "working", text: uiText("正在分拣新邮件…") }
              : runtime?.error
                ? { tone: "error", text: uiText("分拣已暂停") }
                : runtime?.checkedAt && runtime.decided > 0
                  ? { tone: "ready", text: uiText("已就绪，{0} 分拣了 {1} 封新邮件", clock(runtime.checkedAt), String(runtime.decided)) }
                  : { tone: "ready", text: uiText("已就绪，新邮件会自动分拣") };
  const failure = draft.enabled && !gap && !saving ? runtime?.error : null;

  return (
    <>
      <SettingsCard>
        <SettingsToggleRow
          title={uiText("启用决策模型")}
          description={uiText("用一个又快又省的小模型分拣收件箱。它和 AI 模型各自独立，可以只开其中一个。")}
          checked={draft.enabled}
          onChange={(enabled) => {
            change({ enabled });
            if (enabled && gap === "key") window.requestAnimationFrame(() => keyField.current?.focus());
          }}
        />
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 border-t border-[var(--waftmail-border-subtle)] px-4 py-3">
          <div className="min-w-0 flex-1 basis-48">
            <div className="text-[13px] text-[var(--waftmail-ink)]">{uiText("补分拣已有邮件")}</div>
            <div className="mt-0.5 text-[11px] text-[var(--waftmail-ink-3)]">
              {uiText("处理最近 300 个收件箱会话中的未分拣邮件。")}
            </div>
          </div>
          <PressButton variant="subtle" size="sm"
            disabled={stopping || (!backfilling && (saving || !draft.enabled || !!gap || !(draft.reply || draft.categories || draft.phishing)))}
            onClick={() => void toggleBackfill()}>
            {stopping ? uiText("正在停止…") : backfilling ? uiText("停止补分拣") : uiText("开始补分拣")}
          </PressButton>
        </div>
      </SettingsCard>

      <SettingsCard>
        <div className="px-4 pt-3 pb-3.5">
          <div className="mb-2 text-[13px] text-[var(--waftmail-ink)]">{uiText("服务")}</div>
          <div
            role="radiogroup"
            aria-label={uiText("决策模型服务")}
            className="grid grid-cols-2 sm:grid-cols-4 gap-2"
          >
            {DECISION_SERVICES.map((service) => {
              const chosen = service.id === draft.provider;
              return (
                <button
                  key={service.id}
                  type="button"
                  role="radio"
                  aria-checked={chosen}
                  data-service={service.id}
                  onClick={() => choose(service.id)}
                  className={cn(
                    "relative flex min-h-[54px] flex-col justify-start rounded-[10px] px-2.5 py-2 text-left cursor-default transition-[background-color,box-shadow] duration-150 press-scale focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--waftmail-accent)]",
                    chosen
                      ? "bg-[var(--waftmail-settings-bg)] shadow-[inset_0_0_0_1.5px_var(--waftmail-accent)]"
                      : "bg-[var(--waftmail-settings-control)] hover:bg-[var(--waftmail-settings-control-hover)]"
                  )}
                >
                  <div className="pr-4 text-[12.5px] font-medium leading-snug text-[var(--waftmail-ink)]">
                    {service.id === "jev" ? service.name : uiText(service.name)}
                  </div>
                  <div className="mt-0.5 text-[11px] leading-snug text-[var(--waftmail-ink-3)]">
                    {uiText(service.note)}
                  </div>
                  {chosen && (
                    <Check
                      aria-hidden
                      strokeWidth={2.4}
                      className="absolute right-2 top-2 size-3.5 text-[var(--waftmail-accent)]"
                    />
                  )}
                </button>
              );
            })}
          </div>
          {draft.provider === "tencent" && (
            <p className={cn(HINT, "mt-2.5")}>
              {uiText("腾讯云目前没有专门的决策模型，这里由混元的快速对话模型回答同样的判断题。")}
            </p>
          )}
        </div>

        {draft.provider === "custom" && (
          <SettingsSelectRow
            title={uiText("接口类型")}
            description={
              draft.protocol === "chat"
                ? uiText("任何兼容 OpenAI 的小模型都可以，比如各家的 flash、mini 型号")
                : uiText("服务本身提供决策模型接口（System One）")
            }
            value={draft.protocol}
            onChange={(protocol) => {
              setTestResult(null);
              change({ protocol });
            }}
            options={[
              { value: "chat", label: uiText("对话模型") },
              { value: "systemone", label: uiText("决策模型接口") },
            ]}
          />
        )}

        <div className="px-4 py-3.5 space-y-3">
          {needsAddress && (
            <div className="space-y-1">
              <label htmlFor="decision-address" className={LABEL}>
                {draft.provider === "aliyun" ? "API Host" : uiText("API 基础地址")}
              </label>
              <input
                id="decision-address"
                aria-describedby={draft.provider === "custom" ? "decision-address-hint" : undefined}
                ref={addressField}
                value={draft.address}
                onChange={(e) => setDraft({ ...draft, address: e.target.value })}
                onBlur={commitText}
                onKeyDown={(e) => {
                  if (e.key === "Enter") commitText();
                }}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                placeholder={
                  draft.provider === "aliyun"
                    ? "llm-xxxx.cn-beijing.maas.aliyuncs.com"
                    : draft.protocol === "chat"
                      ? "https://api.example.com/v1"
                      : "https://api.example.com/v1/systemone"
                }
                className={FIELD}
              />
              {draft.provider === "custom" && (
                <p id="decision-address-hint" className={HINT}>
                  {uiText("本机模型可用 HTTP（例如 {0}），局域网和远程模型需用 HTTPS。", "http://localhost:11434/v1")}
                </p>
              )}
              {draft.provider === "aliyun" && (
                <p className={HINT}>
                  {uiText("在百炼控制台的业务空间页复制 API Host，也可以只填业务空间 ID（llm- 开头）。")}
                </p>
              )}
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div className="space-y-1">
              <label htmlFor="decision-model" className={LABEL}>
                {uiText("模型名称 Model")}
              </label>
              <input
                id="decision-model"
                value={draft.model}
                onChange={(e) => setDraft({ ...draft, model: e.target.value })}
                onBlur={commitText}
                onKeyDown={(e) => {
                  if (e.key === "Enter") commitText();
                }}
                spellCheck={false}
                autoCapitalize="off"
                autoCorrect="off"
                placeholder={
                  DECISION_SERVICES.find((s) => s.id === draft.provider)?.model || "gemini-flash / gpt-mini"
                }
                className={FIELD}
              />
            </div>

            <div className="space-y-1">
              <div className="flex h-4 items-center justify-between">
                <label htmlFor="decision-key" className={LABEL}>
                  {uiText("API 密钥")}
                </label>
                {hasKey && (
                  <button
                    type="button"
                    onClick={() => void clearKey()}
                    className="text-[11px] text-[var(--waftmail-red)] hover:underline cursor-default"
                  >
                    {uiText("清除密钥")}
                  </button>
                )}
              </div>
              <input
                id="decision-key"
                ref={keyField}
                type="password"
                value={keyInput}
                onChange={(e) => setKeyInput(e.target.value)}
                onPaste={(e) => {
                  const pasted = e.clipboardData.getData("text").trim();
                  if (!pasted) return;
                  e.preventDefault();
                  setKeyInput(pasted);
                  void test(pasted);
                }}
                onBlur={() => {
                  const key = keyInput.trim();
                  if (key && key !== lastTestedKey.current && !testing) void test(key);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && keyInput.trim()) void test();
                }}
                autoComplete="off"
                placeholder={
                  hasKey ? uiText("••••••••（已保存）") : local ? uiText("本机服务可留空") : "sk-..."
                }
                className={FIELD}
              />
              <KeyPageLink service={draft.provider} />
            </div>
          </div>

          {testResult && (
            <div
              role="status"
              className={cn(
                "rounded-[8px] px-3 py-2 text-[11.5px] flex items-center gap-2",
                testResult.ok
                  ? "bg-[rgba(22,163,74,0.1)] text-[var(--waftmail-green)]"
                  : "bg-[rgba(220,38,38,0.1)] text-[var(--waftmail-red)]"
              )}
            >
              {testResult.ok ? (
                <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
              ) : (
                <AlertCircle className="w-3.5 h-3.5 shrink-0" />
              )}
              <span className="flex-1 truncate">{uiDiagnostic(testResult.message)}</span>
              {testResult.latencyMs > 0 && (
                <span className="tabular-nums opacity-80">{testResult.latencyMs}ms</span>
              )}
              {/* A key that fails the test (for example while offline) can still be kept. */}
              {!testResult.ok && keyInput.trim() && (
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => void saveUntestedKey()}
                  className="shrink-0 font-medium underline-offset-2 hover:underline cursor-default"
                >
                  {uiText("仍然保存")}
                </button>
              )}
            </div>
          )}

          <AnimatePresence initial={false}>
            {failure && (
              <motion.div
                key="sorting-failure"
                initial={{ gridTemplateRows: "0fr", opacity: 0 }}
                animate={{ gridTemplateRows: "1fr", opacity: 1 }}
                exit={{ gridTemplateRows: "0fr", opacity: 0 }}
                transition={{ duration: 0.2, ease: EASE_APPLE }}
                className="grid"
              >
                <div className="min-h-0 overflow-hidden">
                  <div
                    role="alert"
                    data-decision-failure
                    title={runtime?.detail || undefined}
                    className="flex items-start gap-2 rounded-[8px] bg-[rgba(220,38,38,0.1)] px-3 py-2 text-[11.5px] leading-snug text-[var(--waftmail-red)]"
                  >
                    <AlertCircle className="mt-px h-3.5 w-3.5 shrink-0" />
                    <span className="min-w-0 flex-1">
                      {uiDiagnostic(failure)}
                      {runtime?.failedAt ? (
                        <span className="ml-1.5 tabular-nums opacity-70">{clock(runtime.failedAt)}</span>
                      ) : null}
                    </span>
                    <button
                      type="button"
                      disabled={retrying}
                      onClick={() => void retrySorting()}
                      className="inline-flex shrink-0 items-center gap-1 font-medium underline-offset-2 hover:underline disabled:opacity-60 cursor-default"
                    >
                      <RotateCw className={cn("h-3 w-3", retrying && "animate-spin")} />
                      {retrying ? uiText("重试中…") : uiText("重试")}
                    </button>
                  </div>
                </div>
              </motion.div>
            )}
          </AnimatePresence>

          <div className="flex items-center justify-between gap-2 pt-0.5">
            <span
              data-decision-status={status.tone}
              className={cn(
                "flex min-w-0 items-center gap-1.5 text-[11px]",
                status.tone === "ready"
                  ? "text-[var(--waftmail-green)]"
                  : status.tone === "todo"
                    ? "text-[var(--waftmail-amber)]"
                    : status.tone === "error"
                      ? "text-[var(--waftmail-red)]"
                      : status.tone === "working"
                        ? "text-[var(--waftmail-accent-text)]"
                        : "text-[var(--waftmail-ink-3)]"
              )}
            >
              {status.tone !== "quiet" && (
                <span
                  aria-hidden
                  className={cn(
                    "size-[6px] shrink-0 rounded-full bg-current",
                    status.tone === "working" && "waftmail-ai-breathe"
                  )}
                />
              )}
              <AnimatePresence mode="wait" initial={false}>
                <motion.span
                  key={status.text}
                  initial={{ opacity: 0, y: 2 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0, y: -2 }}
                  transition={{ duration: 0.12, ease: EASE_APPLE }}
                  className="min-w-0"
                >
                  {status.text}
                </motion.span>
              </AnimatePresence>
            </span>
            <PressButton variant="subtle" size="sm" disabled={testing} onClick={() => void test()}>
              {testing ? uiText("测试中…") : uiText("测试连接")}
            </PressButton>
          </div>
        </div>
      </SettingsCard>

      <SettingsCard>
        <SettingsToggleRow
          title={uiText("待回复")}
          description={uiText("在收件箱筛选出对方等你答复的邮件")}
          checked={draft.reply}
          onChange={(reply) => change({ reply })}
        />
        <SettingsToggleRow
          title={uiText("邮件分类")}
          description={uiText("按往来邮件、通知、订阅、账单、验证码、推广归类，可在收件箱按类查看")}
          checked={draft.categories}
          onChange={(categories) => change({ categories })}
        />
        <SettingsToggleRow
          title={uiText("发送前检查附件")}
          description={uiText("正文提到附件却没有添加时提醒一次。会把草稿的主题和正文发给决策模型")}
          checked={draft.sendCheck}
          onChange={(sendCheck) => change({ sendCheck })}
        />
        <SettingsToggleRow
          title={uiText("可疑邮件提示")}
          description={uiText("在安全卡片里补充提示。风险等级仍由本地规则判断，不会把邮件标为安全")}
          checked={draft.phishing}
          onChange={(phishing) => change({ phishing })}
        />
      </SettingsCard>

      <p className={cn(HINT, "px-1")}>
        {uiText(
          "收到的邮件只发送发件人名称和域名、脱敏后的主题与正文摘录、链接域名，范围是收件箱最新的 300 个会话；本地规则能判断的邮件不会发送。服务出错或超时时这些功能会跳过，不影响收发邮件。"
        )}
      </p>
    </>
  );
}
