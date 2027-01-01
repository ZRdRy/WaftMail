import { uiDiagnostic, getUiLanguage, uiText, useUiLanguage } from "@/i18n";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { formatListTime } from "@/lib/listTime";
import { AnimatePresence, motion } from "motion/react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { takeRestoredListScroll } from "@/lib/releasedView";
import * as ContextMenu from "@radix-ui/react-context-menu";
import {
  Star,
  Paperclip,
  Archive,
  Trash2,
  RotateCcw,
  MailOpen,
  Mail,
  KeyRound,
  Copy,
  Check,
  Rows3,
  LayoutList,
  RefreshCw,
  ShieldAlert,
  Clock,
  Reply,
  AlertOctagon,
  Ban,
  ChevronRight,
  X,
  ListTodo,
  FolderInput,
  CheckCheck,
  Tags,
} from "lucide-react";
import { toast } from "sonner";
import { useWaftmailSelect, useWaftmailStore } from "@/store/useWaftmailStore";
import { PressButton } from "@/components/motion/PressButton";
import { DELETE_KEY } from "@/components/KeyCap";
import { AnimatedNumber } from "@/components/motion/AnimatedNumber";
import { MailListError } from "@/components/MailListError";
import { TriageChips } from "@/components/TriageChips";
import { TRIAGE_CATEGORIES, effectiveTriageFilter, triageFiltersOffered } from "@/lib/triage";
import { ReplyBadge } from "@/components/TriageTag";
import { AccountPasswordForm } from "@/components/AccountPasswordForm";
import { CustomSnoozeDialog } from "@/components/CustomSnoozeDialog";
import { SNOOZE_ICONS, SnoozePopover } from "@/components/SnoozePopover";
import { rememberSnoozeChoice, snoozeChoices } from "@/lib/snooze";
import { dragJustEnded, startThreadDrag } from "@/lib/threadDrag";
import { threadsInListOrder } from "@/lib/threadSelection";
import { deleteEntry } from "@/lib/deleteEntry";
import { getAvatarStyle } from "@/lib/avatarPalette";
import {
  EASE_APPLE,
  SPRING_TACTILE,
  TRANSITION_FAST,
} from "@/lib/motion";
import { cn } from "@/lib/cn";
import type { ThreadAction, ThreadSummary } from "@/types/mail";

const IS_MAC =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

type FlatRow =
  | { kind: "section"; key: string; title: string }
  | { kind: "thread"; key: string; thread: ThreadSummary };

const FOLDER_TITLES: Record<string, string> = {
  inbox: "收件箱",
  starred: "星标邮件",
  snoozed: "稍后处理",
  sent: "已发送",
  drafts: "草稿箱",
  archive: "归档邮件",
  spam: "垃圾邮件",
  trash: "废纸篓",
};

function formatRelativeTime(ms: number, nowMs: number): string {
  return formatListTime(ms, nowMs, getUiLanguage(), uiText);
}

function sectionBucket(ms: number, nowMs: number): string {
  const now = new Date(nowMs);
  const startOfToday = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate()
  ).getTime();
  if (ms >= startOfToday) return "今天";
  if (ms >= startOfToday - 86_400_000) return "昨天";
  if (ms >= startOfToday - 7 * 86_400_000) return "本周";
  return "更早";
}

const EMPTY_COPY: Record<string, string> = {
  inbox: "收件箱已清空",
  starred: "还没有星标邮件",
  snoozed: "没有稍后处理的邮件",
  sent: "还没有已发送的邮件",
  drafts: "没有草稿",
  archive: "归档里还没有邮件",
  spam: "没有垃圾邮件",
  trash: "废纸篓是空的",
};

/**
 * Whether `full` (an invisible copy of the wide version) no longer fits next to `rest`
 * inside `row`. Labels differ a lot in length between languages, so measure instead of
 * guessing a breakpoint.
 */
function useTooNarrow(
  row: RefObject<HTMLElement | null>,
  rest: RefObject<HTMLElement | null>,
  full: RefObject<HTMLElement | null>,
  active: boolean
): boolean {
  const [narrow, setNarrow] = useState(false);
  useLayoutEffect(() => {
    if (!active) return;
    const fit = () => {
      const [r, o, f] = [row.current, rest.current, full.current];
      if (!r || !o || !f) return;
      const style = getComputedStyle(r);
      const inner =
        r.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      const gap = parseFloat(style.columnGap) || 0;
      setNarrow(o.offsetWidth + gap + f.offsetWidth > inner);
    };
    fit();
    const observer = new ResizeObserver(fit);
    for (const el of [row.current, rest.current, full.current]) if (el) observer.observe(el);
    return () => observer.disconnect();
  }, [active, row, rest, full]);
  return narrow;
}

