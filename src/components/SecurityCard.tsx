import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { DEFAULT_UI_LANGUAGE, type UiLanguage } from "@/i18n/languages";
import { useEffect, useRef, useState } from "react";
import {
  ShieldCheck,
  ShieldAlert,
  Sparkles,
  RefreshCw,
  AlertTriangle,
  Ban,
  Settings2,
  X,
  ChevronRight,
} from "lucide-react";
import { toast } from "sonner";
import { api } from "@/lib/tauri";
import { checksFor, senderChecks } from "@/lib/senderChecks";
import { confirmMailAction } from "@/lib/mailConfirmation";
import { securityFindingDetail, securitySummary } from "@/lib/securityText";
import { ModalDialog } from "@/components/ModalDialog";
import { useDecisionPhishingHints } from "@/hooks/useDecisionPhishingHints";
import { restoreTitle } from "@/lib/moveTargets";
import { useWaftmailSelect, useWaftmailStore } from "@/store/useWaftmailStore";
import { useJsonStable } from "@/hooks/useJsonStable";
import { PressButton } from "@/components/motion/PressButton";
import { cn } from "@/lib/cn";
import type { AiConfig, MessageDetail, SecurityAnalysis, SenderDomainAuth } from "@/types/mail";

const AI_REVIEW_CONSENT_KEY = "waftmail.aiReviewConsent";

/** The service that receives the excerpt; a different model at the same address is the same service. */
function aiServiceKey(cfg: AiConfig) {
  return cfg.baseUrl.trim().replace(/\/+$/, "").toLowerCase();
}

