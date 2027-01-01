import { uiText, useUiLanguage } from "@/i18n";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Archive, FolderInput, Inbox, Send, Tag } from "lucide-react";
import { useWaftmailSelect } from "@/store/useWaftmailStore";
import { SPRING_GENTLE, TRANSITION_FAST } from "@/lib/motion";
import {
  moveOptions,
  recentMoveTargets,
  recentRank,
  type MoveOption,
} from "@/lib/moveTargets";
import { cn } from "@/lib/cn";
import type { ThreadSummary } from "@/types/mail";

/** How many recently used destinations lead the list before the rest. */
const RECENT_SHOWN = 5;

/** 0 = no match. Prefix beats word start beats substring beats scattered letters. */
function matchScore(name: string, query: string): number {
  if (!query) return 1;
  const text = name.toLowerCase();
  if (text.startsWith(query)) return 4;
  const at = text.indexOf(query);
  if (at > 0) return /[\s/._-]/.test(text[at - 1]) ? 3 : 2;
  let from = 0;
  for (const ch of query) {
    from = text.indexOf(ch, from);
    if (from < 0) return 0;
    from += 1;
  }
  return 1;
}

/** Folder picker opened with V: type to filter, ↑/↓ and Enter to move. */
export function MovePicker() {
  const { movePicker } = useWaftmailSelect("movePicker");
  return (
    <AnimatePresence>
      {movePicker && <MovePickerPanel key="move-picker" threadIds={movePicker.threadIds} />}
    </AnimatePresence>
  );
}