/** Ticks once a minute so relative timestamps and day sections stay current. */
function useMinuteClock(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

function ListSkeleton({ isCompact }: { isCompact: boolean }) {
  return (
    <div className="flex-1 overflow-hidden px-2 py-2" aria-hidden>
      {Array.from({ length: 9 }, (_, i) => (
        <div
          key={i}
          className={cn(
            "flex items-start gap-2 pl-5 pr-2.5 py-2 animate-pulse",
            isCompact ? "h-[54px]" : "h-[84px]"
          )}
          style={{ animationDelay: `${i * 70}ms`, opacity: 1 - i * 0.09 }}
        >
          <div className="mt-0.5 w-7 h-7 shrink-0 rounded-full bg-[var(--waftmail-wash-strong)]" />
          <div className="flex-1 min-w-0 space-y-2 pt-1">
            <div className="h-2.5 w-2/5 rounded-full bg-[var(--waftmail-wash-strong)]" />
            <div className="h-2.5 w-4/5 rounded-full bg-[var(--waftmail-wash)]" />
            {!isCompact && (
              <div className="h-2.5 w-3/5 rounded-full bg-[var(--waftmail-wash)]" />
            )}
          </div>
        </div>
      ))}
    </div>
  );
}

interface ThreadRowProps {
  thread: ThreadSummary;
  start: number;
  size: number;
  isSelected: boolean;
  isChecked: boolean;
  isCompact: boolean;
  isDark: boolean;
  showBottomDivider: boolean;
  /** Minute-resolution clock, so relative timestamps stay current. */
  now: number;
  /** The folder view the row is listed in: it decides what the delete control does. */
  folderRole: string;
  /** The decision model sorts this list, so mail waiting for a reply is marked. */
  replyBadges: boolean;
}

const ThreadRow = memo(function ThreadRow({
  thread: t,
  start,
  size,
  isSelected,
  isChecked,
  isCompact,
  isDark,
  showBottomDivider,
  now,
  folderRole,
  replyBadges,
}: ThreadRowProps) {
  useUiLanguage();
  const sender = t.participants[0] ?? { name: uiText("未知发件人"), email: "" };
  const avatarStyle = getAvatarStyle(sender.email || sender.name, isDark);
  const mutate = (action: ThreadAction) =>
    void useWaftmailStore.getState().mutateThreads([t.id], action);
  const removal = deleteEntry(t.isTrash, folderRole, [t.isDraft]);

  return (
    <div
      data-thread-id={t.id}
      style={{
        position: "absolute",
        top: 0,
        left: 0,
        width: "100%",
        height: `${size}px`,
        transform: `translateY(${start}px)`,
      }}
      className="py-[1.5px] overflow-hidden"
    >
      <div
        role="button"
        tabIndex={0}
        aria-current={isSelected ? "true" : undefined}
        onClick={(e) => {
          if (dragJustEnded()) return;
          const store = useWaftmailStore.getState();
          if (e.shiftKey) {
            store.selectRange(t.id);
          } else if (e.metaKey || (e.ctrlKey && !IS_MAC)) {
            store.toggleSelection(t.id);
          } else {
            // A plain click picks this one conversation, as in Mail and Finder, so a
            // following E or ⌫ cannot reach mail that was ticked earlier.
            if (store.selectedIds.length) store.clearSelection();
            void store.selectThread(t.id);
          }
        }}
        onPointerDown={(e) => {
          if (e.button !== 0 || e.shiftKey || e.metaKey || e.ctrlKey || e.altKey) return;
          if ((e.target as HTMLElement).closest("button")) return;
          const store = useWaftmailStore.getState();
          startThreadDrag(
            e.nativeEvent,
            store.selectedIds.includes(t.id) ? store.selectedIds : [t.id]
          );
        }}
        onKeyDown={(e) => {
          if (e.target !== e.currentTarget) return;
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            void useWaftmailStore.getState().selectThread(t.id);
          }
        }}
        className={cn(
          "group relative z-10 h-full flex items-start gap-2 rounded-[10px] pl-1.5 pr-2.5 py-2 transition-colors duration-120 cursor-default select-none outline-none focus-visible:ring-2 focus-visible:ring-[var(--waftmail-accent)]/45",
          isSelected
            ? "bg-[var(--waftmail-row-active-bg)] shadow-[var(--waftmail-row-active-shadow)]"
            : isChecked
            ? "bg-[var(--waftmail-accent-soft)]"
            : "hover:bg-[var(--waftmail-wash)]"
        )}
      >

        {/* Dedicated 10px Animated Unread Dot Gutter */}
        <div className="w-2.5 shrink-0 flex justify-center pt-[9px]">
          <AnimatePresence initial={false}>
            {t.isUnread && (
              <motion.span
                key="dot"
                initial={{ scale: 0, opacity: 0 }}
                animate={{ scale: 1, opacity: 1 }}
                exit={{ scale: 0, opacity: 0 }}
                transition={SPRING_TACTILE}
                className="w-[6px] h-[6px] rounded-full bg-[var(--waftmail-accent)]"
              />
            )}
          </AnimatePresence>
        </div>

        {/* Soft-Mineral Pastel Avatar with Smooth Checkbox Morph */}
        <button
          type="button"
          onClick={(e) => {
            e.stopPropagation();
            const store = useWaftmailStore.getState();
            if (e.shiftKey) store.selectRange(t.id);
            else store.toggleSelection(t.id);
          }}
          title={uiText("多选")}
          aria-label={isChecked ? uiText("取消选择") : uiText("选择这封邮件")}
          aria-pressed={isChecked}
          className="mt-0.5 w-7 h-7 shrink-0 rounded-full flex items-center justify-center text-[11.5px] font-semibold shadow-[inset_0_0_0_0.5px_rgba(0,0,0,0.06)] transition-transform duration-150 active:scale-95"
          style={
            isChecked
              ? {
                  backgroundColor: "var(--waftmail-accent)",
                  color: "#ffffff",
                }
              : avatarStyle
          }
        >
          <AnimatePresence mode="wait" initial={false}>
            {isChecked ? (
              <motion.span
                key="chk"
                initial={{ scale: 0.5, opacity: 0 }}
                animate={{ scale: 1, opacity: 1 }}
                exit={{ scale: 0.5, opacity: 0 }}
                transition={SPRING_TACTILE}
              >
                <Check className="w-3.5 h-3.5 stroke-[2.5]" />
              </motion.span>
            ) : (
              <motion.span
                key="mono"
                initial={{ scale: 0.8, opacity: 0 }}
                animate={{ scale: 1, opacity: 1 }}
                exit={{ scale: 0.8, opacity: 0 }}
                transition={TRANSITION_FAST}
              >
                {sender.name.slice(0, 1).toUpperCase() || "?"}
              </motion.span>
            )}
          </AnimatePresence>
        </button>

        {/* 3-line Editorial Typography */}
        <div className="min-w-0 flex-1">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5 min-w-0">
              <span
                className={cn(
                  "truncate text-[13px]",
                  t.isUnread
                    ? "font-semibold text-[var(--waftmail-ink)]"
                    : "font-medium text-[var(--waftmail-ink)]/85"
                )}
              >
                {sender.name}
              </span>
              {(t.securityRisk === "danger" ||
                t.securityRisk === "caution") && (
                <ShieldAlert role="img"
                  aria-label={t.securityRisk === "danger" ? uiText("会话含高风险邮件") : uiText("会话含需核实的邮件")}
                  className={cn(
                    "w-3.5 h-3.5 shrink-0",
                    t.securityRisk === "danger"
                      ? "text-[var(--waftmail-red)]"
                      : "text-[var(--waftmail-amber)]"
                  )}
                />
              )}
              {t.isAnswered && (
                <span className="shrink-0 text-[var(--waftmail-ink-3)]" role="img"
                  aria-label={uiText("已回复")} title={uiText("已回复")}>
                  <Reply className="size-3.5" aria-hidden="true" />
                </span>
              )}
              {t.messageCount > 1 && (
                <span className="text-[10.5px] font-medium text-[var(--waftmail-ink-3)] tabular-nums">
                  {t.messageCount}
                </span>
              )}
            </div>

            <div className="flex items-center gap-1 shrink-0 group-hover:opacity-0 transition-opacity duration-120">
              {t.isStarred && (
                <Star className="w-3 h-3 fill-[var(--waftmail-amber)] text-[var(--waftmail-amber)]" />
              )}
              {t.hasAttachments && (
                <Paperclip className="w-3 h-3 text-[var(--waftmail-ink-3)]" />
              )}
              <span className="text-[11px] text-[var(--waftmail-ink-3)] tabular-nums">
                {formatRelativeTime(t.lastDate, now)}
              </span>
            </div>
          </div>

          {!isCompact ? (
            <>
              <div className="mt-0.5 flex min-w-0 items-center gap-1.5">
                <AnimatePresence initial={false}>
                  {replyBadges && t.needsReply && <ReplyBadge key="reply" />}
                </AnimatePresence>
                <span
                  className={cn(
                    "truncate text-[12.5px]",
                    t.isUnread
                      ? "font-medium text-[var(--waftmail-ink)]"
                      : "font-normal text-[var(--waftmail-ink-2)]"
                  )}
                >
                  {t.subject || uiText("(无主题)")}
                </span>
              </div>
              <div className="truncate text-[11.5px] text-[var(--waftmail-ink-3)] mt-0.5 leading-snug">
                {t.snippet}
              </div>
            </>
          ) : (
            <div className="truncate text-[11.5px] text-[var(--waftmail-ink-3)] mt-0.5">
              <AnimatePresence initial={false}>
                {replyBadges && t.needsReply && <ReplyBadge key="reply" className="mr-1.5 align-[1px]" />}
              </AnimatePresence>
              <span className="text-[var(--waftmail-ink-2)] font-medium">
                {t.subject}
              </span>
              {" — "}
              {t.snippet}
            </div>
          )}
        </div>

        {/* Inset Whisper Hairline Divider */}
        {showBottomDivider && (
          <div className="pointer-events-none absolute bottom-0 left-12 right-3 h-[0.5px] bg-[var(--waftmail-border-subtle)] group-hover:opacity-0 transition-opacity" />
        )}

        {/* Hover Quick Actions Pill with Slide-in */}
        <div
          onClick={(e) => e.stopPropagation()}
          className="opacity-0 translate-x-1 group-hover:opacity-100 group-hover:translate-x-0 transition-all duration-140 ease-[cubic-bezier(0.22,1,0.36,1)] flex items-center gap-0.5 absolute right-2 top-1.5 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-1 py-0.5 shadow-[var(--waftmail-shadow-sm)]"
        >
          <button
            type="button"
            title={uiText("归档 (E)")}
            aria-label={uiText("归档")}
            onClick={() => mutate("archive")}
            className="p-1 rounded hover:bg-[var(--waftmail-wash)] text-[var(--waftmail-ink-2)] press-scale"
          >
            <Archive className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            title={t.isUnread ? uiText("标为已读") : uiText("标为未读")}
            aria-label={t.isUnread ? uiText("标为已读") : uiText("标为未读")}
            onClick={() => mutate(t.isUnread ? "read" : "unread")}
            className="p-1 rounded hover:bg-[var(--waftmail-wash)] text-[var(--waftmail-ink-2)] press-scale"
          >
            <MailOpen className="w-3.5 h-3.5" />
          </button>
          {removal.action === "restore" ? (
            <button
              type="button"
              title={removal.label}
              aria-label={removal.label}
              onClick={() => mutate("restore")}
              className="p-1 rounded hover:bg-[var(--waftmail-wash)] text-[var(--waftmail-ink-2)] press-scale"
            >
              <RotateCcw className="w-3.5 h-3.5" />
            </button>
          ) : (
            <button
              type="button"
              title={folderRole === "drafts" ? removal.label : uiText("删除")}
              aria-label={removal.label}
              onClick={() => mutate("trash")}
              className="p-1 rounded hover:bg-[rgba(229,72,77,0.12)] text-[var(--waftmail-red)] press-scale"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>
    </div>
  );
});

const MENU_ITEM =
  "flex items-center gap-2 rounded-lg px-2.5 py-1.5 text-[var(--waftmail-ink)] data-[highlighted]:bg-[var(--waftmail-wash)] outline-none cursor-default";
const MENU_ITEM_KEYED =
  "flex items-center justify-between rounded-lg px-2.5 py-1.5 text-[var(--waftmail-ink)] data-[highlighted]:bg-[var(--waftmail-wash)] outline-none cursor-default";

/** Right-click menu. `ids` is the whole selection when the clicked row is part of it. */
function ThreadMenuItems({ thread: t, ids, onCustomSnooze }: {
  thread: ThreadSummary; ids: string[]; onCustomSnooze: (ids: string[]) => void;
}) {
  useUiLanguage();
  const { mutateThreads, openReply, openMovePicker, threads, activeFolderRole, decisionConfig, fileThreads } =
    useWaftmailStore.getState();
  const multi = ids.length > 1;
  const members = multi ? threadsInListOrder(threads, ids) : [t];
  const anyUnread = members.some((x) => x.isUnread);
  const allStarred = members.length > 0 && members.every((x) => x.isStarred);
  const removal = deleteEntry(members.length > 0 && members.every((x) => x.isTrash), activeFolderRole, members.map((x) => x.isDraft));
  const filing = triageFiltersOffered(decisionConfig, activeFolderRole);
  const allNeedReply = members.length > 0 && members.every((x) => x.needsReply);
  const sameCategory = members.every((x) => x.triageCategory === members[0]?.triageCategory)
    ? members[0]?.triageCategory
    : undefined;
  return (
    <>
      {multi ? (
        <ContextMenu.Label className="px-2.5 pt-1 pb-1.5 text-[11px] font-medium text-[var(--waftmail-ink-3)]">
          {uiText("已选 {0} 个会话", ids.length)}
        </ContextMenu.Label>
      ) : (
        <ContextMenu.Item
          onSelect={() => void openReply(t.id, "reply")}
          className={MENU_ITEM}
        >
          <Reply className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
          <span>{uiText("回复邮件")}</span>
        </ContextMenu.Item>
      )}
      <ContextMenu.Item
        onSelect={() => void mutateThreads(ids, "archive")}
        className={MENU_ITEM_KEYED}
      >
        <span className="flex items-center gap-2">
          <Archive className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
          <span>{uiText("归档完成")}</span>
        </span>
        <span className="text-[10.5px] font-mono text-[var(--waftmail-ink-3)]">E</span>
      </ContextMenu.Item>
      <ContextMenu.Item
        onSelect={() => void mutateThreads(ids, anyUnread ? "read" : "unread")}
        className={MENU_ITEM_KEYED}
      >
        <span className="flex items-center gap-2">
          <MailOpen className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
          <span>{anyUnread ? uiText("标为已读") : uiText("标为未读")}</span>
        </span>
        <span className="text-[10.5px] font-mono text-[var(--waftmail-ink-3)]">U</span>
      </ContextMenu.Item>
      <ContextMenu.Item
        onSelect={() => void mutateThreads(ids, allStarred ? "unstar" : "star")}
        className={MENU_ITEM_KEYED}
      >
        <span className="flex items-center gap-2">
          <Star className="w-3.5 h-3.5 text-[var(--waftmail-amber)]" />
          <span>{allStarred ? uiText("取消星标") : uiText("添加星标")}</span>
        </span>
        <span className="text-[10.5px] font-mono text-[var(--waftmail-ink-3)]">S</span>
      </ContextMenu.Item>
      <ContextMenu.Sub>
        <ContextMenu.SubTrigger className="flex items-center justify-between rounded-lg px-2.5 py-1.5 text-[var(--waftmail-ink)] data-[highlighted]:bg-[var(--waftmail-wash)] data-[state=open]:bg-[var(--waftmail-wash)] outline-none cursor-default">
          <span className="flex items-center gap-2">
            <Clock className="w-3.5 h-3.5 text-[var(--waftmail-amber)]" />
            <span>{uiText("稍后提醒")}</span>
          </span>
          <span className="flex items-center gap-1 text-[10.5px] font-mono text-[var(--waftmail-ink-3)]">
            L
            <ChevronRight className="w-3 h-3" />
          </span>
        </ContextMenu.SubTrigger>
        <ContextMenu.Portal>
          <ContextMenu.SubContent
            sideOffset={4}
            className="waftmail-context-content z-[220] min-w-48 rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-1 shadow-[var(--waftmail-modal-shadow)] text-[12.5px]"
          >
            {/* Same times as the L choices, worked out when the menu opens. */}
            {snoozeChoices().map((choice) => {
              const Icon = SNOOZE_ICONS[choice.id];
              return (
                <ContextMenu.Item
                  key={choice.id}
                  onSelect={() => {
                    rememberSnoozeChoice(choice.id);
                    void mutateThreads(ids, "snooze", { snoozeUntil: choice.until });
                  }}
                  className="flex items-center gap-2 rounded-lg px-2.5 py-1.5 text-[var(--waftmail-ink)] data-[highlighted]:bg-[var(--waftmail-wash)] outline-none cursor-default"
                >
                  <Icon className="w-3.5 h-3.5 shrink-0 text-[var(--waftmail-amber)]" />
                  <span className="flex-1 whitespace-nowrap">{choice.label}</span>
                  <span className="pl-3 text-[11px] text-[var(--waftmail-ink-3)] tabular-nums whitespace-nowrap">
                    {choice.hint}
                  </span>
                </ContextMenu.Item>
              );
            })}
            <ContextMenu.Item className={MENU_ITEM} onSelect={() => onCustomSnooze(ids)}>
              <Clock className="w-3.5 h-3.5 text-[var(--waftmail-amber)]" />
              {uiText("自定义提醒时间")}
            </ContextMenu.Item>
          </ContextMenu.SubContent>
        </ContextMenu.Portal>
      </ContextMenu.Sub>
      {(filing.reply || filing.categories) && (
        <ContextMenu.Sub>
          <ContextMenu.SubTrigger className="flex items-center justify-between rounded-lg px-2.5 py-1.5 text-[var(--waftmail-ink)] data-[highlighted]:bg-[var(--waftmail-wash)] data-[state=open]:bg-[var(--waftmail-wash)] outline-none cursor-default">
            <span className="flex items-center gap-2">
              <Tags className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
              <span>{uiText("分类")}</span>
            </span>
            <ChevronRight className="w-3 h-3 text-[var(--waftmail-ink-3)]" />
          </ContextMenu.SubTrigger>
          <ContextMenu.Portal>
            <ContextMenu.SubContent
              sideOffset={4}
              data-triage-menu
              className="waftmail-context-content z-[220] min-w-44 rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-1 shadow-[var(--waftmail-modal-shadow)] text-[12.5px]"
            >
              {filing.reply && (
                <ContextMenu.CheckboxItem
                  checked={allNeedReply}
                  onCheckedChange={(checked) => void fileThreads(ids, { needsReply: checked })}
                  className={MENU_ITEM}
                >
                  <Check className={cn("w-3.5 h-3.5 shrink-0", allNeedReply ? "opacity-100" : "opacity-0")} />
                  <span>{uiText("待回复")}</span>
                </ContextMenu.CheckboxItem>
              )}
              {filing.reply && filing.categories && (
                <ContextMenu.Separator className="my-1 h-px bg-[var(--waftmail-border-subtle)]" />
              )}
              {filing.categories &&
                TRIAGE_CATEGORIES.map((item) => (
                  <ContextMenu.Item
                    key={item.id}
                    onSelect={() => void fileThreads(ids, { category: item.id })}
                    className={MENU_ITEM}
                  >
                    <Check className={cn("w-3.5 h-3.5 shrink-0", sameCategory === item.id ? "opacity-100" : "opacity-0")} />
                    <span>{uiText(item.label)}</span>
                  </ContextMenu.Item>
                ))}
            </ContextMenu.SubContent>
          </ContextMenu.Portal>
        </ContextMenu.Sub>
      )}
      <ContextMenu.Item
        onSelect={() => openMovePicker(ids)}
        className={MENU_ITEM_KEYED}
      >
        <span className="flex items-center gap-2">
          <FolderInput className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
          <span>{uiText("移到文件夹…")}</span>
        </span>
        <span className="text-[10.5px] font-mono text-[var(--waftmail-ink-3)]">V</span>
      </ContextMenu.Item>
      <ContextMenu.Separator className="my-1 h-px bg-[var(--waftmail-border-subtle)]" />
      <ContextMenu.Item
        onSelect={() => void mutateThreads(ids, activeFolderRole === "spam" ? "notSpam" : "spam")}
        className={MENU_ITEM}
      >
        {activeFolderRole === "spam" ? (
          <Ban className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
        ) : (
          <AlertOctagon className="w-3.5 h-3.5 text-[var(--waftmail-amber)]" />
        )}
        <span>{activeFolderRole === "spam" ? uiText("不是垃圾邮件") : uiText("移入垃圾邮件")}</span>
      </ContextMenu.Item>
      {removal.action === "restore" ? (
        <ContextMenu.Item onSelect={() => void mutateThreads(ids, "restore")} className={MENU_ITEM}>
          <RotateCcw className="w-3.5 h-3.5 text-[var(--waftmail-ink-2)]" />
          <span>{removal.label}</span>
        </ContextMenu.Item>
      ) : (
        <ContextMenu.Item
          onSelect={() => void mutateThreads(ids, "trash")}
          className="flex items-center justify-between rounded-lg px-2.5 py-1.5 text-[var(--waftmail-red)] data-[highlighted]:bg-[rgba(220,38,38,0.1)] outline-none cursor-default"
        >
          <span className="flex items-center gap-2">
            <Trash2 className="w-3.5 h-3.5" />
            <span>{removal.label}</span>
          </span>
          <span className="text-[10.5px] font-mono opacity-70">⌫</span>
        </ContextMenu.Item>
      )}
    </>
  );
}

export const MessageList = memo(function MessageList() {
  const locale = useUiLanguage();
  const {
    threads,
    hasMoreThreads,
    loadMoreThreads,
    folders,
    activeAccountId,
    activeFolderRole,
    activeFolderId,
    selectedThreadId,
    selectedIds,
    selectionCursor,
    onlyUnread,
    hasAttachment,
    decisionConfig,
    triageFilter,
    setTriageFilter,
    settings,
    resolvedTheme,
    syncStatus,
    listStatus,
    refreshThreads,
    toggleFilterUnread,
    toggleFilterAttachment,
    clearSelection,
    mutateThreads,
    updateSettings,
    syncNow,
    setSettingsOpen,
    setViewMode,
    accounts,
    reauthorizingId,
    reauthorizeAccount,
    openMovePicker,
    markFolderRead,
  } = useWaftmailSelect(
    "threads",
    "hasMoreThreads",
    "loadMoreThreads",
    "folders",
    "activeAccountId",
    "activeFolderRole",
    "activeFolderId",
    "selectedThreadId",
    "selectedIds",
    "selectionCursor",
    "onlyUnread",
    "hasAttachment",
    "decisionConfig",
    "triageFilter",
    "setTriageFilter",
    "settings",
    "resolvedTheme",
    "syncStatus",
    "listStatus",
    "refreshThreads",
    "toggleFilterUnread",
    "toggleFilterAttachment",
    "clearSelection",
    "mutateThreads",
    "updateSettings",
    "syncNow",
    "setSettingsOpen",
    "setViewMode",
    "accounts",
    "reauthorizingId",
    "reauthorizeAccount",
    "openMovePicker",
    "markFolderRead"
  );

  const parentRef = useRef<HTMLDivElement>(null);
  const [otpCopied, setOtpCopied] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  // One context menu serves the whole list: the row it was opened on, and what it acts on.
  const [customSnoozeIds, setCustomSnoozeIds] = useState<string[] | null>(null);
  const [menuTarget, setMenuTarget] = useState<{ thread: ThreadSummary; ids: string[] } | null>(null);
  const now = useMinuteClock();

  const otpThreads = useMemo(
    () => threads.filter((t) => t.isUnread && t.otpCode),
    [threads]
  );

  // Sections only move when the calendar day does.
  const dayStart = new Date(now).setHours(0, 0, 0, 0);
  const rows = useMemo<FlatRow[]>(() => {
    const out: FlatRow[] = [];
    let currentSection = "";
    for (const thread of threads) {
      const sec = sectionBucket(thread.lastDate, dayStart);
      if (sec !== currentSection) {
        currentSection = sec;
        out.push({ kind: "section", key: `sec:${sec}`, title: sec });
      }
      out.push({ kind: "thread", key: thread.id, thread });
    }
    return out;
  }, [threads, dayStart]);

  const checkedIds = useMemo(() => new Set(selectedIds), [selectedIds]);
  const checkedThreads = useMemo(
    () => threads.filter((t) => checkedIds.has(t.id)),
    [threads, checkedIds]
  );
  const checkedUnread = checkedThreads.some((t) => t.isUnread);
  const checkedStarred =
    checkedThreads.length > 0 && checkedThreads.every((t) => t.isStarred);
  const checkedRemoval = deleteEntry(
    checkedThreads.length > 0 && checkedThreads.every((t) => t.isTrash),
    activeFolderRole,
    checkedThreads.map((t) => t.isDraft),
  );

  const isCompact = settings.listDensity === "list";
  const visibleSyncs = Object.values(syncStatus).filter(
    (s) => activeAccountId === null || s.accountId === activeAccountId,
  );
  const syncingEntry = visibleSyncs.find((s) => s.state === "syncing" || s.state === "writing");
  const errorEntry = visibleSyncs.find((s) => s.needsReauth)
    ?? visibleSyncs.find((s) => s.needsReview)
    ?? visibleSyncs.find((s) => s.state === "error");
  const retryingEntry = visibleSyncs.find((s) => s.state === "retrying");
  // An account that waits for the user to sign in again or give a new password: retrying
  // cannot help, so the strip offers the fix itself. Also after a restart, when background
  // sync has stopped for it and no error is reported any more.
  const errorAccount = errorEntry && accounts.find((a) => a.id === errorEntry.accountId);
  const signInAccount =
    (errorAccount && (errorEntry?.needsReauth || errorAccount.needsReauth) ? errorAccount : undefined) ??
    accounts.find(
      (a) =>
        a.needsReauth &&
        a.provider !== "demo" &&
        (activeAccountId === null || a.id === activeAccountId)
    );
  const [passwordFormFor, setPasswordFormFor] = useState<string | null>(null);
  const passwordFormOpen =
    signInAccount?.authMethod === "password" && passwordFormFor === signInAccount.id;
  const isSyncing = Boolean(syncingEntry);
  const isDark = resolvedTheme === "dark";
  // What the decision model concluded can narrow the inbox as well (see TriageChips).
  const triageActive = effectiveTriageFilter(decisionConfig, activeFolderRole, triageFilter) !== null;
  const replyBadges = triageFiltersOffered(decisionConfig, activeFolderRole).reply;
  const filtersActive = onlyUnread || hasAttachment || triageActive;

  // The virtualizer lays every row out again whenever this function is a new one, so it
  // is replaced only when a row's key or estimated height can differ: with the rows, and
  // with the density that `estimateSize` reads.
  const getItemKey = useCallback(
    (idx: number) => rows[idx]?.key ?? idx,
    [rows, isCompact]
  );
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    getItemKey,
    estimateSize: (idx) => {
      const r = rows[idx];
      if (!r || r.kind === "section") return 26;
      return isCompact ? 54 : 84;
    },
    overscan: 8,
    // The scroller has vertical padding the virtualizer cannot see; without this the row
    // reached by keyboard ends up clipped at the edge.
    scrollPaddingStart: 6,
    scrollPaddingEnd: 14,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [virtualizer, isCompact]);

  // Follow the selection (keyboard navigation), but never pull the list back to it when
  // the data merely refreshes while the user has scrolled elsewhere.
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  useEffect(() => {
    if (!selectedThreadId) return;
    const idx = rowsRef.current.findIndex(
      (r) => r.kind === "thread" && r.thread.id === selectedThreadId
    );
    if (idx >= 0) {
      virtualizer.scrollToIndex(idx, { align: "auto" });
    }
  }, [selectedThreadId, virtualizer]);

  // A page rebuilt after a background release puts the list back where it was, once the
  // rows it had loaded are there again.
  const placeRestored = useRef(false);
  useEffect(() => {
    if (placeRestored.current || listStatus !== "ready") return;
    placeRestored.current = true;
    const top = takeRestoredListScroll();
    if (top > 0) virtualizer.scrollToOffset(top);
  }, [listStatus, virtualizer]);

  // Keep the moving end of a Shift+↑/↓ range in view.
  useEffect(() => {
    if (!selectionCursor) return;
    const idx = rowsRef.current.findIndex(
      (r) => r.kind === "thread" && r.thread.id === selectionCursor
    );
    if (idx >= 0) virtualizer.scrollToIndex(idx, { align: "auto" });
  }, [selectionCursor, virtualizer]);

  const virtualItems = virtualizer.getVirtualItems();

  const loadingMoreRef = useRef(false);
  const loadMore = async () => {
    if (loadingMoreRef.current) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      await loadMoreThreads();
    } catch (e) {
      toast.error(uiDiagnostic(e));
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  };
  const loadMoreRef = useRef(loadMore);
  loadMoreRef.current = loadMore;

  // Fetch the next page as the end of the list scrolls into view.
  const lastVisibleIndex = virtualItems[virtualItems.length - 1]?.index ?? -1;
  const nearEnd = rows.length > 0 && lastVisibleIndex >= rows.length - 6;
  useEffect(() => {
    if (nearEnd && hasMoreThreads) void loadMoreRef.current();
  }, [nearEnd, hasMoreThreads, rows.length]);

  const folderTitle = useMemo(() => {
    if (activeFolderId) {
      return folders.find((f) => f.id === activeFolderId)?.name ?? uiText("文件夹");
    }
    return uiText(FOLDER_TITLES[activeFolderRole] ?? "收件箱");
  }, [activeFolderId, activeFolderRole, folders, locale]);

  const copyOtp = (code: string, threadId: string) => {
    void navigator.clipboard.writeText(code);
    setOtpCopied(true);
    toast.success(uiText("验证码 {0} 已复制", code));
    window.setTimeout(() => {
      setOtpCopied(false);
      void mutateThreads([threadId], "read", { silent: true });
    }, 600);
  };

  // Unread mail in this folder, counted by the database so mail beyond the loaded page counts.
  const folderUnread = useMemo(() => {
    if (activeFolderId) {
      return folders.find((f) => f.id === activeFolderId)?.unreadCount ?? 0;
    }
    return folders
      .filter(
        (f) =>
          f.role === activeFolderRole &&
          (!activeAccountId || f.accountId === activeAccountId)
      )
      .reduce((sum, f) => sum + f.unreadCount, 0);
  }, [folders, activeFolderId, activeFolderRole, activeAccountId]);
  // "Mark all read" covers the whole folder; while a decision-model filter narrows the
  // list it would mark mail that is not shown, so it is not offered then.
  const canMarkAllRead =
    !triageActive && (threads.some((t) => t.isUnread) || (!hasAttachment && folderUnread > 0));

  // On a narrow list, keep the icons and drop the words that would not fit.
  const chipRow = useRef<HTMLDivElement>(null);
  const chipGroup = useRef<HTMLDivElement>(null);
  const markReadFull = useRef<HTMLSpanElement>(null);
  const markReadIconOnly = useTooNarrow(chipRow, chipGroup, markReadFull, canMarkAllRead);
  const batchRow = useRef<HTMLDivElement>(null);
  const batchButtons = useRef<HTMLDivElement>(null);
  const batchCountFull = useRef<HTMLSpanElement>(null);
  const batchCountOnly = useTooNarrow(batchRow, batchButtons, batchCountFull, selectedIds.length > 0);

  const clearFilters = () => {
    if (onlyUnread) void toggleFilterUnread();
    if (hasAttachment) void toggleFilterAttachment();
    if (triageActive) void setTriageFilter(null);
  };

  const firstLoad = threads.length === 0 && listStatus === "loading";
  const emptyList = threads.length === 0 && listStatus === "ready";

  return (
    <section data-tour="list" className="@container/message-list relative h-full flex flex-col border-r border-[var(--waftmail-border)] bg-[var(--waftmail-list-bg)] min-w-0">
      {/* Integrated 52px Draggable Header */}
      <div
        data-tauri-drag-region="deep"
        className="h-[52px] px-3 flex items-center justify-between gap-1.5 shrink-0 @min-[400px]/message-list:px-3.5"
      >
        <div className="flex items-baseline gap-1.5 min-w-0">
          <h1 title={folderTitle} className="text-[15px] font-semibold tracking-[-0.02em] text-[var(--waftmail-ink)] truncate">
            {folderTitle}
          </h1>
          <AnimatedNumber
            value={threads.length}
            className="text-[11px] text-[var(--waftmail-ink-3)]"
          />
        </div>

        <div className="@container/list-tools flex flex-1 min-w-28 items-center justify-end gap-1.5">
          {/* Going through the inbox one message at a time is a way of reading this list. */}
          {activeFolderRole === "inbox" && !activeFolderId && (
            <PressButton
              size="icon"
              data-tour="flow"
              tooltip={uiText("逐封处理")}
              onClick={() => setViewMode("flow")}
              className="waftmail-liquid-pill w-8 h-8 p-0 text-[12px] hover:bg-[var(--waftmail-liquid-hover)] @min-[216px]/list-tools:w-auto @min-[216px]/list-tools:px-3"
            >
              <ListTodo className="w-3.5 h-3.5" />
              <span className="hidden @min-[216px]/list-tools:inline">{uiText("逐封处理")}</span>
            </PressButton>
          )}
          <div className="waftmail-liquid-pill px-0.5">
            <PressButton
              size="icon"
              tooltip={uiText("同步邮箱")}
              disabled={isSyncing}
              onClick={() => void syncNow(activeAccountId)}
              className="waftmail-liquid-seg w-[32px] p-0"
            >
              <RefreshCw
                className={cn(
                  "w-3.5 h-3.5 transition-transform",
                  isSyncing && "animate-spin text-[var(--waftmail-accent)]"
                )}
              />
            </PressButton>
            <span className="waftmail-liquid-divider" />
            <PressButton
              size="icon"
              tooltip={isCompact ? uiText("切换卡片视图") : uiText("切换紧凑列表")}
              onClick={() =>
                void updateSettings((saved) => ({
                  listDensity: saved.listDensity === "list" ? "card" : "list",
                }))
              }
              className="waftmail-liquid-seg w-[32px] p-0"
            >
              {isCompact ? (
                <Rows3 className="w-3.5 h-3.5" />
              ) : (
                <LayoutList className="w-3.5 h-3.5" />
              )}
            </PressButton>
          </div>
        </div>
      </div>

      {/* Quiet Filter Chips Strip */}
      <div className="px-3 pb-2 border-b border-[var(--waftmail-border-subtle)] shrink-0">
        <div ref={chipRow} className="relative flex items-center gap-1.5">
          <div ref={chipGroup} role="group" aria-label={uiText("邮件筛选")} className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={clearFilters}
              aria-pressed={!filtersActive}
              className={cn(
                "min-h-6 px-2.5 rounded-full text-[11px] font-medium transition-colors press-scale cursor-default",
                !filtersActive
                  ? "bg-[var(--waftmail-wash-strong)] text-[var(--waftmail-ink)]"
                  : "text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink-2)]"
              )}
            >
              {uiText("全部")}
            </button>
            <button
              type="button"
              onClick={() => void toggleFilterUnread()}
              aria-pressed={onlyUnread}
              className={cn(
                "min-h-6 px-2.5 rounded-full text-[11px] font-medium transition-colors press-scale cursor-default",
                onlyUnread
                  ? "bg-[var(--waftmail-accent-soft)] text-[var(--waftmail-accent-text)]"
                  : "text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink-2)]"
              )}
            >
              {uiText("未读")}
            </button>
            <button
              type="button"
              onClick={() => void toggleFilterAttachment()}
              aria-pressed={hasAttachment}
              className={cn(
                "min-h-6 px-2.5 rounded-full text-[11px] font-medium transition-colors press-scale cursor-default",
                hasAttachment
                  ? "bg-[var(--waftmail-accent-soft)] text-[var(--waftmail-accent-text)]"
                  : "text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink-2)]"
              )}
            >
              {uiText("有附件")}
            </button>
            <TriageChips />
          </div>
          {canMarkAllRead && (
            <>
              <button
                type="button"
                onClick={() => void markFolderRead()}
                aria-label={uiText("全部已读")}
                title={uiText("把这个文件夹里的未读邮件全部标为已读，包括还没加载的")}
                className="ml-auto shrink-0 min-h-6 px-2 rounded-full inline-flex items-center gap-1 text-[11px] font-medium text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink-2)] transition-colors press-scale cursor-default"
              >
                <CheckCheck className="w-3.5 h-3.5" />
                {!markReadIconOnly && <span>{uiText("全部已读")}</span>}
              </button>
              <span
                ref={markReadFull}
                aria-hidden
                className="invisible absolute right-0 px-2 inline-flex items-center gap-1 text-[11px] font-medium whitespace-nowrap pointer-events-none"
              >
                <CheckCheck className="w-3.5 h-3.5" />
                {uiText("全部已读")}
              </span>
            </>
          )}
        </div>

        {/* Smooth Height-Animated Batch Selection Bar */}
        <AnimatePresence initial={false}>
          {selectedIds.length > 0 && (
            <motion.div
              key="batch-bar"
              initial={{ opacity: 0, height: 0, marginTop: 0 }}
              animate={{ opacity: 1, height: "auto", marginTop: 6 }}
              exit={{ opacity: 0, height: 0, marginTop: 0 }}
              transition={{ duration: 0.16, ease: EASE_APPLE }}
              className="overflow-hidden"
            >
              <div
                ref={batchRow}
                className="relative flex items-center justify-between gap-1.5 rounded-[9px] bg-[var(--waftmail-accent-soft)] pl-2.5 pr-1 py-1 text-[12px]"
              >
                <span className="font-medium text-[var(--waftmail-accent-text)] flex items-center gap-1 min-w-0 whitespace-nowrap">
                  {!batchCountOnly && uiText("已选")} <AnimatedNumber value={selectedIds.length} />
                </span>
                <span
                  ref={batchCountFull}
                  aria-hidden
                  className="invisible absolute left-0 font-medium whitespace-nowrap pointer-events-none"
                >
                  {uiText("已选")} {selectedIds.length}
                </span>
                <div ref={batchButtons} className="flex items-center gap-px">
                  <PressButton
                    size="icon"
                    tooltip={uiText("归档")}
                    shortcut="E"
                    onClick={() => void mutateThreads(selectedIds, "archive")}
                  >
                    <Archive className="w-3.5 h-3.5" />
                  </PressButton>
                  <SnoozePopover
                    key={selectedIds.join(",")}
                    scope="selection"
                    onSelect={(until) =>
                      void mutateThreads(selectedIds, "snooze", { snoozeUntil: until })
                    }
                  >
                    <PressButton size="icon" tooltip={uiText("稍后提醒")} shortcut="L">
                      <Clock className="w-3.5 h-3.5" />
                    </PressButton>
                  </SnoozePopover>
                  <PressButton
                    size="icon"
                    tooltip={checkedUnread ? uiText("标为已读") : uiText("标为未读")}
                    shortcut="U"
                    onClick={() =>
                      void mutateThreads(selectedIds, checkedUnread ? "read" : "unread")
                    }
                  >
                    {checkedUnread ? (
                      <MailOpen className="w-3.5 h-3.5" />
                    ) : (
                      <Mail className="w-3.5 h-3.5" />
                    )}
                  </PressButton>
                  <PressButton
                    size="icon"
                    tooltip={checkedStarred ? uiText("取消星标") : uiText("添加星标")}
                    shortcut="S"
                    onClick={() =>
                      void mutateThreads(selectedIds, checkedStarred ? "unstar" : "star")
                    }
                  >
                    <Star
                      className={cn(
                        "w-3.5 h-3.5",
                        checkedStarred && "fill-[var(--waftmail-amber)] text-[var(--waftmail-amber)]"
                      )}
                    />
                  </PressButton>
                  <PressButton
                    size="icon"
                    tooltip={uiText("移到文件夹…")}
                    shortcut="V"
                    onClick={() => openMovePicker(selectedIds)}
                  >
                    <FolderInput className="w-3.5 h-3.5" />
                  </PressButton>
                  {checkedRemoval.action === "restore" ? (
                    <PressButton
                      size="icon"
                      tooltip={checkedRemoval.label}
                      onClick={() => void mutateThreads(selectedIds, "restore")}
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                    </PressButton>
                  ) : (
                    <PressButton
                      size="icon"
                      variant="danger"
                      tooltip={checkedRemoval.label}
                      shortcut={DELETE_KEY}
                      onClick={() => void mutateThreads(selectedIds, "trash")}
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </PressButton>
                  )}
                  <PressButton
                    size="icon"
                    tooltip={uiText("取消")}
                    onClick={clearSelection}
                  >
                    <X className="w-3.5 h-3.5" />
                  </PressButton>
                </div>
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>

      {/* Smooth Height-Animated Quiet OTP Card */}
      <AnimatePresence initial={false}>
        {otpThreads.length > 0 && activeFolderRole === "inbox" && (
          <motion.div
            key={otpThreads[0].id}
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ duration: 0.18, ease: EASE_APPLE }}
            className="overflow-hidden shrink-0"
          >
            <div className="mx-2.5 mt-2 rounded-[10px] bg-[var(--waftmail-row-active-bg)] shadow-[var(--waftmail-row-active-shadow)] px-3 py-2 flex items-center justify-between gap-2">
              <div className="flex items-center gap-2.5 min-w-0">
                <span className="w-6 h-6 rounded-md bg-[var(--waftmail-accent-soft)] text-[var(--waftmail-accent-text)] flex items-center justify-center shrink-0">
                  <KeyRound className="w-3.5 h-3.5" />
                </span>
                <div className="min-w-0">
                  <div className="text-[10.5px] text-[var(--waftmail-ink-3)] truncate">
                    {uiText("{0} · 验证码", otpThreads[0].participants[0]?.name || uiText("未知发件人"))}
                  </div>
                  <div className="font-mono text-[13.5px] font-bold tracking-widest text-[var(--waftmail-ink)] leading-tight">
                    {otpThreads[0].otpCode}
                  </div>
                </div>
              </div>
              <PressButton
                variant="subtle"
                size="sm"
                onClick={() =>
                  copyOtp(otpThreads[0].otpCode!, otpThreads[0].id)
                }
                className="h-6.5 text-[11px] rounded-md"
              >
                <AnimatePresence mode="wait" initial={false}>
                  {otpCopied ? (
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
              </PressButton>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Virtualized Thread List */}
      {listStatus === "error" && (
        <MailListError centered={!threads.length} onRetry={() => void refreshThreads()} />
      )}
      {firstLoad ? (
        <ListSkeleton isCompact={isCompact} />
      ) : threads.length === 0 ? (
        emptyList && <div className="flex-1 flex flex-col items-center justify-center p-8 text-center">
          <div className="w-10 h-10 rounded-2xl bg-[var(--waftmail-wash)] flex items-center justify-center mb-2.5">
            <Mail className="w-4 h-4 text-[var(--waftmail-ink-3)]" />
          </div>
          <div className="text-[13px] font-medium text-[var(--waftmail-ink-2)]">
            {filtersActive
              ? uiText("没有符合筛选条件的邮件")
              : activeFolderId
                ? uiText("这个文件夹还是空的")
                : uiText(EMPTY_COPY[activeFolderRole] ?? "这里还没有邮件")}
          </div>
          {filtersActive && (
            <button
              type="button"
              onClick={clearFilters}
              className="mt-2.5 rounded-full bg-[var(--waftmail-wash)] hover:bg-[var(--waftmail-wash-strong)] px-3 py-1 text-[11.5px] font-medium text-[var(--waftmail-accent-text)] transition-colors press-scale cursor-default"
            >
              {uiText("清除筛选")}
            </button>
          )}
        </div>
      ) : (
        <ContextMenu.Root>
          <ContextMenu.Trigger asChild>
            <div
              ref={parentRef}
              onContextMenu={(e) => {
                const id = (e.target as HTMLElement).closest<HTMLElement>(
                  "[data-thread-id]"
                )?.dataset.threadId;
                const hit = id ? threads.find((x) => x.id === id) : undefined;
                if (hit) {
                  setMenuTarget({
                    thread: hit,
                    ids: checkedIds.has(hit.id) ? selectedIds : [hit.id],
                  });
                }
                // Nothing under the pointer: show no menu at all.
                else e.preventDefault();
              }}
              data-waft-scroll="list"
              className="flex-1 overflow-y-auto waftmail-scroll px-2 py-1.5"
            >
              <div
                style={{
                  height: `${virtualizer.getTotalSize()}px`,
                  width: "100%",
                  position: "relative",
                }}
              >
                {virtualItems.map((vItem) => {
                  const row = rows[vItem.index];
                  if (!row) return null;

                  if (row.kind === "section") {
                    return (
                      <div
                        key={row.key}
                        style={{
                          position: "absolute",
                          top: 0,
                          left: 0,
                          width: "100%",
                          height: `${vItem.size}px`,
                          transform: `translateY(${vItem.start}px)`,
                        }}
                        className="flex items-center px-3 text-[10.5px] font-semibold tracking-wide text-[var(--waftmail-ink-3)]"
                      >
                        {uiText(row.title)}
                      </div>
                    );
                  }

                  const isSelected = selectedThreadId === row.thread.id;
                  const nextRow = rows[vItem.index + 1];
                  return (
                    <ThreadRow
                      key={row.key}
                      thread={row.thread}
                      start={vItem.start}
                      size={vItem.size}
                      isSelected={isSelected}
                      isChecked={checkedIds.has(row.thread.id)}
                      isCompact={isCompact}
                      isDark={isDark}
                      showBottomDivider={
                        !isSelected &&
                        nextRow?.kind === "thread" &&
                        nextRow.thread.id !== selectedThreadId
                      }
                      now={now}
                      folderRole={activeFolderRole}
                      replyBadges={replyBadges}
                    />
                  );
                })}
              </div>
              {hasMoreThreads && (
                <div className="py-3 flex justify-center">
                  <button
                    type="button"
                    disabled={loadingMore}
                    onClick={() => void loadMore()}
                    className="rounded-full bg-[var(--waftmail-wash)] hover:bg-[var(--waftmail-wash-strong)] px-4 py-1.5 text-[12px] font-medium text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)] transition-colors press-scale cursor-default disabled:opacity-50"
                  >
                    {loadingMore ? uiText("正在加载…") : uiText("加载更早的邮件")}
                  </button>
                </div>
              )}
            </div>
          </ContextMenu.Trigger>

          <ContextMenu.Portal>
            <ContextMenu.Content
              onCloseAutoFocus={(e) => {
                // The folder picker takes the focus for its search field.
                if (useWaftmailStore.getState().movePicker) e.preventDefault();
              }}
              className="waftmail-context-content z-[220] w-48 rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-1 shadow-[var(--waftmail-modal-shadow)] text-[12.5px]"
            >
              {menuTarget && (
                <ThreadMenuItems thread={menuTarget.thread} ids={menuTarget.ids} onCustomSnooze={setCustomSnoozeIds} />
              )}
            </ContextMenu.Content>
          </ContextMenu.Portal>
        </ContextMenu.Root>
      )}

      {customSnoozeIds && <CustomSnoozeDialog
        onSelect={(until) => void mutateThreads(customSnoozeIds, "snooze", { snoozeUntil: until })}
        onClose={() => setCustomSnoozeIds(null)} />}

      {/* Calm Height-Animated Live Sync / Error Strip */}
      <AnimatePresence initial={false}>
        {(syncingEntry || errorEntry || retryingEntry || signInAccount) && (
          <motion.div
            key="sync-footer"
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ duration: 0.16, ease: EASE_APPLE }}
            className={cn(
              "overflow-hidden border-t border-[var(--waftmail-border-subtle)] shrink-0",
              // A one-line sync notice can use the bottom of the empty pane without moving its center.
              emptyList && !signInAccount && "absolute inset-x-0 bottom-0",
            )}
          >
            {signInAccount ? (
              <div className="px-3 py-1.5 text-[11px]">
                <div className="flex items-center justify-between gap-2">
                  <span
                    role="alert"
                    className="truncate text-[var(--waftmail-red)]"
                    title={
                      errorEntry?.accountId === signInAccount.id
                        ? uiDiagnostic(errorEntry.detail)
                        : undefined
                    }
                  >
                    {signInAccount.authMethod === "password"
                      ? uiText("服务器拒绝了 {0} 的邮箱密码或授权码", signInAccount.email)
                      : uiText("{0} 需要重新授权", signInAccount.email)}
                  </span>
                  {signInAccount.authMethod === "password" ? (
                    <button
                      type="button"
                      onClick={() =>
                        setPasswordFormFor(passwordFormOpen ? null : signInAccount.id)
                      }
                      className="shrink-0 font-medium text-[var(--waftmail-accent-text)] hover:underline cursor-default"
                    >
                      {passwordFormOpen ? uiText("取消") : uiText("更新密码")}
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={reauthorizingId !== null}
                      onClick={() => void reauthorizeAccount(signInAccount)}
                      className="shrink-0 font-medium text-[var(--waftmail-accent-text)] hover:underline disabled:opacity-60 disabled:no-underline cursor-default"
                    >
                      {reauthorizingId === signInAccount.id
                        ? uiText("等待浏览器授权")
                        : uiText("重新授权")}
                    </button>
                  )}
                </div>
                <AnimatePresence initial={false}>
                  {passwordFormOpen && (
                    <motion.div
                      key={signInAccount.id}
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: "auto" }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={{ duration: 0.16, ease: EASE_APPLE }}
                      className="overflow-hidden"
                    >
                      <AccountPasswordForm
                        account={signInAccount}
                        onDone={() => setPasswordFormFor(null)}
                        onCancel={() => setPasswordFormFor(null)}
                        className="pt-1.5 pb-0.5"
                      />
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            ) : (
            <div className="px-3 py-1.5 flex items-center justify-between gap-2 text-[11px]">
              <span
                className="truncate text-[var(--waftmail-ink-3)]"
                role="status"
                title={uiDiagnostic((syncingEntry || errorEntry || retryingEntry)?.detail ?? "")}
              >
                {syncingEntry?.state === "writing"
                  ? uiText("正在提交邮件操作，剩余 {0} 项", syncingEntry.pendingOpsCount)
                  : syncingEntry?.progress
                  ? uiText("正在同步 {0}…", syncingEntry.progress.folder)
                  : syncingEntry || errorEntry
                    ? uiDiagnostic((syncingEntry || errorEntry)?.detail ?? "")
                    : retryingEntry && (retryingEntry.pendingOpsCount > 0
                      ? uiText("有 {0} 项邮件操作等待提交", retryingEntry.pendingOpsCount)
                      : uiText("邮箱连接暂时失败，等待重试"))}
              </span>
              {syncingEntry?.progress && (
                <span className="shrink-0 tabular-nums text-[var(--waftmail-ink-2)]"
                  role="progressbar" aria-label={uiText("正在同步 {0}…", syncingEntry.progress.folder)}
                  aria-valuemin={0} aria-valuemax={syncingEntry.progress.total}
                  aria-valuenow={syncingEntry.progress.completed}>
                  {syncingEntry.progress.completed.toLocaleString()} / {syncingEntry.progress.total.toLocaleString()}
                </span>
              )}
              {!syncingEntry && (errorEntry || retryingEntry) && (
                <button
                  type="button"
                  onClick={() =>
                    errorEntry?.needsReview
                      ? setSettingsOpen(true, "accounts")
                      : void syncNow((errorEntry || retryingEntry)?.accountId)
                  }
                  className="shrink-0 font-medium text-[var(--waftmail-accent-text)] hover:underline cursor-default"
                >
                  {errorEntry?.needsReview ? uiText("去处理") : uiText("重试")}
                </button>
              )}
            </div>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
});