function consentedAiServices(): string[] {
  try {
    const saved: unknown = JSON.parse(window.localStorage.getItem(AI_REVIEW_CONSENT_KEY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((item): item is string => typeof item === "string") : [];
  } catch {
    return [];
  }
}

/** Turning on automatic AI review is consent already; otherwise each service is asked once. */
function hasAiReviewConsent(cfg: AiConfig) {
  return cfg.autoAnalyzePhishing || consentedAiServices().includes(aiServiceKey(cfg));
}

function rememberAiReviewConsent(cfg: AiConfig) {
  const services = consentedAiServices();
  if (services.includes(aiServiceKey(cfg))) return;
  try {
    window.localStorage.setItem(AI_REVIEW_CONSENT_KEY, JSON.stringify([...services, aiServiceKey(cfg)]));
  } catch {
    // Without storage the question simply comes back next time.
  }
}

function healthStatusText(
  val: boolean | null | undefined,
  yes = uiText("正常"),
  no = uiText("缺失")
): { text: string; tone: "ok" | "bad" | "muted" } {
  if (val === true) return { text: yes, tone: "ok" };
  if (val === false) return { text: no, tone: "bad" };
  return { text: uiText("未知"), tone: "muted" };
}

function summarizeReasons(analysis: SecurityAnalysis, language: UiLanguage): string {
  const tags: string[] = [];
  for (const f of analysis.findings) {
    if (f.severity === "info") continue;
    if (f.category === "homoglyph" && !tags.includes("同形字伪装")) {
      tags.push("同形字伪装");
    } else if (f.id.startsWith("brand-")) {
      // Only danger-level evidence is called impersonation; a mere brand mention is "to verify".
      const tag = f.severity === "danger" ? "仿冒品牌" : "品牌存疑";
      if (!tags.includes(tag)) tags.push(tag);
    } else if (f.category === "link" && !tags.includes("异常链接")) {
      tags.push("异常链接");
    } else if (f.category === "domain" && !tags.includes("域名异常")) {
      tags.push("域名异常");
    } else if (f.category === "content" && !tags.includes("社工话术")) {
      tags.push("社工话术");
    }
    if (tags.length >= 3) break;
  }
  return tags.length > 0 ? tags.map((tag) => uiText(tag)).join(" · ") : securitySummary(language, analysis);
}

export function SecurityCard({
  message,
  expanded = true,
  blockedTrackers = 0,
  trackerVendors = [],
  onLocalAnalysis,
}: {
  message: MessageDetail;
  expanded?: boolean;
  blockedTrackers?: number;
  trackerVendors?: string[];
  onLocalAnalysis?: (analysis: SecurityAnalysis) => void;
}) {
  const language = useUiLanguage();
  const { id: messageId } = message;
  const {
    aiConfig: latestAiConfig,
    setSettingsOpen,
    refreshAll,
  } = useWaftmailSelect(
    "aiConfig",
    "setSettingsOpen",
    "refreshAll"
  );
  // A refresh replaces the message and the settings with freshly decoded copies. The check
  // below starts over when the assessment or the AI settings change, not when an equal
  // copy arrives (marking the mail read, a star, a new unread count).
  const initialAnalysis = useJsonStable(message.securityAnalysis);
  const aiConfig = useJsonStable(latestAiConfig);
  const accountId = message.accountId;
  const accountCanVerify = useWaftmailStore((state) => {
    const account = state.accounts.find((item) => item.id === accountId);
    return account?.authMethod === "oauth" && ["gmail", "outlook"].includes(account.provider);
  });
  const [analysis, setAnalysis] = useState<SecurityAnalysis | null>(initialAnalysis ?? null);
  const [loading, setLoading] = useState(false);
  const [aiLoading, setAiLoading] = useState(false);
  const [aiError, setAiError] = useState(false);
  const [moving, setMoving] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const decisionHints = useDecisionPhishingHints(messageId, !message.isDraft && (expanded || modalOpen));
  const hasDecisionHints = decisionHints.length > 0;
  const authKey = JSON.stringify([messageId, message.bodyVersion, message.from.email, message.subject, message.rfcMessageId]);
  const [authCheck, setAuthCheck] = useState<{ key: string; result: SenderDomainAuth | "pending" } | null>(null);
  const request = useRef(0);
  const cached = senderChecks.get(messageId)?.auth;
  const auth = authCheck?.key === authKey ? authCheck.result : cached?.key === authKey ? cached.result ?? null : null;
  const canVerify = !message.isDraft && accountCanVerify;
  const authLabel = auth === "providerDmarcFail" ? uiText("发件域验证失败")
    : auth === "providerDmarcPass" || auth === "alignedDkimPass" ? uiText("发件域已验证") : uiText("发件身份未验证");
  const verifySender = async (quiet = false) => {
    const ticket = ++request.current;
    const key = authKey;
    const checks = checksFor(messageId, accountId);
    const active = checks.auth = { key, result: checks.auth?.key === key ? checks.auth.result : undefined };
    setAuthCheck({ key, result: "pending" });
    try {
      const result = await api.verifySenderDomain(messageId);
      active.result = result;
      if (request.current === ticket) setAuthCheck({ key, result });
    } catch (error) {
      if (request.current === ticket) {
        setAuthCheck(null);
        if (!quiet) toast.error(uiDiagnostic(error));
      }
    }
  };

  const lookupDomainRecords = async (quiet = false) => {
    setLoading(true);
    try {
      const res = await api.analyzeEmailSecurity(messageId, true, false);
      if (res.messageId === messageId) setAnalysis(res);
      if (quiet) return;
      if (res.domainHealth.checkedLive) toast.success(uiText("已查询发件域名记录"));
      else toast.info(uiText("域名记录暂不可用"));
    } catch (e) {
      if (!quiet) toast.error(uiDiagnostic(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    let cancelled = false;
    setAnalysis(initialAnalysis ?? null);
    setAiError(false);
    const autoAi = !!(expanded && !message.isSpam && aiConfig?.enabled && aiConfig.autoAnalyzePhishing);
    const checkLocal = expanded && !initialAnalysis;
    setLoading(checkLocal);
    setAiLoading(autoAi);
    if (!checkLocal && !autoAi) {
      return;
    }
    const fetchLocal = checkLocal
      ? api.analyzeEmailSecurity(messageId, false, false)
      : Promise.resolve(initialAnalysis);
    void fetchLocal
      .then((res) => {
        if (!cancelled && res?.messageId === messageId) {
          setAnalysis(res);
          if (checkLocal) onLocalAnalysis?.(res);
        }
      })
      .catch(() => {})
      .finally(() => { if (!cancelled) setLoading(false); });
    if (autoAi) void fetchLocal
      .then(() => api.analyzeEmailSecurity(messageId, false, true, language))
      .then((res) => { if (!cancelled && res.messageId === messageId) setAnalysis(res); })
      .catch(() => { if (!cancelled) setAiError(true); })
      .finally(() => { if (!cancelled) setAiLoading(false); });
    return () => { cancelled = true; };
  }, [messageId, initialAnalysis, expanded, message.isSpam, aiConfig, onLocalAnalysis, language]);

  const suspicious = analysis?.riskLevel === "caution" || analysis?.riskLevel === "danger";
  const domainChecked = analysis?.domainHealth.checkedLive ?? true;
  useEffect(() => {
    if (!expanded || !suspicious || message.isDraft) return;
    const checks = checksFor(messageId, accountId);
    if (canVerify && checks.auth?.key !== authKey) {
      void verifySender(true);
    }
    if (!domainChecked && !checks.dns) {
      checks.dns = true;
      void lookupDomainRecords(true);
    }
  }, [expanded, suspicious, message.isDraft, canVerify, authKey, domainChecked, messageId, accountId]);

  const reviewWithAi = async () => {
    if (!aiConfig?.enabled) {
      toast.info(uiText("请先在「设置 → AI 助手」启用并配置模型"));
      setModalOpen(false);
      setSettingsOpen(true, "ai");
      return;
    }
    if (!hasAiReviewConsent(aiConfig)) {
      const scope = uiText("会发送发件域名、脱敏主题与正文摘录、链接域名和本地规则名称。AI 只提供复核意见。");
      const accepted = await confirmMailAction({
        title: uiText("将脱敏摘录用于 AI 复核？"),
        // Chinese and Japanese sentences join without a space.
        reason: scope + (/[。！？]$/.test(scope) ? "" : " ") + uiText("同意后，这个服务以后复核时不再询问。"),
        rows: [
          { label: uiText("服务"), value: aiConfig.baseUrl },
          { label: uiText("模型"), value: aiConfig.model },
        ],
        cancel: uiText("返回邮件"),
        accept: uiText("开始复核"),
      });
      if (!accepted) return;
      rememberAiReviewConsent(aiConfig);
    }
    setAiError(false);
    setAiLoading(true);
    try {
      const res = await api.analyzeEmailSecurity(messageId, true, true, language);
      setAnalysis(res);
      toast.success(uiText("已获取 AI 复核意见"));
    } catch (e) {
      setAiError(true);
      toast.error(uiDiagnostic(e));
    } finally {
      setAiLoading(false);
    }
  };

  const handleSpam = async (spam: boolean) => {
    if (moving) return;
    setMoving(true);
    try {
      if (spam && !await confirmMailAction({
        title: uiText("将这封邮件移入垃圾邮件？"),
        reason: uiText("此操作只影响下面这封邮件。"),
        rows: [
          { label: uiText("主题"), value: message.subject },
          { label: uiText("发件人"), value: message.from.email },
        ],
        cancel: uiText("返回邮件"),
        accept: uiText("移入垃圾邮件"),
      })) return;
      const report = await api.setMessageSpam(messageId, spam);
      setModalOpen(false);
      if (spam) {
        toast.success(uiText("已将这封邮件移入垃圾邮件"), {
          duration: 7000,
          action: {
            label: uiText("撤销"),
            onClick: async () => {
              try {
                const restored = await api.undoMessageSpam(messageId);
                if (restored) {
                  await refreshAll();
                  const { folders, accounts } = useWaftmailStore.getState();
                  toast.success(restoreTitle(restored, folders, accounts) ?? uiText("已移出垃圾邮件"));
                } else {
                  toast.info(uiText("撤销期已结束，可在垃圾邮件中恢复这封邮件。"));
                }
              } catch (e) {
                toast.error(uiDiagnostic(e));
              }
            },
          },
        });
      } else {
        const { folders, accounts } = useWaftmailStore.getState();
        toast.success(restoreTitle(report, folders, accounts) ?? uiText("已移出垃圾邮件"));
      }
      await refreshAll();
    } catch (e) {
      toast.error(uiDiagnostic(e));
    } finally {
      setMoving(false);
    }
  };

  const trackerLabel = trackerVendors.includes("微型远程图片") ? uiText("疑似追踪资源") : uiText("追踪像素");
  const vendorNames = new Intl.ListFormat(language).format(trackerVendors.map(uiDiagnostic));
  const blockedLabel = uiText("已拦截 {0} 个{1}", blockedTrackers, trackerLabel);
  const vendorTitle =
    blockedTrackers > 0 && vendorNames
      ? uiText("已拦截{0}（{1}）", trackerLabel, vendorNames)
      : undefined;

  if (!analysis && !hasDecisionHints && loading) {
    return (
      <div
        title={vendorTitle}
        className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] px-2.5 py-1 text-[11px] text-[var(--waftmail-ink-3)]"
      >
        <ShieldCheck className="w-3.5 h-3.5 animate-pulse shrink-0" />
        <span className="shrink-0">{uiText("安全核验中…")}</span>
        {blockedTrackers > 0 && (
          <>
            <span className="opacity-50 shrink-0">·</span>
            <span className="truncate">{blockedLabel}</span>
          </>
        )}
      </div>
    );
  }

  if (!analysis && !hasDecisionHints) {
    if (blockedTrackers > 0) {
      return (
        <div
          title={vendorTitle}
          className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] px-2.5 py-1 text-[11px] text-[var(--waftmail-ink-3)]"
        >
          <ShieldCheck className="w-3.5 h-3.5 text-[var(--waftmail-green)] shrink-0" />
          <span className="truncate">{uiText("本封邮件的风险检查暂不可用 · {0}", blockedLabel)}</span>
        </div>
      );
    }
    return <span className="text-xs text-[var(--waftmail-ink-3)]">{uiText("本封邮件的风险检查暂不可用")}</span>;
  }

  const isDanger = analysis?.riskLevel === "danger";
  const isCaution = analysis?.riskLevel === "caution";
  const isSafe = analysis?.riskLevel === "safe";
  const showAdvisory = !analysis || (isSafe && (hasDecisionHints || auth === "providerDmarcFail"));
  const aiReview = (analysis?.aiReview?.language ?? DEFAULT_UI_LANGUAGE) === language
    ? analysis?.aiReview
    : undefined;

  const domainHealth = analysis?.domainHealth;
  const mxState = healthStatusText(domainHealth?.hasMx);
  const spfState = healthStatusText(domainHealth?.hasSpf, uiText("已设"), uiText("缺失"));
  const dmarcState = domainHealth?.dmarcPolicy
    ? {
        text: domainHealth.dmarcPolicy === "reject" ? uiText("严格") : uiText("宽松"),
        tone: "ok" as const,
      }
    : healthStatusText(
        // "缺失" only when the lookup succeeded and found no record; a failed lookup is unknown.
        domainHealth?.dmarcFound === false ? false : null,
        uiText("已设"),
        uiText("缺失")
      );
  // Plain internationalised domains are normal; only flag the punycode form on a homoglyph hit.
  const hasHomoglyph = analysis?.findings.some(
    (f) => f.category === "homoglyph" && f.severity !== "info"
  );
  const aiStatus = aiLoading ? uiText("AI 复核中…") : aiError ? uiText("AI 复核暂不可用") : null;
  // The verified domain is named, so a look-alike domain that signs its own mail is not
  // mistaken for the brand it imitates.
  const authNote = auth === "pending" ? uiText("正在核验发件域…")
    : auth === "providerDmarcFail" ? uiText("发件域验证失败")
    : auth === "providerDmarcPass" || auth === "alignedDkimPass"
      ? uiText("已验证发件域 {0}", message.from.email.split("@").pop() ?? "")
      : null;

  return (
    <>
      {!analysis || isSafe ? (
        /* Whisper-quiet single pill on normal safe emails */
        <button
          type="button"
          title={vendorTitle}
          aria-haspopup="dialog"
          onClick={() => setModalOpen(true)}
          className="inline-flex max-w-full items-center gap-1.5 rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] hover:bg-[var(--waftmail-wash-strong)] px-2.5 py-1 text-[11px] font-medium text-[var(--waftmail-ink-2)] transition-colors press-scale cursor-default"
        >
          {auth === "providerDmarcFail" || hasDecisionHints
            ? <ShieldAlert className="w-3.5 h-3.5 text-[var(--waftmail-amber)] shrink-0" />
            : <ShieldCheck className="w-3.5 h-3.5 text-[var(--waftmail-green)] shrink-0" />}
          <span className="shrink-0">
            {auth === "providerDmarcFail" ? uiText("发件域验证失败") : hasDecisionHints ? uiText("模型提示需核实") : uiText("未发现明显风险")}
          </span>
          <span className="truncate text-[var(--waftmail-ink-3)]">· {auth === "providerDmarcFail" ? uiText("请核对发件地址") : authLabel}</span>
          {blockedTrackers > 0 && (
            <>
              <span className="text-[var(--waftmail-ink-3)] opacity-50 shrink-0">
                ·
              </span>
              <span className="text-[var(--waftmail-ink-3)] font-normal truncate">
                {blockedLabel}
              </span>
            </>
          )}
          <ChevronRight className="w-3 h-3 text-[var(--waftmail-ink-3)] shrink-0" />
        </button>
      ) : (
        /* Compact 1-line alert bar — never pushes email body off screen */
        <div
          className={cn(
            "rounded-xl border px-3.5 py-2 flex flex-wrap items-center justify-between gap-2 transition-colors",
            isDanger
              ? "border-[rgba(220,38,38,0.22)] bg-[rgba(220,38,38,0.06)]"
              : "border-[rgba(217,119,6,0.22)] bg-[rgba(217,119,6,0.06)]"
          )}
        >
          <div className="flex items-center gap-2 min-w-0">
            {isDanger ? (
              <ShieldAlert className="w-4 h-4 text-[var(--waftmail-red)] shrink-0" />
            ) : (
              <AlertTriangle className="w-4 h-4 text-[var(--waftmail-amber)] shrink-0" />
            )}
            <span
              className={cn(
                "text-[12.5px] font-semibold shrink-0",
                isDanger ? "text-[var(--waftmail-red)]" : "text-[var(--waftmail-amber)]"
              )}
            >
              {isDanger ? uiText("高危钓鱼风险") : uiText("需谨慎核实")}
            </span>
            <span className="text-[12px] text-[var(--waftmail-ink-2)] truncate">
              {summarizeReasons(analysis, language)}
              {authNote && ` · ${authNote}`}
              {blockedTrackers > 0 ? ` · ${blockedLabel}` : ""}
            </span>
          </div>

          <div className="flex min-w-0 flex-wrap items-center gap-1">
            <button
              type="button"
              aria-haspopup="dialog"
              onClick={() => setModalOpen(true)}
              className="rounded-md px-2 py-1 text-[11.5px] font-medium text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-wash-strong)] transition-colors press-scale cursor-default"
            >
              {uiText("查看详情")}
            </button>
            {!aiReview && (
              <button
                type="button"
                disabled={aiLoading}
                onClick={() => void reviewWithAi()}
                className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11.5px] font-medium text-[var(--waftmail-accent-text)] hover:bg-[var(--waftmail-accent-soft)] transition-colors press-scale cursor-default disabled:opacity-50"
              >
                <Sparkles className="w-3 h-3" />
                <span>{aiLoading ? uiText("分析中…") : uiText("AI 复核")}</span>
              </button>
            )}
            {!message.isSpam && !message.isDraft && <button
              type="button"
              disabled={moving}
              onClick={() => void handleSpam(true)}
              className="rounded-md px-2 py-1 text-[11.5px] font-medium text-[var(--waftmail-red)] hover:bg-[rgba(220,38,38,0.12)] transition-colors press-scale cursor-default"
            >
              {uiText("这封移入垃圾")}
            </button>}
          </div>
        </div>
      )}
      {aiStatus && <span className="ml-2 text-xs text-[var(--waftmail-ink-3)]" role="status">{aiStatus}</span>}
      {message.isSpam && (
        <button type="button" disabled={moving} onClick={() => void handleSpam(false)}
          className="ml-2 text-xs underline text-[var(--waftmail-accent-text)]">
          {uiText("不是垃圾邮件")}
        </button>
      )}

      <ModalDialog
        open={modalOpen}
        onOpenChange={setModalOpen}
        label={uiText("邮件安全详情")}
        backdropClassName="z-[230] bg-black/40"
        panelClassName="flex max-h-full w-full max-w-[468px] flex-col overflow-hidden rounded-2xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] shadow-[var(--waftmail-modal-shadow)]"
      >
        {/* Modal Header */}
        <div className="shrink-0 px-5 pt-4 pb-3.5 border-b border-[var(--waftmail-border-subtle)] flex items-start justify-between gap-3">
          <div className="space-y-1 min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              {isDanger ? (
                <ShieldAlert className="w-4 h-4 text-[var(--waftmail-red)] shrink-0" />
              ) : isCaution || showAdvisory ? (
                <AlertTriangle className="w-4 h-4 text-[var(--waftmail-amber)] shrink-0" />
              ) : (
                <ShieldCheck className="w-4 h-4 text-[var(--waftmail-green)] shrink-0" />
              )}
              <span className="text-[14px] font-semibold text-[var(--waftmail-ink)]">
                {isDanger
                  ? uiText("高危钓鱼警报")
                  : isCaution
                  ? uiText("发件来源需谨慎核实")
                  : showAdvisory ? uiText("邮件安全详情") : uiText("本封邮件未发现明显风险")}
              </span>
              {analysis && <span
                className={cn(
                  "shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium tabular-nums",
                  isDanger
                    ? "bg-[rgba(220,38,38,0.12)] text-[var(--waftmail-red)]"
                    : isCaution
                    ? "bg-[rgba(217,119,6,0.12)] text-[var(--waftmail-amber)]"
                    : showAdvisory ? "bg-[var(--waftmail-wash)] text-[var(--waftmail-ink-2)]"
                    : "bg-[rgba(22,163,74,0.12)] text-[var(--waftmail-green)]"
                )}
              >
                {showAdvisory ? uiText("本地风险分 {0}/100", analysis.score) : uiText("风险分 {0}/100", analysis.score)}
              </span>}
            </div>
            <p className="text-[12px] text-[var(--waftmail-ink-2)] leading-relaxed">
              {!analysis ? (loading ? uiText("安全核验中…") : uiText("本封邮件的风险检查暂不可用"))
                : showAdvisory ? uiText("本地规则未发现明显风险") : securitySummary(language, analysis)}
            </p>
          </div>

          <PressButton size="icon" aria-label={uiText("关闭")} onClick={() => setModalOpen(false)}>
            <X className="w-4 h-4" />
          </PressButton>
        </div>

        {/* Body */}
        <div className="waftmail-scroll min-h-0 overflow-y-auto p-5 space-y-4">
          {hasDecisionHints && (
            <section className="space-y-1.5 text-xs">
              <h3 className="flex items-center gap-1.5 font-semibold text-[var(--waftmail-ink)]">
                <Sparkles aria-hidden className="size-3.5 text-[var(--waftmail-amber)]" />
                {uiText("决策模型提示")}
              </h3>
              <ul className="waftmail-selectable list-disc space-y-1 pl-5 text-[var(--waftmail-ink-2)]">
                {decisionHints.map((hint) => <li key={hint}>{uiText(hint)}</li>)}
              </ul>
              <p className="text-[11px] text-[var(--waftmail-ink-2)]">{uiText("仅供参考，风险等级仍由本地规则判断。")}</p>
            </section>
          )}
          {/* Unified 4-cell Domain Health Segmented Strip */}
          {domainHealth && <div className="space-y-1.5">
            <div className="flex items-center justify-between text-[11px] text-[var(--waftmail-ink-3)]">
              <span>
                {uiText("发件域名探测 ·")} {domainHealth.domain || uiText("未知")}
              </span>
              {domainHealth.punycode && (
                <span
                  className={cn(
                    "font-mono text-[10.5px]",
                    hasHomoglyph
                      ? "text-[var(--waftmail-red)]"
                      : "text-[var(--waftmail-ink-3)]"
                  )}
                >
                  {domainHealth.punycode}
                </span>
              )}
            </div>
            <div className="mb-3 space-y-1 text-xs text-[var(--waftmail-ink-2)]">
              <p className={auth === "providerDmarcFail" ? "font-medium text-[var(--waftmail-amber)]" : "font-medium"}>{authLabel}</p>
              <p>{auth === "providerDmarcPass" ? uiText("已验证收件服务商的签名，该签名记录本封邮件通过 DMARC。")
                : auth === "providerDmarcFail" ? uiText("收件服务商签名记录为 DMARC 失败。转发可能影响认证，请独立核对敏感请求。")
                : auth === "alignedDkimPass" ? uiText("已在本机验证覆盖原邮件的 DKIM 签名，签名域与发件域一致。")
                : auth === "unknown" ? uiText("本封原件中暂无可核实的发件域认证结果。")
                : uiText("本封邮件尚无可信的 SPF、DKIM 或 DMARC 认证结果。")}</p>
              {canVerify && <>
                <p>{uiText("从邮箱读取原件在本机验签，通过加密 DNS 查询签名公钥。")}</p>
                <button type="button" disabled={auth === "pending"} onClick={() => void verifySender()}
                  className="font-medium text-[var(--waftmail-accent-text)] underline">
                  {auth === "pending" ? uiText("正在核验…") : uiText("核验这封邮件的发件域")}
                </button>
              </>}
            </div>
            <div className="grid grid-cols-3 divide-x divide-[var(--waftmail-border-subtle)] rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-list-bg)]">
              {[
                { label: uiText("MX 记录"), state: mxState },
                { label: uiText("SPF 域记录"), state: spfState },
                { label: uiText("DMARC 策略"), state: dmarcState },
              ].map((cell) => (
                <div key={cell.label} className="px-2.5 py-2 text-center">
                  <div className="text-[10.5px] text-[var(--waftmail-ink-3)]">
                    {cell.label}
                  </div>
                  <div
                    className={cn(
                      "text-[11.5px] font-medium mt-0.5",
                      cell.state.tone === "ok"
                        ? "text-[var(--waftmail-green)]"
                        : cell.state.tone === "bad"
                        ? "text-[var(--waftmail-red)]"
                        : "text-[var(--waftmail-ink-3)]"
                    )}
                  >
                    {cell.state.text}
                  </div>
                </div>
              ))}
            </div>
          </div>}

          {blockedTrackers > 0 && (
            <div className="flex items-center justify-between gap-3 rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-list-bg)] px-3.5 py-2 text-[11.5px]">
              <div className="flex items-center gap-1.5 text-[var(--waftmail-ink)] font-medium shrink-0">
                <ShieldCheck className="w-3.5 h-3.5 text-[var(--waftmail-green)]" />
                <span>{uiText("隐私追踪拦截")}</span>
              </div>
              <div className="text-[var(--waftmail-ink-2)] truncate text-right">
                {blockedLabel}
                {vendorNames
                  ? "（" + vendorNames + "）"
                  : ""}
              </div>
            </div>
          )}

          {/* Flat Hairline-Divided Findings List */}
          {analysis && analysis.findings.length > 0 && (
            <div className="rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-paper)] divide-y divide-[var(--waftmail-border-subtle)]">
              {analysis.findings.map((item) => (
                <div key={item.id} className="px-3.5 py-2.5 flex gap-2.5">
                  <span
                    className={cn(
                      "mt-1.5 w-1.5 h-1.5 rounded-full shrink-0",
                      item.severity === "danger"
                        ? "bg-[var(--waftmail-red)]"
                        : item.severity === "warn"
                        ? "bg-[var(--waftmail-amber)]"
                        : "bg-[var(--waftmail-green)]"
                    )}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="text-[12px] font-medium text-[var(--waftmail-ink)]">
                      {uiDiagnostic(item.title)}
                    </div>
                    <div className="text-[11.5px] text-[var(--waftmail-ink-2)] mt-0.5 leading-relaxed waftmail-selectable">
                      {securityFindingDetail(language, item)}
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )}

          {analysis?.recommendation && (
            <div className="text-[11.5px] text-[var(--waftmail-ink-2)] bg-[var(--waftmail-wash)] rounded-lg px-3 py-2">
              {uiText("建议：{0}", uiDiagnostic(analysis.recommendation))}
            </div>
          )}
          {aiReview && (
            <div className="rounded-lg border border-[var(--waftmail-border-subtle)] px-3 py-2 text-xs">
              <div className="mb-1 font-medium text-[var(--waftmail-ink)]">{uiText("AI 辅助意见")}</div>
              <p className="text-[var(--waftmail-ink-2)] waftmail-selectable">{aiReview.note}</p>
            </div>
          )}
        </div>

        {/* Footer Actions */}
        <div className="shrink-0 px-5 py-3 border-t border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-list-bg)] flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-1">
            <PressButton
              size="sm"
              disabled={loading}
              onClick={() => void lookupDomainRecords()}
            >
              <RefreshCw
                className={cn("w-3 h-3", loading && "animate-spin")}
              />
              <span title={uiText("通过公共 DNS 解析器查询发件域名的 MX、SPF 和 DMARC 记录")}>{uiText("查询域名记录")}</span>
            </PressButton>

            {!aiConfig?.enabled && (
              <PressButton
                size="sm"
                onClick={() => {
                  setModalOpen(false);
                  setSettingsOpen(true, "ai");
                }}
              >
                <Settings2 className="w-3 h-3" />
                <span>{uiText("配置 AI")}</span>
              </PressButton>
            )}
          </div>

          <div className="flex items-center gap-1.5">
            <PressButton
              size="sm"
              variant="subtle"
              disabled={aiLoading}
              onClick={() => void reviewWithAi()}
            >
              <Sparkles className="w-3 h-3 text-[var(--waftmail-accent)]" />
              <span>{aiLoading ? uiText("AI 复核中…") : uiText("AI 深度复核")}</span>
            </PressButton>

            {(isDanger || isCaution) && !message.isSpam && !message.isDraft && (
              <PressButton
                size="sm"
                variant="danger"
                disabled={moving}
                onClick={() => void handleSpam(true)}
              >
                <Ban className="w-3 h-3" />
                <span>{uiText("将这封邮件移入垃圾邮件")}</span>
              </PressButton>
            )}
          </div>
        </div>
      </ModalDialog>
    </>
  );
}
