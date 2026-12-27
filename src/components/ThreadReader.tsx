import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { escapeText, latestReplyMessage, type ComposeAction } from "@/lib/reply";
import { openMailLink } from "@/lib/mailConfirmation";
import { deleteEntry } from "@/lib/deleteEntry";
import { canPreviewImage, openAttachment, saveAttachments } from "@/lib/attachmentActions";
import { readMessageBody, useDefaultRemoteImages, useMessageBody } from "@/lib/messageBody";
import {
  memo,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { AnimatePresence, motion } from "motion/react";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import {
  Archive,
  Clock,
  Trash2,
  Star,
  Mail,
  MailOpen,
  Reply,
  ReplyAll,
  Forward,
  ImageOff,
  Paperclip,
  KeyRound,
  Copy,
  Check,
  SunMoon,
  ChevronDown,
  ChevronRight,
  BellOff,
  ArrowLeft,
  ExternalLink,
  Download,
  SquarePen,
  Ban,
  Search,
  MoreHorizontal,
  ListTodo,
  FileDown,
  FileCode2,
  Printer,
  FolderInput,
  Loader2,
  X,
  Inbox,
  Send,
  Tag,
  RotateCcw,
} from "lucide-react";
import { toast } from "sonner";
import { useWaftmailSelect, useWaftmailStore } from "@/store/useWaftmailStore";
import { useJsonStable } from "@/hooks/useJsonStable";
import { PressButton } from "@/components/motion/PressButton";
import { DELETE_KEY, PRIMARY_MODIFIER } from "@/components/KeyCap";
import { TranslateToggleIcon } from "@/components/motion/TranslateToggleIcon";
import { MailTextActions } from "@/components/MailTextActions";
import { SnoozePopover } from "@/components/SnoozePopover";
import {
  SandboxedEmailFrame,
  type EmailTranslationState,
} from "@/components/SandboxedEmailFrame";
import { MessageRecipients } from "@/components/MessageRecipients";
import { SecurityCard } from "@/components/SecurityCard";
import { AiReplyPopover } from "@/components/AiReplyPopover";
import { getAvatarStyle } from "@/lib/avatarPalette";
import {
  EASE_APPLE,
  SPRING_GENTLE,
  SPRING_SNAPPY,
  SPRING_TACTILE,
  TRANSITION_BASE,
  TRANSITION_FAST,
} from "@/lib/motion";
import {
  formatBytes,
  middleEllipsizeFilename,
  sanitizeMessageHtml,
} from "@/lib/emailSanitizer";
import {
  detectNeedsTranslation,
  isAlreadyInTarget,
  providerLabel as formatProviderLabel,
  resolveTranslationTarget,
} from "@/lib/emailTranslator";
import { api } from "@/lib/tauri";
import { moveOptions, recentMoveTargets, recentRank } from "@/lib/moveTargets";
import { cn } from "@/lib/cn";
import { TriageTag } from "@/components/TriageTag";
import { withYearWhenOlder } from "@/lib/listTime";
import { takeRestoredReader } from "@/lib/releasedView";
import type { AttachmentInfo, MessageDetail } from "@/types/mail";

/** A mailing list the user can leave from the message header. */
function offersUnsubscribe(msg: MessageDetail) {
  return !msg.isDraft && /(?:https:\/\/|mailto:)/i.test(msg.listUnsubscribe ?? "");
}

/**
 * One click opens the file (images preview in place); hovering a card offers a direct save,
 * and several files can be saved together.
 */
function AttachmentList({
  attachments,
  onPreview,
}: {
  attachments: AttachmentInfo[];
  onPreview: (att: AttachmentInfo) => void;
}) {
  const [busy, setBusy] = useState<ReadonlySet<string>>(() => new Set());
  const track = async (ids: string[], task: () => Promise<void>) => {
    setBusy((prev) => new Set([...prev, ...ids]));
    try {
      await task();
    } finally {
      setBusy((prev) => {
        const next = new Set(prev);
        for (const id of ids) next.delete(id);
        return next;
      });
    }
  };
  const total = attachments.reduce((sum, att) => sum + att.size, 0);

  return (
    <div className="pt-2 space-y-1.5">
      {attachments.length > 1 && (
        <div className="flex items-center gap-2 text-[11.5px] text-[var(--waftmail-ink-3)]">
          <span className="inline-flex items-center gap-1.5">
            <Paperclip className="w-3 h-3" />
            <span>{uiText("{0} 个附件", attachments.length)} · {formatBytes(total)}</span>
          </span>
          <button
            type="button"
            disabled={busy.size > 0}
            onClick={() => void track(attachments.map((att) => att.id), () => saveAttachments(attachments))}
            className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 font-medium text-[var(--waftmail-accent-text)] hover:bg-[var(--waftmail-accent-soft)] press-scale cursor-default disabled:opacity-50"
          >
            <Download className="w-3 h-3" />
            <span>{uiText("全部保存")}</span>
          </button>
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        {attachments.map((att) => {
          const working = busy.has(att.id);
          return (
            <div key={att.id} className="group/att relative w-[232px] max-w-full">
              <button
                type="button"
                disabled={working}
                aria-busy={working}
                onClick={() =>
                  canPreviewImage(att)
                    ? onPreview(att)
                    : void track([att.id], () => openAttachment(att))
                }
                className="flex w-full items-center gap-2.5 rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-list-bg)] py-2 pl-3 pr-10 text-left hover:bg-[var(--waftmail-wash)] press-scale cursor-default disabled:pointer-events-none"
              >
                <span className="w-8 h-9 rounded-lg bg-[var(--waftmail-accent-soft)] text-[var(--waftmail-accent-text)] flex items-center justify-center shrink-0">
                  {working ? (
                    <Loader2 className="w-4 h-4 animate-spin motion-reduce:animate-none" />
                  ) : (
                    <Paperclip className="w-4 h-4" />
                  )}
                </span>
                <div className="min-w-0 flex-1">
                  <div
                    className="text-[12px] font-medium text-[var(--waftmail-ink)] truncate"
                    title={att.filename}
                  >
                    {middleEllipsizeFilename(att.filename)}
                  </div>
                  <div className="text-[11px] text-[var(--waftmail-ink-3)]">
                    {formatBytes(att.size)}
                  </div>
                </div>
              </button>
              <button
                type="button"
                disabled={working}
                title={uiText("保存至下载")}
                aria-label={uiText("保存至下载")}
                onClick={() => void track([att.id], () => saveAttachments([att]))}
                className="absolute right-2 top-1/2 -translate-y-1/2 inline-flex size-7 items-center justify-center rounded-md text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash-strong)] hover:text-[var(--waftmail-ink)] opacity-0 transition-opacity group-hover/att:opacity-100 focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-[var(--waftmail-accent)] disabled:hidden cursor-default"
              >
                <Download className="w-3.5 h-3.5" />
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

const MessageBodyBlock = memo(function MessageBodyBlock({
  msg,
  isFlat,
  flatThreadId,
  flatCategory,
  flatNeedsReply,
  isDark,
  defaultExpanded,
  blockRemoteImages,
  blockTrackers,
  darkenMessages,
  textZoom,
  flatSubject,
  flatLabels,
  translationTarget,
  translationNonce,
  translationForceRefresh,
  translationProvider,
  onTranslationUpdate,
  onReply,
  onEditDraft,
  onDiscardDraft,
  onPreviewAttachment,
  onUnsubscribe,
  unsubscribing,
}: {
  msg: MessageDetail;
  isFlat: boolean;
  isDark: boolean;
  defaultExpanded: boolean;
  blockRemoteImages: boolean;
  blockTrackers: boolean;
  darkenMessages: boolean;
  textZoom: number;
  flatSubject?: string;
  flatLabels?: string[];
  /** The conversation, and how it was sorted, for the tag next to the subject. */
  flatThreadId?: string;
  flatCategory?: string | null;
  flatNeedsReply?: boolean;
  translationTarget?: string | null;
  translationNonce?: number;
  translationForceRefresh?: boolean;
  translationProvider?: string;
  onTranslationUpdate?: (messageId: string, state: EmailTranslationState) => void;
  onReply: (mode: ComposeAction, msg: MessageDetail) => void;
  onEditDraft: (msg: MessageDetail) => void;
  onDiscardDraft: (msg: MessageDetail) => void;
  onPreviewAttachment: (att: AttachmentInfo) => void;
  /** Absent where leaving the list is not offered, such as in Spam. */
  onUnsubscribe?: (msg: MessageDetail) => void;
  unsubscribing?: boolean;
}) {
  const locale = useUiLanguage();
  const [expanded, setExpanded] = useState(defaultExpanded);
  const bodyId = useId();
  const [copiedOtp, setCopiedOtp] = useState(false);
  const [imagesAllowedFor, setImagesAllowedFor] = useState<number | null>(null);
  const { message: rendered, error, inlineImages } = useMessageBody(msg, expanded || isFlat);
  const version = msg.bodyVersion ?? 0;
  const { allowByDefault, onLocalAnalysis } = useDefaultRemoteImages(msg, blockRemoteImages);
  const allowRemoteImages = allowByDefault || imagesAllowedFor === version;
  const sanitized = useMemo(() => rendered ? sanitizeMessageHtml(rendered, {
    allowRemoteImages,
    blockTrackers,
  }) : null, [rendered, allowRemoteImages, blockTrackers]);
  const messageId = msg.id;
  const reportTranslation = useCallback(
    (state: EmailTranslationState) => onTranslationUpdate?.(messageId, state),
    [onTranslationUpdate, messageId]
  );

  const formattedDate = new Date(msg.date).toLocaleString(locale, withYearWhenOlder(msg.date, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }));

  const visibleAttachments = (rendered?.attachments ?? msg.attachments).filter((attachment) =>
    !attachment.isInline || (!!inlineImages && !attachment.previewDataUrl && /^image\//i.test(attachment.mimeType)
      && !inlineImages.some((image) => image.id === attachment.id))
  );
  const avatarStyle = getAvatarStyle(msg.from.email || msg.from.name, isDark);

  return (
    <article
      data-message-id={msg.id}
      className={cn(
        "group/card transition-colors duration-150",
        isFlat
          ? "py-2"
          : cn(
              "rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)]",
              !expanded && "hover:bg-[var(--waftmail-wash)]/50"
            )
      )}
    >
      {/* Apple Mail 3-Line Single Header / Collapsible Multi-Message Header */}
      <header
        onClick={() => !isFlat && setExpanded((v) => !v)}
        className={cn(
          "flex items-start cursor-default",
          isFlat
            ? "gap-3.5 pt-1 pb-3.5 border-b border-[var(--waftmail-border)] mb-3.5"
            : "gap-3 px-4 py-3"
        )}
      >
        <div
          className={cn(
            "shrink-0 rounded-full flex items-center justify-center font-semibold shadow-[inset_0_0_0_0.5px_rgba(0,0,0,0.08)]",
            isFlat ? "mt-0.5 w-9 h-9 text-[13.5px]" : "mt-0.5 w-7 h-7 text-[11.5px]"
          )}
          style={avatarStyle}
        >
          {(msg.from.name || msg.from.email).slice(0, 1).toUpperCase()}
        </div>

        <div className="min-w-0 flex-1">
          {/* Line 1: Sender + Email + Timestamp */}
          <div className="flex items-center justify-between gap-2 min-h-[20px]">
            <div className={cn("flex items-center gap-2 min-w-0", (msg.isDraft || msg.isSent) && "flex-wrap gap-y-1")}>
              <span
                className={cn(
                  "max-w-[60%] shrink-0 font-semibold text-[var(--waftmail-ink)] truncate",
                  isFlat ? "text-[14px]" : "text-[13.5px]"
                )}
              >
                {msg.from.name || msg.from.email}
              </span>
              {msg.from.email && msg.from.name && (
                <button
                  type="button"
                  title={uiText("点击复制发件人邮箱")}
                  onClick={(e) => {
                    e.stopPropagation();
                    void navigator.clipboard.writeText(msg.from.email);
                    toast.success(uiText("已复制 {0}", msg.from.email));
                  }}
                  className="text-[11.5px] text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] truncate hidden sm:inline cursor-default"
                >
                  &lt;{msg.from.email}&gt;
                </button>
              )}
              {onUnsubscribe && (expanded || isFlat) && offersUnsubscribe(msg) && (
                <button
                  type="button"
                  disabled={unsubscribing}
                  onClick={(e) => {
                    e.stopPropagation();
                    onUnsubscribe(msg);
                  }}
                  className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--waftmail-border)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)] press-scale cursor-default disabled:opacity-60"
                >
                  {unsubscribing ? (
                    <Loader2 className="w-3 h-3 animate-spin motion-reduce:animate-none" />
                  ) : (
                    <BellOff className="w-3 h-3" />
                  )}
                  <span>{unsubscribing ? uiText("正在退订…") : uiText("退订")}</span>
                </button>
              )}
              {(msg.isDraft || msg.isSent) && (
                <button
                  type="button"
                  data-edit-as-new={msg.isSent && !msg.isDraft ? "" : undefined}
                  onClick={(e) => {
                    e.stopPropagation();
                    if (msg.isDraft) onEditDraft(msg);
                    else onReply("editAsNew", msg);
                  }}
                  className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full bg-[var(--waftmail-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--waftmail-accent-text)] hover:brightness-105 press-scale cursor-default"
                >
                  <SquarePen className="w-3 h-3" />
                  <span>{uiText(msg.isDraft ? "继续编辑草稿" : "再次编辑")}</span>
                </button>
              )}
              {/* Only the draft goes; the mail it answers stays. Not offered once it is on its way out. */}
              {msg.isDraft && msg.localState !== "queued" && msg.localState !== "uncertain" && (
                <button
                  type="button"
                  data-discard-draft
                  title={uiText("舍弃草稿")}
                  onClick={(e) => {
                    e.stopPropagation();
                    onDiscardDraft(msg);
                  }}
                  className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full border border-[var(--waftmail-border)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-red)] press-scale cursor-default"
                >
                  <Trash2 className="w-3 h-3" />
                  <span>{uiText("舍弃")}</span>
                </button>
              )}
              {(msg.localState === "queued" || msg.localState === "failed") && (
                <span className="text-xs text-[var(--waftmail-amber)]">
                  {msg.localState === "queued"
                    ? uiText("等待投递")
                    : uiText("投递失败，草稿已保留")}
                </span>
              )}
              {msg.localState === "uncertain" && (
                <span className="rounded bg-[rgba(245,158,11,0.14)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--waftmail-amber)]">
                  {uiText("投递结果待确认")}
                </span>
              )}
            </div>

            <div className="flex items-center gap-1.5 shrink-0 text-[12px] text-[var(--waftmail-ink-3)] tabular-nums">
              {msg.isAnswered && (
                <span role="img" aria-label={uiText("已回复")} title={uiText("已回复")}>
                  <Reply className="size-3.5" aria-hidden="true" />
                </span>
              )}
              {/* A draft is edited or discarded, not answered. */}
              {!isFlat && !msg.isDraft && ([
                { mode: "reply", title: uiText("回复这封邮件"), Icon: Reply },
                { mode: "replyAll", title: uiText("全部回复这封邮件"), Icon: ReplyAll },
                { mode: "forward", title: uiText("转发这封邮件"), Icon: Forward },
              ] as const).map(({ mode, title, Icon }) => (
                <button key={mode} type="button" title={title} aria-label={title}
                  onClick={(e) => { e.stopPropagation(); onReply(mode, msg); }}
                  className={cn(
                    "inline-flex size-7 items-center justify-center rounded-md text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)] focus-visible:outline-2 focus-visible:outline-[var(--waftmail-accent)]",
                    !expanded && "opacity-0 group-hover/card:opacity-100 group-focus-within/card:opacity-100"
                  )}>
                  <Icon className="w-3.5 h-3.5" />
                </button>
              ))}
              {!expanded && !isFlat && visibleAttachments.length > 0 && (
                <span role="img" title={uiText("{0} 个附件", visibleAttachments.length)}
                  aria-label={uiText("{0} 个附件", visibleAttachments.length)}>
                  <Paperclip className="size-3.5" aria-hidden="true" />
                </span>
              )}
              <span>{formattedDate}</span>
              {!isFlat && (
                <PressButton
                  size="icon"
                  tooltip={expanded ? uiText("折叠这封邮件") : uiText("展开这封邮件")}
                  aria-expanded={expanded}
                  aria-controls={expanded ? bodyId : undefined}
                  onClick={(event) => {
                    event.stopPropagation();
                    setExpanded((value) => !value);
                  }}
                >
                  <motion.span
                    animate={{ rotate: expanded ? 0 : -90 }}
                    transition={SPRING_SNAPPY}
                    className="inline-flex"
                  >
                    <ChevronDown className="w-3.5 h-3.5" />
                  </motion.span>
                </PressButton>
              )}
            </div>
          </div>

          {/* Line 2 (isFlat): Subject and labels */}
          {isFlat && (
            <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-1">
              <h2 className="text-[14px] font-medium tracking-[-0.012em] leading-[1.4] text-[var(--waftmail-ink)] waftmail-selectable">
                {flatSubject || uiText("(无主题)")}
              </h2>
              {flatLabels?.map((label) => (
                <span
                  key={label}
                  className="rounded-full bg-[var(--waftmail-wash)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--waftmail-ink-2)]"
                >
                  {label}
                </span>
              ))}
              {flatThreadId && (
                <TriageTag threadId={flatThreadId} category={flatCategory} needsReply={flatNeedsReply} />
              )}
            </div>
          )}

          {expanded || isFlat ? (
            <MessageRecipients to={msg.to} cc={msg.cc} bcc={msg.bcc} />
          ) : (
            <div className="mt-0.5 min-h-[18px] truncate text-xs leading-[18px] text-[var(--waftmail-ink-3)]">{msg.snippet}</div>
          )}
        </div>
      </header>

      <div className={cn("mb-2", !isFlat && "px-4")}>
        <SecurityCard message={msg} expanded={isFlat || expanded} onLocalAnalysis={onLocalAnalysis}
          blockedTrackers={sanitized?.blockedTrackerCount ?? 0} trackerVendors={sanitized?.blockedTrackerVendors} />
      </div>
      <AnimatePresence initial={false}>
        {(expanded || isFlat) && (
          <motion.div
            key="card-body"
            id={bodyId}
            initial={isFlat ? false : { opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={isFlat ? undefined : { opacity: 0 }}
            transition={TRANSITION_BASE}
          >
            <div
              className={cn(
                "space-y-3",
                isFlat ? "pt-1 pb-6" : "px-4 pb-4 pl-[56px]"
              )}
            >
              {msg.otpCode && (
                <div className="inline-flex items-center gap-2.5 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-wash)] px-3 py-1.5">
                  <KeyRound className="w-3.5 h-3.5 text-[var(--waftmail-accent)]" />
                  <span className="text-[12px] text-[var(--waftmail-ink-2)]">
                    {uiText("验证码")}
                  </span>
                  <span className="font-mono text-[14px] font-bold tracking-widest text-[var(--waftmail-ink)]">
                    {msg.otpCode}
                  </span>
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard.writeText(msg.otpCode!);
                      setCopiedOtp(true);
                      toast.success(uiText("验证码 {0} 已复制", msg.otpCode));
                      window.setTimeout(() => setCopiedOtp(false), 1400);
                    }}
                    className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-[var(--waftmail-accent-text)] hover:bg-[var(--waftmail-accent-soft)] cursor-default press-scale"
                  >
                    <AnimatePresence mode="wait" initial={false}>
                      {copiedOtp ? (
                        <motion.span
                          key="ok"
                          initial={{ scale: 0.6, opacity: 0 }}
                          animate={{ scale: 1, opacity: 1 }}
                          exit={{ scale: 0.6, opacity: 0 }}
                          transition={SPRING_TACTILE}
                          className="inline-flex items-center gap-1 text-[var(--waftmail-green)]"
                        >
                          <Check className="w-3 h-3" />
                          <span>{uiText("已复制")}</span>
                        </motion.span>
                      ) : (
                        <motion.span
                          key="copy"
                          initial={{ scale: 0.85, opacity: 0 }}
                          animate={{ scale: 1, opacity: 1 }}
                          exit={{ scale: 0.85, opacity: 0 }}
                          transition={TRANSITION_FAST}
                          className="inline-flex items-center gap-1"
                        >
                          <Copy className="w-3 h-3" />
                          <span>{uiText("复制")}</span>
                        </motion.span>
                      )}
                    </AnimatePresence>
                  </button>
                </div>
              )}

              {!!sanitized?.blockedImageCount && (
                <div className="flex flex-wrap items-center gap-2 rounded-lg bg-[var(--waftmail-wash)] px-3 py-2 text-xs">
                  <ImageOff className="h-3.5 w-3.5 text-[var(--waftmail-amber)]" />
                  <span>{uiText("已屏蔽 {0} 张远程图片", sanitized.blockedImageCount)}</span>
                  <button type="button" onClick={() => setImagesAllowedFor(version)}
                    className="font-medium underline text-[var(--waftmail-accent-text)]">
                    {uiText("显示这封邮件的图片")}
                  </button>
                </div>
              )}
              {visibleAttachments.length > 0 && (
                <AttachmentList attachments={visibleAttachments} onPreview={onPreviewAttachment} />
              )}

              {sanitized ? <SandboxedEmailFrame
                html={sanitized.html}
                allowRemoteImages={allowRemoteImages}
                darken={darkenMessages}
                isDark={isDark}
                declaresDarkScheme={sanitized.declaresDarkScheme}
                inlineImages={inlineImages}
                textZoom={textZoom}
                messageId={msg.id}
                translationTarget={translationTarget}
                translationNonce={translationNonce}
                translationForceRefresh={translationForceRefresh}
                translationProvider={translationProvider}
                onTranslationUpdate={reportTranslation}
              /> : <p className="text-xs text-[var(--waftmail-ink-3)]" role="status">
                {error ?? uiText("正在加载邮件正文…")}
              </p>}

            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </article>
  );
});

/** Quiet placeholder while a thread that is not in memory yet loads from disk. */
function ReaderSkeleton() {
  return (
    <div
      aria-hidden
      className="max-w-[780px] mx-auto px-8 pt-6 space-y-3.5 animate-pulse"
    >
      <div className="flex items-center gap-3.5">
        <div className="w-9 h-9 rounded-full bg-[var(--waftmail-wash-strong)]" />
        <div className="flex-1 space-y-2">
          <div className="h-3 w-1/3 rounded-full bg-[var(--waftmail-wash-strong)]" />
          <div className="h-2.5 w-1/2 rounded-full bg-[var(--waftmail-wash)]" />
        </div>
      </div>
      <div className="h-px bg-[var(--waftmail-border)]" />
      <div className="space-y-2.5 pt-1">
        <div className="h-2.5 w-11/12 rounded-full bg-[var(--waftmail-wash)]" />
        <div className="h-2.5 w-4/5 rounded-full bg-[var(--waftmail-wash)]" />
        <div className="h-2.5 w-3/5 rounded-full bg-[var(--waftmail-wash)]" />
      </div>
    </div>
  );
}

export const ThreadReader = memo(function ThreadReader({
  isOverlay,
  onCloseOverlay,
  onExtractTodos,
  isTodoView,
  sourceMessageId,
}: {
  isOverlay?: boolean;
  onCloseOverlay?: () => void;
  onExtractTodos?: (accountId: string, messageId: string) => void;
  isTodoView?: boolean;
  sourceMessageId?: string;
}) {
  const locale = useUiLanguage();
  const {
    accounts,
    folders,
    activeFolderId,
    activeFolderRole,
    activeDetail,
    selectedThreadId,
    settings,
    resolvedTheme,
    translationConfig,
    mutateThreads,
    discardDraft,
    moveThreads,
    openMovePicker,
    openCompose,
    openReply,
    updateSettings,
    setCommandOpen,
    setSettingsOpen,
  } = useWaftmailSelect(
    "accounts",
    "folders",
    "activeFolderId",
    "activeFolderRole",
    "activeDetail",
    "selectedThreadId",
    "settings",
    "resolvedTheme",
    "translationConfig",
    "mutateThreads",
    "discardDraft",
    "moveThreads",
    "openMovePicker",
    "openCompose",
    "openReply",
    "updateSettings",
    "setCommandOpen",
    "setSettingsOpen"
  );
  const focusedSourceId = sourceMessageId && activeDetail?.messages.some((message) => message.id === sourceMessageId)
    ? sourceMessageId
    : undefined;

  const [previewAttachment, setPreviewAttachment] =
    useState<AttachmentInfo | null>(null);
  const [attBusy, setAttBusy] = useState(false);
  const [unsubscribing, setUnsubscribing] = useState(false);
  const [unsubscribingId, setUnsubscribingId] = useState<string | null>(null);
  const [rawSource, setRawSource] = useState<string | null>(null);
  const [rawCopied, setRawCopied] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const readerRef = useRef<HTMLElement>(null);

  const [translation, setTranslation] = useState<{ threadId: string; target: string } | null>(null);
  const translationTarget = translation && translation.threadId === activeDetail?.summary.id ? translation.target : null;
  const [translationNonce, setTranslationNonce] = useState(0);
  const [translationForceRefresh, setTranslationForceRefresh] = useState(false);
  const [translationStates, setTranslationStates] = useState<
    Record<string, EmailTranslationState>
  >({});
  const [translatedSubject, setTranslatedSubject] = useState<string | null>(
    null
  );
  const subjectReqRef = useRef(0);
  const autoCheckedThreadRef = useRef<string | null>(null);
  const toggleHandlerRef = useRef<() => void>(() => {});
  const translateSelectionRef = useRef<() => boolean>(() => false);

  useEffect(() => {
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }
    setScrolled(false);
    setRawSource(null);
    setPreviewAttachment(null);
    subjectReqRef.current += 1;
    autoCheckedThreadRef.current = null;
    setTranslation(null);
    setTranslationForceRefresh(false);
    setTranslationStates({});
    setTranslatedSubject(null);
    if (focusedSourceId && (activeDetail?.messages.length ?? 0) > 1) {
      const frame = window.requestAnimationFrame(() => {
        const scroller = scrollRef.current;
        const source = scroller?.querySelector(`[data-message-id="${CSS.escape(focusedSourceId)}"]`);
        if (scroller && source) {
          scroller.scrollTop += source.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 8;
        }
      });
      return () => window.cancelAnimationFrame(frame);
    }
  }, [activeDetail?.summary.id, focusedSourceId]);

  const startTranslate = (targetLang: string, forceRefresh = false) => {
    if (!activeDetail) return;
    setTranslation({ threadId: activeDetail.summary.id, target: targetLang });
    setTranslationForceRefresh(forceRefresh);
    setTranslationNonce((n) => n + 1);

    const subj = activeDetail.summary.subject;
    const reqId = ++subjectReqRef.current;
    if (subj && !isAlreadyInTarget(subj, targetLang)) {
      void api
        .translateSegments({
          messageId: `${activeDetail.summary.id}:subject`,
          targetLang,
          segments: [subj],
          forceRefresh,
        })
        .then((res) => {
          if (reqId !== subjectReqRef.current) return;
          const tr = res.translations[0];
          if (tr && tr.trim()) {
            setTranslatedSubject(tr.trim());
          }
        })
        .catch(() => {});
    } else {
      setTranslatedSubject(null);
    }
  };

  // A page rebuilt after a background release returns to the place in the letter that was
  // open, and to its translation. The letter grows as its parts load, so the scroll
  // position is applied as soon as the page is long enough, unless the user scrolls first.
  const restoredThreadId = activeDetail?.summary.id;
  const restoredPlace = useRef<(NonNullable<ReturnType<typeof takeRestoredReader>> & { translated?: boolean }) | null>(null);
  useEffect(() => {
    if (!restoredThreadId) return;
    // Kept in a ref so that an effect React runs twice (development) still finds it.
    const restored: typeof restoredPlace.current =
      restoredPlace.current?.threadId === restoredThreadId
        ? restoredPlace.current
        : takeRestoredReader(restoredThreadId);
    restoredPlace.current = restored;
    if (!restored) return;
    if (restored.translationTarget && !restored.translated) {
      restored.translated = true;
      startTranslate(restored.translationTarget);
    }
    const scroller = scrollRef.current;
    if (!scroller || restored.scrollTop <= 0) {
      restoredPlace.current = null;
      return;
    }
    const started = performance.now();
    let timer = 0;
    const stopWatching = () => {
      window.clearInterval(timer);
      scroller.removeEventListener("wheel", finish);
      scroller.removeEventListener("pointerdown", finish);
      window.removeEventListener("keydown", finish);
    };
    const finish = () => {
      restoredPlace.current = null;
      stopWatching();
    };
    const place = () => {
      const reachable = scroller.scrollHeight - scroller.clientHeight;
      if (reachable >= restored.scrollTop) {
        scroller.scrollTop = restored.scrollTop;
        finish();
      } else if (performance.now() - started > 5000) {
        scroller.scrollTop = reachable;
        finish();
      }
    };
    scroller.addEventListener("wheel", finish, { passive: true });
    scroller.addEventListener("pointerdown", finish);
    window.addEventListener("keydown", finish);
    timer = window.setInterval(place, 100);
    place();
    return stopWatching;
    // Runs once per opened letter; `startTranslate` reads that letter from this render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [restoredThreadId]);

  const showOriginal = () => {
    subjectReqRef.current += 1;
    setTranslation(null);
    setTranslationForceRefresh(false);
    setTranslatedSubject(null);
    setTranslationStates({});
  };
  const defaultTargetLang = resolveTranslationTarget(translationConfig?.targetLanguage, locale);

  toggleHandlerRef.current = () => {
    if (!activeDetail) return;
    if (translateSelectionRef.current()) return;
    if (translationTarget) {
      showOriginal();
    } else {
      startTranslate(defaultTargetLang);
    }
  };

  useEffect(() => {
    const onToggle = () => toggleHandlerRef.current();
    window.addEventListener("waftmail:toggle-translate", onToggle);
    return () => window.removeEventListener("waftmail:toggle-translate", onToggle);
  }, []);

  useEffect(() => {
    if (!activeDetail || translationConfig?.autoTranslate !== "always" || activeDetail.summary.isSpam) return;
    const { summary, messages } = activeDetail;
    if (autoCheckedThreadRef.current === summary.id) return;
    autoCheckedThreadRef.current = summary.id;

    const tail = messages[messages.length - 1];
    if (!tail) return;
    const sample = `${summary.subject}\n${tail.textBody || tail.snippet}`;
    if (detectNeedsTranslation(sample, defaultTargetLang)) {
      startTranslate(defaultTargetLang, false);
    }
  }, [activeDetail, translationConfig?.autoTranslate, defaultTargetLang]);

  const isDark = resolvedTheme === "dark";
  const account = activeDetail
    ? accounts.find((a) => a.id === activeDetail.summary.accountId)
    : undefined;
  const lastMessage =
    activeDetail?.messages[activeDetail.messages.length - 1];

  const replyMessage = activeDetail && latestReplyMessage(activeDetail.messages);

  // The mail blocks are memoized. What they are given keeps its identity while it holds the
  // same data, and they reach the handlers of the latest render through `blockHandlers`.
  const flatLabels = useJsonStable(activeDetail?.summary.labels);
  const blockHandlers = useRef<{
    reply: (mode: ComposeAction, msg: MessageDetail) => void;
    editDraft: (msg: MessageDetail) => void;
    discardDraft: (msg: MessageDetail) => void;
    unsubscribe: (msg: MessageDetail) => void;
  } | null>(null);
  const replyFromBlock = useCallback(
    (mode: ComposeAction, msg: MessageDetail) =>
      blockHandlers.current?.reply(mode, msg),
    []
  );
  const editDraftFromBlock = useCallback(
    (msg: MessageDetail) => blockHandlers.current?.editDraft(msg),
    []
  );
  const discardDraftFromBlock = useCallback(
    (msg: MessageDetail) => blockHandlers.current?.discardDraft(msg),
    []
  );
  const unsubscribeFromBlock = useCallback(
    (msg: MessageDetail) => blockHandlers.current?.unsubscribe(msg),
    []
  );
  const recordTranslationState = useCallback(
    (msgId: string, state: EmailTranslationState) =>
      setTranslationStates((prev) => ({
        ...prev,
        [msgId]: state,
      })),
    []
  );

  const translationSummary = useMemo(() => {
    const vals = Object.values(translationStates);
    const working = vals.some((v) => v.status === "working");
    const done = vals.find((v) => v.status === "done");
    const failed = vals.find((v) => v.status === "failed");
    const detected =
      vals.find((v) => v.detectedLanguage)?.detectedLanguage ?? null;
    const pLabel =
      vals.find((v) => v.providerLabel)?.providerLabel ||
      formatProviderLabel(translationConfig?.provider);
    if (working) {
      return {
        status: "working" as const,
        detectedLanguage: detected,
        providerLabel: pLabel,
        error: null,
      };
    }
    if (done) {
      return {
        status: "done" as const,
        detectedLanguage: detected,
        providerLabel: pLabel,
        error: done.error ?? null,
      };
    }
    if (failed) {
      return {
        status: "failed" as const,
        detectedLanguage: detected,
        providerLabel: pLabel,
        error: failed.error ?? uiText("翻译失败"),
      };
    }
    return {
      status: "idle" as const,
      detectedLanguage: null,
      providerLabel: pLabel,
      error: null,
    };
  }, [translationStates, translationConfig?.provider, locale]);

  // Translation has no status bar: the toolbar button shows the state, and a failure is
  // reported once while the mail falls back to the original text.
  useEffect(() => {
    if (translationSummary.status !== "failed") return;
    toast.error(translationSummary.error || uiText("翻译失败"), {
      action: {
        label: uiText("翻译设置"),
        onClick: () => setSettingsOpen(true, "translation"),
      },
    });
    showOriginal();
  }, [translationSummary.status, translationSummary.error]);

  const searchPillButton = (
    <PressButton
      size="icon"
      tooltip={uiText("搜索")}
      shortcut={PRIMARY_MODIFIER + "K"}
      onClick={() => setCommandOpen(true)}
      className="waftmail-liquid-pill w-8 h-8 shrink-0 p-0 text-[12px] font-normal hover:bg-[var(--waftmail-liquid-hover)] @min-[560px]/reader:w-auto @min-[560px]/reader:px-3"
    >
      <Search className="w-3.5 h-3.5 text-[var(--waftmail-ink-3)] shrink-0" />
      <span className="hidden @min-[560px]/reader:inline">{uiText("搜索")}</span>
      <kbd className="hidden @min-[600px]/reader:inline font-mono text-[10px] text-[var(--waftmail-ink-3)] ml-0.5">
        {PRIMARY_MODIFIER + "K"}
      </kbd>
    </PressButton>
  );

  const backButton = isOverlay && onCloseOverlay && (
    <PressButton
      size="icon"
      tooltip={uiText("返回列表")}
      onClick={onCloseOverlay}
      className="waftmail-liquid-pill w-8 h-8 shrink-0 p-0 hover:bg-[var(--waftmail-liquid-hover)]"
    >
      <ArrowLeft className="w-4 h-4" />
    </PressButton>
  );

  if (!activeDetail) {
    return (
      <section data-tour="reader" className="@container/reader h-full flex-1 flex flex-col bg-[var(--waftmail-paper)] min-w-0 overflow-hidden">
        <div
          data-tauri-drag-region="deep"
          className="h-[52px] shrink-0 px-4 flex items-center justify-between gap-2"
        >
          <div className="flex items-center gap-2">
            {backButton}
            <PressButton
              size="icon"
              tooltip={uiText("写邮件")}
              shortcut="C"
              onClick={() => openCompose()}
              className="waftmail-liquid-pill w-8 h-8 p-0 hover:bg-[var(--waftmail-liquid-hover)]"
            >
              <SquarePen className="w-[15px] h-[15px]" />
            </PressButton>
          </div>

          {searchPillButton}
        </div>

        {selectedThreadId ? (
          // A thread is on its way: stay quiet instead of flashing the empty state.
          <div className="flex-1 overflow-hidden">
            <ReaderSkeleton />
          </div>
        ) : (
          <div className="flex-1 flex flex-col items-center justify-center p-8 text-center">
            <div className="w-11 h-11 rounded-2xl bg-[var(--waftmail-wash)] flex items-center justify-center mb-3">
              <Mail className="w-5 h-5 text-[var(--waftmail-ink-3)]" />
            </div>
            <div className="text-[13.5px] font-medium text-[var(--waftmail-ink-2)]">
              {uiText(isTodoView ? "选择一项待办查看原邮件" : "选择一封邮件开始阅读")}
            </div>
            {!isTodoView && (
              <div className="text-[11.5px] text-[var(--waftmail-ink-3)] mt-1">
                {uiText("↑ / ↓ 切换 · E 归档 · L 稍后 · {0} 搜索", PRIMARY_MODIFIER + "K")}
              </div>
            )}
          </div>
        )}
      </section>
    );
  }

  const { summary, messages } = activeDetail;
  const removal = deleteEntry(summary.isTrash, activeFolderRole, [summary.isDraft]);
  const todoMessage =onExtractTodos && !summary.isSpam && !summary.isTrash
    ? messages.filter((message) => (!focusedSourceId || message.id === focusedSourceId)
      && !message.isDraft && !message.isSpam && !message.otpCode
      && message.from.email.toLowerCase() !== summary.accountEmail.toLowerCase()).at(-1)
    : undefined;
  const lastSender = lastMessage?.from ?? { name: "", email: "" };

  const displaySubject =
    translationTarget && translatedSubject ? translatedSubject : summary.subject;
  const unsubUrl =
    lastMessage?.listUnsubscribe?.match(/https:\/\/[^\s<>,]+/i)?.[0];

  const handleReply = (
    mode: ComposeAction,
    msg: MessageDetail
  ) => {
    void openReply(msg, mode);
  };

  const handleEditDraft = async (msg: MessageDetail) => {
    try {
      const confirmUncertain = msg.localState === "uncertain";
      if (
        confirmUncertain &&
        !window.confirm(
          uiText("上次投递结果未知。已核对已发送邮件，仍要编辑并重新发送吗？")
        )
      )
        return;
      const saved = await api.editLocalDraft(msg.id, confirmUncertain);
      if (saved) {
        openCompose({ ...saved, startAtEnd: true });
        return;
      }
      const withBody = await readMessageBody(msg);
      openCompose({
        mode: "new",
        accountId: msg.accountId,
        to: msg.to.map((p) => p.email).filter(Boolean),
        cc: msg.cc.map((p) => p.email).filter(Boolean),
        bcc: msg.bcc.map((p) => p.email).filter(Boolean),
        subject: msg.subject,
        htmlBody: withBody.htmlBody,
        threadId: msg.threadId,
        draftId: msg.id.includes(":draft:") ? msg.id : null,
        startAtEnd: true,
      });
    } catch (e) {
      toast.error(uiDiagnostic(e));
    }
  };

  const withAttachmentBusy = async (task: () => Promise<void>) => {
    setAttBusy(true);
    try {
      await task();
    } finally {
      setAttBusy(false);
    }
  };

  // Ordinary list mail is left with one RFC 8058 request; otherwise the sender's page opens
  // through the usual link checks, or a message to the list's address is prepared.
  const handleUnsubscribe = async (msg: MessageDetail) => {
    if (unsubscribingId) return;
    const threadId = summary.id;
    setUnsubscribingId(msg.id);
    try {
      const outcome = await api.unsubscribeMessage(msg.id);
      if (outcome.kind === "unsubscribed") {
        const archived = await mutateThreads([threadId], "archive", { silent: true });
        toast.success(archived ? uiText("已退订，邮件已归档") : uiText("已退订"), {
          action: archived
            ? {
                label: uiText("撤销"),
                onClick: () => void mutateThreads([threadId], "unarchive", { silent: true }),
              }
            : undefined,
        });
      } else if (outcome.kind === "openPage") {
        if (outcome.oneClickFailed) toast.info(uiText("未能直接退订，已改为打开退订页面"));
        await openMailLink(msg.id, outcome.url, uiText("退订"));
      } else {
        openCompose({
          mode: "new",
          accountId: msg.accountId,
          to: outcome.to,
          subject: outcome.subject,
          htmlBody: escapeText(outcome.body).replace(/\n/g, "<br/>"),
        });
      }
    } catch (e) {
      toast.error(uiDiagnostic(e));
    } finally {
      setUnsubscribingId(null);
    }
  };

  blockHandlers.current = {
    reply: handleReply,
    editDraft: (msg) => void handleEditDraft(msg),
    discardDraft: (msg) => void discardDraft(msg.id),
    unsubscribe: (msg) => void handleUnsubscribe(msg),
  };

  const openUnsubscribePage = async () => {
    if (!unsubUrl || !lastMessage) return;
    setUnsubscribing(true);
    try {
      await openMailLink(lastMessage.id, unsubUrl, uiText("退订"));
    } catch (e) {
      toast.error(uiDiagnostic(e));
    } finally {
      setUnsubscribing(false);
    }
  };

  const handleDownloadEml = async () => {
    if (!lastMessage) return;
    try {
      const res = await api.exportMessageEml(lastMessage.id);
      toast.success(res);
    } catch (e) {
      toast.error(uiDiagnostic(e));
    }
  };

  const handleViewRawSource = async () => {
    if (!lastMessage) return;
    try {
      const src = await api.getMessageRawSource(lastMessage.id);
      setRawCopied(false);
      setRawSource(src);
    } catch (e) {
      toast.error(uiDiagnostic(e));
    }
  };

  const handlePrintOrPdf = async () => {
    if (!lastMessage) return;
    const escapeHtml = (s: string) =>
      s
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
    let sanitizedBody: string;
    try {
      const withBody = await readMessageBody(lastMessage);
      if (useWaftmailStore.getState().selectedThreadId !== summary.id) return;
      sanitizedBody = sanitizeMessageHtml(withBody, {
        allowRemoteImages: false, blockTrackers: settings.blockTrackers,
      }).html;
    } catch (e) {
      toast.error(uiDiagnostic(e));
      return;
    }
    const toText = lastMessage.to
      .map((p) => (p.name ? `${p.name} <${p.email}>` : p.email))
      .join(", ");
    const ccText = lastMessage.cc
      .map((p) => (p.name ? `${p.name} <${p.email}>` : p.email))
      .join(", ");
    const dateText = new Date(lastMessage.date).toLocaleString(locale);

    const iframe = document.createElement("iframe");
    iframe.setAttribute("sandbox", "allow-same-origin allow-modals");
    iframe.style.position = "fixed";
    iframe.style.right = "0";
    iframe.style.bottom = "0";
    iframe.style.width = "0";
    iframe.style.height = "0";
    iframe.style.border = "0";
    document.body.appendChild(iframe);

    const doc = iframe.contentDocument;
    if (doc) {
      doc.open();
      doc.write(`<!doctype html><html lang="${locale}"><head><meta charset="utf-8"><meta name="referrer" content="no-referrer"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: "><title>${escapeHtml(
        summary.subject || "Waft"
      )}</title><style>
        body{font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text","PingFang SC",sans-serif;color:#18181c;padding:28px 34px;line-height:1.6;font-size:13.5px;}
        .hdr{border-bottom:1px solid #e5e7eb;padding-bottom:14px;margin-bottom:20px;}
        .subj{font-size:18px;font-weight:600;margin:0 0 8px 0;}
        .meta{font-size:12px;color:#555863;line-height:1.5;}
        img{max-width:100%;height:auto;}
      </style></head><body>
        <div class="hdr">
          <h1 class="subj">${escapeHtml(summary.subject || uiText("(无主题)"))}</h1>
          <div class="meta">
            <div>${escapeHtml(uiText("发件人：{0}", lastMessage.from.name
              ? `${lastMessage.from.name} <${lastMessage.from.email}>`
              : lastMessage.from.email))}</div>
            <div>${escapeHtml(uiText("收件人：{0}", toText))}</div>
            ${ccText ? `<div>${escapeHtml(uiText("抄送：{0}", ccText))}</div>` : ""}
            <div>${escapeHtml(uiText("时间：{0}", dateText))}</div>
          </div>
        </div>
        <div>${sanitizedBody}</div>
      </body></html>`);
      doc.close();
      for (const link of doc.querySelectorAll("a[data-waftmail-link],area[data-waftmail-link]")) {
        link.setAttribute("href", link.getAttribute("data-waftmail-link")!);
      }
      window.setTimeout(() => {
        iframe.contentWindow?.focus();
        iframe.contentWindow?.print();
        window.setTimeout(() => iframe.remove(), 1200);
      }, 120);
    } else {
      iframe.remove();
    }
  };

  // Same destinations as the V picker, most recently used first.
  const recentTargets = recentMoveTargets();
  const moveChoices = moveOptions([summary], folders, activeFolderId, accounts, settings.accountOrganization)
    .map((option, index) => ({ option, index, rank: recentRank(option, recentTargets) }))
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map(({ option }) => option);

  const isSingleMessage = messages.length === 1;

  return (
    <section ref={readerRef} tabIndex={-1} data-tour="reader" className="@container/reader relative h-full flex-1 flex flex-col bg-[var(--waftmail-paper)] min-w-0 overflow-hidden outline-none">
      <MailTextActions
        key={focusedSourceId ? `${summary.id}:${focusedSourceId}` : summary.id}
        readerRef={readerRef}
        translateSelectionRef={translateSelectionRef}
        defaultTarget={defaultTargetLang}
      />
      {/* Apple Mail Tahoe Liquid Glass Top Toolbar */}
      <div
        data-tauri-drag-region="deep"
        className={cn(
          "h-[52px] shrink-0 px-4 flex items-center justify-between gap-2 transition-all duration-200 z-20",
          scrolled
            ? "waftmail-glass border-b border-[var(--waftmail-border)]"
            : "bg-[var(--waftmail-paper)] border-b border-transparent"
        )}
      >
        {/* Left: Back (overlay) + Solo Compose Pill + Triage Pill + Search */}
        <div className="flex items-center gap-2 min-w-0">
          {backButton}

          <PressButton
            size="icon"
            tooltip={uiText("写邮件")}
            shortcut="C"
            onClick={() => openCompose()}
            className="waftmail-liquid-pill w-8 h-8 p-0 justify-center text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-liquid-hover)] shrink-0"
          >
            <SquarePen className="w-[15px] h-[15px]" />
          </PressButton>

          {/* Compact Triage Pill: Archive | Snooze | Trash */}
          <div className="waftmail-liquid-pill px-0.5 shrink-0">
            <PressButton
              size="icon"
              tooltip={uiText("归档")}
              shortcut="E"
              onClick={() => void mutateThreads([summary.id], "archive")}
              className="waftmail-liquid-seg w-[32px] p-0"
            >
              <Archive className="w-[15px] h-[15px]" />
            </PressButton>
            <span className="waftmail-liquid-divider" />
            <SnoozePopover
              key={summary.id}
              onSelect={(until) =>
                void mutateThreads([summary.id], "snooze", { snoozeUntil: until })
              }
            >
              <PressButton
                size="sm"
                tooltip={uiText("稍后处理")}
                shortcut="L"
                className="waftmail-liquid-seg gap-0.5 px-2"
              >
                <Clock className="w-[14.5px] h-[14.5px]" />
                <ChevronDown className="w-3 h-3 opacity-60" />
              </PressButton>
            </SnoozePopover>
            <span className="waftmail-liquid-divider" />
            {removal.action === "restore" ? (
              <PressButton
                size="icon"
                tooltip={removal.label}
                data-restore-thread
                onClick={() => void mutateThreads([summary.id], "restore")}
                className="waftmail-liquid-seg w-[32px] p-0"
              >
                <RotateCcw className="w-[15px] h-[15px]" />
              </PressButton>
            ) : (
              <PressButton
                size="icon"
                tooltip={removal.label}
                shortcut={DELETE_KEY}
                onClick={() => void mutateThreads([summary.id], "trash")}
                className="waftmail-liquid-seg w-[32px] p-0 hover:text-[var(--waftmail-red)]"
              >
                <Trash2 className="w-[15px] h-[15px]" />
              </PressButton>
            )}
          </div>

          {searchPillButton}
        </div>

        {/* Right: Quick Action Pill [Reply | Star | AI] + Standalone ••• More Glass Button */}
        <div className="flex items-center gap-2 shrink-0">
          <div className="waftmail-liquid-pill px-1 gap-0.5 shrink-0">
            <PressButton
              size="icon"
              tooltip={uiText("回复")}
              shortcut="R"
              disabled={!lastMessage}
              onClick={() => replyMessage && handleReply("reply", replyMessage)}
              className="waftmail-liquid-seg w-[34px] p-0"
            >
              <Reply className="w-[15px] h-[15px]" />
            </PressButton>

            <PressButton
              size="icon"
              tooltip={summary.isStarred ? uiText("取消星标") : uiText("星标")}
              shortcut="S"
              onClick={() =>
                void mutateThreads(
                  [summary.id],
                  summary.isStarred ? "unstar" : "star"
                )
              }
              className="waftmail-liquid-seg w-[34px] p-0"
            >
              <motion.span
                key={summary.isStarred ? "starred" : "unstarred"}
                initial={summary.isStarred ? { scale: 0.7 } : false}
                animate={
                  summary.isStarred
                    ? { scale: [1, 1.28, 0.94, 1] }
                    : { scale: 1 }
                }
                transition={SPRING_TACTILE}
                className="inline-flex"
              >
                <Star
                  className={cn(
                    "w-[15px] h-[15px] transition-colors",
                    summary.isStarred &&
                      "fill-[var(--waftmail-amber)] text-[var(--waftmail-amber)]"
                  )}
                />
              </motion.span>
            </PressButton>

            {replyMessage && (
              <AiReplyPopover compact side="bottom" message={replyMessage} ownEmail={account?.email || summary.accountEmail} />
            )}

            <PressButton
              size="icon"
              tooltip={translationTarget ? uiText("显示原文") : uiText("翻译邮件")}
              shortcut="T"
              disabled={!lastMessage}
              onClick={() => toggleHandlerRef.current()}
              data-reader-translate=""
              onMouseDown={(event) => {
                const focused = document.activeElement;
                if (focused instanceof HTMLIFrameElement && readerRef.current?.contains(focused)) event.preventDefault();
              }}
              data-active={translationTarget ? "" : undefined}
              className="waftmail-liquid-seg w-[34px] p-0"
            >
              <TranslateToggleIcon
                translated={!!translationTarget}
                className={cn(
                  "w-[15px] h-[15px]",
                  translationSummary.status === "working" && "animate-pulse"
                )}
              />
            </PressButton>
          </div>

          {/* Reader actions menu */}
          <DropdownMenu.Root>
            <DropdownMenu.Trigger asChild>
              <PressButton
                size="icon"
                tooltip={uiText("更多操作")}
                className="waftmail-liquid-pill w-8 h-8 p-0 justify-center text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-liquid-hover)]"
              >
                <MoreHorizontal className="w-4 h-4" />
              </PressButton>
            </DropdownMenu.Trigger>

            <DropdownMenu.Portal>
              <DropdownMenu.Content
                align="end"
                sideOffset={8}
                data-ignore-keyboard
                onCloseAutoFocus={(e) => {
                  // The folder picker takes the focus for its search field.
                  if (useWaftmailStore.getState().movePicker) e.preventDefault();
                }}
                className="waftmail-dropdown-menu waftmail-reader-menu z-[230] min-w-[228px] rounded-[14px] p-1.5 text-[13px] text-[var(--waftmail-ink)] outline-none select-none"
              >
                <DropdownMenu.Item
                  disabled={!lastMessage}
                  onSelect={() =>
                    replyMessage && handleReply("replyAll", replyMessage)
                  }
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[disabled]:opacity-40"
                >
                  <ReplyAll className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("全部回复")}</span>
                </DropdownMenu.Item>

                <DropdownMenu.Item
                  disabled={!lastMessage}
                  onSelect={() =>
                    replyMessage && handleReply("forward", replyMessage)
                  }
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[disabled]:opacity-40"
                >
                  <Forward className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("转发")}</span>
                  <span className="text-[11px] opacity-55 font-mono">F</span>
                </DropdownMenu.Item>

                {todoMessage && onExtractTodos && (
                  <DropdownMenu.Item
                    onSelect={() => onExtractTodos(summary.accountId, todoMessage.id)}
                    className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                  >
                    <ListTodo className="w-[15px] h-[15px] opacity-80" />
                    <span className="flex-1">{uiText("提取待办")}</span>
                  </DropdownMenu.Item>
                )}

                <DropdownMenu.Separator className="my-1.5 mx-2 h-[0.5px] bg-[var(--waftmail-border-strong)]" />

                <DropdownMenu.Sub>
                  <DropdownMenu.SubTrigger className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[state=open]:bg-[var(--waftmail-wash)] data-[state=open]:text-[var(--waftmail-ink)]">
                    <FolderInput className="w-[15px] h-[15px] opacity-80" />
                    <span className="flex-1">{uiText("移到")}</span>
                    <ChevronRight className="w-3.5 h-3.5 opacity-60" />
                  </DropdownMenu.SubTrigger>
                  <DropdownMenu.Portal>
                    <DropdownMenu.SubContent
                      sideOffset={6}
                      data-ignore-keyboard
                      className="waftmail-dropdown-menu waftmail-reader-menu z-[240] min-w-[176px] rounded-[13px] p-1.5 text-[12.5px] text-[var(--waftmail-ink)] outline-none select-none"
                    >
                      {moveChoices.map((option) => {
                        const Icon =
                          option.destination.kind === "inbox"
                            ? Inbox
                            : option.destination.kind === "archive"
                              ? Archive
                              : option.destination.kind === "sent" ? Send : Tag;
                        return (
                          <DropdownMenu.Item
                            key={option.key}
                            onSelect={() =>
                              void moveThreads([summary.id], option.destination)
                            }
                            className="flex items-center gap-2 rounded-[8px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                          >
                            <Icon
                              className="w-3.5 h-3.5 shrink-0 opacity-70"
                              style={option.color ? { color: option.color } : undefined}
                            />
                            <span className="max-w-52 min-w-0" title={option.name}>
                              <span className="block truncate">{option.name}</span>
                              {option.mailbox && <span className="block truncate text-[10.5px] opacity-70">{option.mailbox}</span>}
                            </span>
                          </DropdownMenu.Item>
                        );
                      })}
                      {moveChoices.length > 0 && (
                        <DropdownMenu.Separator className="my-1 mx-1.5 h-[0.5px] bg-[var(--waftmail-border-strong)]" />
                      )}
                      <DropdownMenu.Item
                        onSelect={() => openMovePicker([summary.id])}
                        className="flex items-center gap-2 rounded-[8px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                      >
                        <Search className="w-3.5 h-3.5 shrink-0 opacity-70" />
                        <span className="flex-1">{uiText("查找文件夹…")}</span>
                        <span className="text-[11px] opacity-55 font-mono">V</span>
                      </DropdownMenu.Item>
                    </DropdownMenu.SubContent>
                  </DropdownMenu.Portal>
                </DropdownMenu.Sub>

                <DropdownMenu.Item
                  onSelect={() =>
                    void mutateThreads(
                      [summary.id],
                      summary.isUnread ? "read" : "unread"
                    )
                  }
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                >
                  {summary.isUnread ? (
                    <MailOpen className="w-[15px] h-[15px] opacity-80" />
                  ) : (
                    <Mail className="w-[15px] h-[15px] opacity-80" />
                  )}
                  <span className="flex-1">
                    {summary.isUnread ? uiText("标为已读") : uiText("标为未读")}
                  </span>
                  <span className="text-[11px] opacity-55 font-mono">U</span>
                </DropdownMenu.Item>

                <DropdownMenu.Item
                  onSelect={() =>
                    void mutateThreads(
                      [summary.id],
                      summary.isSpam ? "notSpam" : "spam"
                    )
                  }
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                >
                  <Ban className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">
                    {summary.isSpam ? uiText("不是垃圾邮件") : uiText("移入垃圾邮件")}
                  </span>
                </DropdownMenu.Item>

                {removal.action === "restore" ? (
                  <DropdownMenu.Item
                    onSelect={() => void mutateThreads([summary.id], "restore")}
                    className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                  >
                    <RotateCcw className="w-[15px] h-[15px] opacity-80" />
                    <span className="flex-1">{removal.label}</span>
                  </DropdownMenu.Item>
                ) : (
                  <DropdownMenu.Item
                    onSelect={() => void mutateThreads([summary.id], "trash")}
                    className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 text-[var(--waftmail-red)] outline-none cursor-default data-[highlighted]:bg-[#dc2626] data-[highlighted]:text-white"
                  >
                    <Trash2 className="w-[15px] h-[15px]" />
                    <span className="flex-1">{removal.label}</span>
                  </DropdownMenu.Item>
                )}

                <DropdownMenu.Separator className="my-1.5 mx-2 h-[0.5px] bg-[var(--waftmail-border-strong)]" />

                <DropdownMenu.Item
                  disabled={!lastMessage}
                  onSelect={() => void handleDownloadEml()}
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[disabled]:opacity-40"
                >
                  <FileDown className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("下载邮件正文 (.eml)")}</span>
                </DropdownMenu.Item>

                <DropdownMenu.Item
                  disabled={!lastMessage}
                  onSelect={() => void handleViewRawSource()}
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[disabled]:opacity-40"
                >
                  <FileCode2 className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("查看导出正文")}</span>
                </DropdownMenu.Item>

                <DropdownMenu.Item
                  disabled={!lastMessage}
                  onSelect={handlePrintOrPdf}
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[disabled]:opacity-40"
                >
                  <Printer className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("导出为 PDF / 打印")}</span>
                </DropdownMenu.Item>

                <DropdownMenu.Item
                  onSelect={() => {
                    const info = uiText("{0}\n发件人: {1}", summary.subject, lastSender.name
                        ? `${lastSender.name} <${lastSender.email}>`
                        : lastSender.email);
                    void navigator.clipboard.writeText(info);
                    toast.success(uiText("已复制邮件主题与发件人信息"));
                  }}
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                >
                  <Copy className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("拷贝邮件信息")}</span>
                </DropdownMenu.Item>

                <DropdownMenu.Separator className="my-1.5 mx-2 h-[0.5px] bg-[var(--waftmail-border-strong)]" />

                <DropdownMenu.Item
                  onSelect={() =>
                    void updateSettings((saved) => ({
                      darkenMessages: !saved.darkenMessages,
                    }))
                  }
                  className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white"
                >
                  <SunMoon className="w-[15px] h-[15px] opacity-80" />
                  <span className="flex-1">{uiText("深色模式下调暗邮件")}</span>
                  {settings.darkenMessages && (
                    <Check className="w-3.5 h-3.5 opacity-90" />
                  )}
                </DropdownMenu.Item>

                {unsubUrl && (
                  <DropdownMenu.Item
                    disabled={unsubscribing}
                    onSelect={() => void openUnsubscribePage()}
                    className="flex items-center gap-2.5 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white data-[disabled]:opacity-40"
                  >
                    <BellOff className="w-[15px] h-[15px] opacity-80" />
                    <span className="flex-1">
                      {unsubscribing ? uiText("正在打开…") : uiText("打开退订页面")}
                    </span>
                  </DropdownMenu.Item>
                )}
              </DropdownMenu.Content>
            </DropdownMenu.Portal>
          </DropdownMenu.Root>
        </div>
      </div>

      {/* Single Outer Vertical Scroll Container */}
      <div
        ref={scrollRef}
        data-waft-scroll="reader"
        data-translation-target={translationTarget ?? undefined}
        onScroll={(e) => {
          const top = e.currentTarget.scrollTop > 16;
          if (top !== scrolled) setScrolled(top);
        }}
        className="flex-1 overflow-y-auto waftmail-scroll"
      >
        {/* Keyed swap, no exit phase: the next mail starts painting on the same frame. */}
        <motion.div
          key={focusedSourceId ? `${summary.id}:${focusedSourceId}` : summary.id}
          initial={{ opacity: 0, y: 4 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.14, ease: EASE_APPLE }}
          className="waftmail-reading-column max-w-[780px] mx-auto px-8 pt-4 pb-10 space-y-4"
        >
            {/* Multi-Message Thread Header */}
            {!isSingleMessage && (
              <div className="space-y-2 pt-1">
                <h2 className="text-[19px] font-semibold tracking-[-0.022em] leading-[1.35] text-[var(--waftmail-ink)] waftmail-selectable">
                  {displaySubject || uiText("(无主题)")}
                </h2>
                <div className="flex flex-wrap items-center gap-1.5 empty:hidden">
                  {summary.labels.map((label) => (
                    <span
                      key={label}
                      className="rounded-full bg-[var(--waftmail-wash)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--waftmail-ink-2)]"
                    >
                      {label}
                    </span>
                  ))}
                  <TriageTag threadId={summary.id} category={summary.triageCategory} needsReply={summary.needsReply} />
                </div>
              </div>
            )}

            {/* Flat 3-Line Apple Mail Layout for 1-message threads; Collapsible Cards for multi-message */}
            <div className={cn(!isSingleMessage ? "space-y-3" : "")}>
              {messages.map((msg, idx) => (
                <MessageBodyBlock
                  key={msg.id}
                  msg={msg}
                  isFlat={isSingleMessage}
                  isDark={isDark}
                  defaultExpanded={focusedSourceId ? msg.id === focusedSourceId : idx === messages.length - 1}
                  blockRemoteImages={settings.blockRemoteImages}
                  blockTrackers={settings.blockTrackers}
                  darkenMessages={settings.darkenMessages}
                  textZoom={settings.textZoom}
                  flatSubject={displaySubject}
                  flatLabels={flatLabels}
                  flatThreadId={summary.id}
                  flatCategory={summary.triageCategory}
                  flatNeedsReply={summary.needsReply}
                  translationTarget={translationTarget}
                  translationNonce={translationNonce}
                  translationForceRefresh={translationForceRefresh}
                  translationProvider={translationConfig?.provider || "google"}
                  onTranslationUpdate={recordTranslationState}
                  onReply={replyFromBlock}
                  onEditDraft={editDraftFromBlock}
                  onDiscardDraft={discardDraftFromBlock}
                  onPreviewAttachment={setPreviewAttachment}
                  onUnsubscribe={summary.isSpam || msg.isSpam ? undefined : unsubscribeFromBlock}
                  unsubscribing={unsubscribingId === msg.id}
                />
              ))}
            </div>
        </motion.div>
      </div>

      {/* Animated Attachment Quick Preview Modal */}
      <AnimatePresence>
        {previewAttachment && (
          <motion.div
            key="att-backdrop"
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={TRANSITION_FAST}
            onClick={() => setPreviewAttachment(null)}
            className="fixed inset-0 z-[230] flex items-center justify-center bg-black/40 backdrop-blur-xs p-6"
          >
            <motion.div
              key="att-sheet"
              initial={{ opacity: 0, scale: 0.96, y: 8 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.96, y: 6 }}
              transition={SPRING_GENTLE}
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-[460px] rounded-2xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-5 shadow-[var(--waftmail-modal-shadow)] space-y-3"
            >
              <div className="flex items-center justify-between">
                <div className="text-[14px] font-semibold text-[var(--waftmail-ink)] truncate">
                  {previewAttachment.filename}
                </div>
                <PressButton
                  size="sm"
                  onClick={() => setPreviewAttachment(null)}
                >
                  {uiText("关闭")}
                </PressButton>
              </div>
              <div className="text-[12px] text-[var(--waftmail-ink-3)]">
                {previewAttachment.mimeType} ·{" "}
                {formatBytes(previewAttachment.size)}
              </div>
              {/* Only raster images open here; other files go straight to the system app. */}
              {canPreviewImage(previewAttachment) && (
                <img
                  src={previewAttachment.previewDataUrl!}
                  alt={previewAttachment.filename}
                  className="max-h-[340px] w-full object-contain rounded-xl bg-black/5"
                />
              )}

              <div className="flex items-center justify-end gap-2 pt-1">
                <PressButton
                  variant="subtle"
                  size="sm"
                  disabled={attBusy}
                  onClick={() => void withAttachmentBusy(() => saveAttachments([previewAttachment]))}
                >
                  <Download className="w-3.5 h-3.5" />
                  <span>{uiText("保存至下载")}</span>
                </PressButton>
                <PressButton
                  variant="primary"
                  size="sm"
                  disabled={attBusy}
                  onClick={() => void withAttachmentBusy(() => openAttachment(previewAttachment))}
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  <span>{uiText("打开文件")}</span>
                </PressButton>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Raw RFC 822 Source Viewer Modal */}
      <AnimatePresence>
        {rawSource !== null && (
          <motion.div
            key="raw-backdrop"
            data-ignore-keyboard
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={TRANSITION_FAST}
            onClick={() => setRawSource(null)}
            className="fixed inset-0 z-[230] flex items-center justify-center bg-black/40 backdrop-blur-xs p-6"
          >
            <motion.div
              key="raw-sheet"
              initial={{ opacity: 0, scale: 0.96, y: 8 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.96, y: 6 }}
              transition={SPRING_GENTLE}
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-[740px] max-h-[82vh] flex flex-col rounded-2xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] shadow-[var(--waftmail-modal-shadow)] overflow-hidden"
            >
              <div className="h-12 px-4 flex items-center justify-between border-b border-[var(--waftmail-border)] shrink-0">
                <div className="flex items-center gap-2 text-[13px] font-semibold text-[var(--waftmail-ink)]">
                  <FileCode2 className="w-4 h-4 text-[var(--waftmail-accent)]" />
                  <span>{uiText("邮件正文导出预览（不含附件和原始投递头）")}</span>
                </div>
                <div className="flex items-center gap-1.5">
                  <PressButton
                    variant="subtle"
                    size="sm"
                    onClick={() => {
                      void navigator.clipboard.writeText(rawSource);
                      setRawCopied(true);
                      toast.success(uiText("已复制导出正文"));
                      window.setTimeout(() => setRawCopied(false), 1500);
                    }}
                  >
                    {rawCopied ? (
                      <Check className="w-3.5 h-3.5 text-[var(--waftmail-green)]" />
                    ) : (
                      <Copy className="w-3.5 h-3.5" />
                    )}
                    <span>{rawCopied ? uiText("已复制") : uiText("复制源码")}</span>
                  </PressButton>
                  <PressButton
                    variant="subtle"
                    size="sm"
                    onClick={() => void handleDownloadEml()}
                  >
                    <FileDown className="w-3.5 h-3.5" />
                    <span>{uiText("下载 .eml")}</span>
                  </PressButton>
                  <PressButton
                    size="icon"
                    onClick={() => setRawSource(null)}
                  >
                    <X className="w-4 h-4" />
                  </PressButton>
                </div>
              </div>
              <pre className="flex-1 overflow-auto waftmail-scroll p-4 font-mono text-[11.5px] leading-[1.6] text-[var(--waftmail-ink-2)] whitespace-pre-wrap break-all waftmail-selectable bg-[var(--waftmail-list-bg)] m-0">
                {rawSource}
              </pre>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
});