function MovePickerPanel({ threadIds }: { threadIds: string[] }) {
  useUiLanguage();
  const { threads, activeDetail, folders, activeFolderId, accounts, settings, closeMovePicker, moveThreads } =
    useWaftmailSelect(
      "threads",
      "activeDetail",
      "folders",
      "activeFolderId",
      "accounts",
      "settings",
      "closeMovePicker",
      "moveThreads"
    );
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [recent] = useState(recentMoveTargets);
  const listId = useId();

  // Hand focus back to where it was (the list or reader) when the picker closes.
  const opener = useRef<HTMLElement | null>(null);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const previous = document.activeElement;
    opener.current = previous instanceof HTMLElement ? previous : null;
    // A closing menu may hand focus back to its trigger after this mounts; take it back.
    const frame = window.requestAnimationFrame(() => input.current?.focus());
    return () => {
      window.cancelAnimationFrame(frame);
      if (opener.current?.isConnected) opener.current.focus({ preventScroll: true });
    };
  }, []);

  const targets = useMemo(() => {
    const known = new Map(threads.map((t) => [t.id, t] as const));
    if (activeDetail && !known.has(activeDetail.summary.id)) {
      known.set(activeDetail.summary.id, activeDetail.summary);
    }
    return threadIds
      .map((id) => known.get(id))
      .filter((t): t is ThreadSummary => t !== undefined);
  }, [threadIds, threads, activeDetail]);

  const options = useMemo(
    () => moveOptions(targets, folders, activeFolderId, accounts, settings.accountOrganization),
    [targets, folders, activeFolderId, accounts, settings.accountOrganization]
  );

  const q = query.trim().toLowerCase();
  const { recentRows, otherRows } = useMemo(() => {
    const scored = options
      .map((option, index) => ({
        option,
        index,
        score: matchScore([option.name, option.mailbox].filter(Boolean).join(" "), q),
        rank: recentRank(option, recent),
      }))
      .filter((row) => row.score > 0);
    if (q) {
      scored.sort((a, b) => b.score - a.score || a.rank - b.rank || a.index - b.index);
      return { recentRows: [], otherRows: scored.map((row) => row.option) };
    }
    const used = scored
      .filter((row) => row.rank !== Infinity)
      .sort((a, b) => a.rank - b.rank)
      .slice(0, RECENT_SHOWN);
    const usedKeys = new Set(used.map((row) => row.option.key));
    return {
      recentRows: used.map((row) => row.option),
      otherRows: scored.filter((row) => !usedKeys.has(row.option.key)).map((row) => row.option),
    };
  }, [options, q, recent]);
  const rows = useMemo(() => [...recentRows, ...otherRows], [recentRows, otherRows]);
  const current = Math.min(active, Math.max(0, rows.length - 1));

  useEffect(() => {
    document.getElementById(`${listId}-${current}`)?.scrollIntoView({ block: "nearest" });
  }, [current, listId]);

  const choose = (option: MoveOption | undefined) => {
    if (!option) return;
    closeMovePicker();
    void moveThreads(threadIds, option.destination);
  };

  const renderRow = (option: MoveOption, index: number) => {
    const Icon =
      option.destination.kind === "inbox"
        ? Inbox
        : option.destination.kind === "archive"
          ? Archive
          : option.destination.kind === "sent" ? Send : Tag;
    return (
      <div
        key={option.key}
        id={`${listId}-${index}`}
        role="option"
        aria-selected={index === current}
        onMouseMove={() => index !== current && setActive(index)}
        onClick={() => choose(option)}
        className={cn(
          "flex items-center gap-2.5 rounded-[10px] px-2.5 py-1.5 text-[13px] text-[var(--waftmail-ink)] cursor-default",
          index === current && "bg-[var(--waftmail-accent-soft)]"
        )}
      >
        <Icon
          className="w-3.5 h-3.5 shrink-0 text-[var(--waftmail-ink-3)]"
          style={option.color ? { color: option.color } : undefined}
        />
        <span className="min-w-0 flex-1">
          <span className="block truncate" title={option.name}>{option.name}</span>
          {option.mailbox && <span className="block truncate text-[10.5px] text-[var(--waftmail-ink-3)]">{option.mailbox}</span>}
        </span>
        {index === current && (
          <kbd className="text-[11px] font-mono text-[var(--waftmail-ink-3)]">↵</kbd>
        )}
      </div>
    );
  };

  const heading = (text: string) => (
    <div className="px-2.5 pt-1.5 pb-1 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--waftmail-ink-3)]">
      {text}
    </div>
  );

  return (
    <motion.div
      data-ignore-keyboard
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={TRANSITION_FAST}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) closeMovePicker();
      }}
      className="fixed inset-0 z-[225] flex items-start justify-center pt-[16vh] bg-black/25 backdrop-blur-xs px-4"
    >
      <motion.div
        role="dialog"
        aria-modal="true"
        aria-label={uiText("移到文件夹")}
        initial={{ opacity: 0, scale: 0.97, y: -8 }}
        animate={{ opacity: 1, scale: 1, y: 0 }}
        exit={{ opacity: 0, scale: 0.97, y: -6 }}
        transition={SPRING_GENTLE}
        className="w-full max-w-[380px] overflow-hidden rounded-2xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] shadow-[var(--waftmail-modal-shadow)]"
      >
        <div className="flex items-center gap-2.5 border-b border-[var(--waftmail-border)] px-3.5 h-11">
          <FolderInput className="w-4 h-4 text-[var(--waftmail-ink-3)] shrink-0" />
          <input
            ref={input}
            autoFocus
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={rows.length ? `${listId}-${current}` : undefined}
            aria-autocomplete="list"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing || e.keyCode === 229) return;
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                if (!rows.length) return;
                const step = e.key === "ArrowDown" ? 1 : -1;
                setActive((current + step + rows.length) % rows.length);
              } else if (e.key === "Enter") {
                e.preventDefault();
                choose(rows[current]);
              }
            }}
            placeholder={uiText("移到文件夹…")}
            className="flex-1 min-w-0 bg-transparent text-[14px] text-[var(--waftmail-ink)] placeholder:text-[var(--waftmail-ink-3)] outline-none"
          />
          {threadIds.length > 1 && (
            <span className="shrink-0 rounded-full bg-[var(--waftmail-accent-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--waftmail-accent-text)] tabular-nums">
              {uiText("{0} 个会话", threadIds.length)}
            </span>
          )}
        </div>

        <div
          id={listId}
          role="listbox"
          aria-label={uiText("文件夹")}
          className="max-h-[320px] overflow-y-auto waftmail-scroll p-1.5"
        >
          {rows.length === 0 ? (
            <div role="status" className="py-6 text-center text-[12.5px] text-[var(--waftmail-ink-3)]">
              {uiText("没有匹配的文件夹")}
            </div>
          ) : (
            <>
              {recentRows.length > 0 && heading(uiText("最近使用"))}
              {recentRows.map((option, index) => renderRow(option, index))}
              {recentRows.length > 0 && otherRows.length > 0 && heading(uiText("全部文件夹"))}
              {otherRows.map((option, index) => renderRow(option, recentRows.length + index))}
            </>
          )}
        </div>

        <div className="h-8 px-3.5 border-t border-[var(--waftmail-border-subtle)] flex items-center justify-end text-[11px] text-[var(--waftmail-ink-3)]">
          {uiText("↑↓ 选择 · ↵ 移动 · ESC 关闭")}
        </div>
      </motion.div>
    </motion.div>
  );
}

