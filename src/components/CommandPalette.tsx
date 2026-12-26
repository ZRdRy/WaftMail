import { uiText, useUiLanguage } from "@/i18n";
import { folderPath } from "@/lib/mailboxOrganization";
import { threadsInSelectionOrder } from "@/lib/threadSelection";
import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Command } from "cmdk";
import {
  Search,
  SquarePen,
  Archive,
  Star,
  Clock,
  Inbox,
  Send,
  Settings,
  Plus,
  RefreshCw,
  Paperclip,
  ListTodo,
  Loader2,
  Compass,
  FolderInput,
  Layers,
  Sliders,
  User,
  Eye,
  PenLine,
  Sparkles,
  Languages,
  Keyboard,
  Info,
  ChevronLeft,
  type LucideIcon,
} from "lucide-react";
import { type SettingsTab, useWaftmailSelect } from "@/store/useWaftmailStore";
import { SPRING_GENTLE, TRANSITION_FAST } from "@/lib/motion";
import { api } from "@/lib/tauri";
import { useFirstRun } from "@/lib/firstRun";
import { requestSnoozeChoices } from "@/lib/snooze";
import { cn } from "@/lib/cn";
import type { SearchResultItem } from "@/types/mail";
import { PressButton } from "@/components/motion/PressButton";
import { PRIMARY_MODIFIER } from "@/components/KeyCap";

type CommandGroupId = "actions" | "goto" | "accounts" | "settings";

interface PaletteCommand {
  id: string;
  group: CommandGroupId;
  label: string;
  /** Other words people type for it: the Chinese wording, English names, pinyin initials. */
  terms: string[];
  icon?: LucideIcon;
  iconClass?: string;
  /** Account colour, shown in place of an icon. */
  dot?: string;
  hint?: string;
  shortcut?: string;
  run: () => void;
}

const ACCENT = "text-[var(--waftmail-accent)]";
const AMBER = "text-[var(--waftmail-amber)]";
const SEPARATORS = /[\s\p{P}\p{S}]+/gu;

/** Lower-cases and drops spaces and punctuation, so "设置：快捷键" and "设置 快捷" line up. */
function normalize(text: string) {
  return text.toLowerCase().replace(SEPARATORS, "");
}

function matchScore(query: string, texts: string[]): number {
  let best = 0;
  for (const text of texts) {
    const whole = normalize(text);
    if (!whole) continue;
    if (whole === query) return 4;
    if (whole.startsWith(query)) best = Math.max(best, 3);
    else if (text.toLowerCase().split(SEPARATORS).some((word) => word && word.startsWith(query))) {
      best = Math.max(best, 2);
    } else if ((query.length >= 3 || /[^\x00-\x7f]/.test(query)) && whole.includes(query)) {
      best = Math.max(best, 1);
    }
  }
  return best;
}

/** Commands that match what was typed, best match first; ties keep their usual order. */
function filterCommands(commands: PaletteCommand[], typed: string): PaletteCommand[] {
  if (!typed.trim()) return commands;
  const query = normalize(typed);
  if (!query) return [];
  return commands
    .map((command, index) => ({ command, index, score: matchScore(query, [command.label, ...command.terms]) }))
    .filter((entry) => entry.score > 0)
    .sort((a, b) => b.score - a.score || a.index - b.index)
    .map((entry) => entry.command);
}

const ITEM_CLASS =
  "flex items-center justify-between gap-3 rounded-xl px-3 py-2 text-[13px] text-[var(--waftmail-ink)] transition-colors aria-selected:bg-[var(--waftmail-wash)] cursor-default";

function CommandRow({ command }: { command: PaletteCommand }) {
  const Icon = command.icon;
  return (
    <Command.Item value={`cmd:${command.id}`} onSelect={command.run} className={ITEM_CLASS}>
      <span className="flex min-w-0 items-center gap-2.5">
        {command.dot ? (
          <span className="mx-1 h-2 w-2 shrink-0 rounded-full" style={{ background: command.dot }} />
        ) : Icon ? (
          <Icon className={cn("h-4 w-4 shrink-0 text-[var(--waftmail-ink-2)]", command.iconClass)} />
        ) : null}
        <span className="truncate">{command.label}</span>
      </span>
      {(command.hint || command.shortcut) && (
        <span className="flex min-w-0 items-center gap-2 text-[11px] text-[var(--waftmail-ink-3)]">
          {command.hint && <span className="truncate">{command.hint}</span>}
          {command.shortcut && <kbd className="font-mono">{command.shortcut}</kbd>}
        </span>
      )}
    </Command.Item>
  );
}

function GroupHeading({ children }: { children: string }) {
  return (
    <span className="px-2 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--waftmail-ink-3)]">
      {children}
    </span>
  );
}

export function CommandPalette() {
  useUiLanguage();
  const {
    commandOpen,
    setCommandOpen,
    accounts,
    folders,
    threads,
    activeAccountId,
    viewMode,
    flowIndex,
    selectedIds,
    selectedThreadId,
    openCompose,
    selectAccount,
    selectFolder,
    selectThread,
    mutateThreads,
    stepFlow,
    setViewMode,
    setSettingsOpen,
    setAddAccountOpen,
    syncNow,
  } = useWaftmailSelect(
    "commandOpen",
    "setCommandOpen",
    "accounts",
    "folders",
    "threads",
    "activeAccountId",
    "viewMode",
    "flowIndex",
    "selectedIds",
    "selectedThreadId",
    "openCompose",
    "selectAccount",
    "selectFolder",
    "selectThread",
    "mutateThreads",
    "stepFlow",
    "setViewMode",
    "setSettingsOpen",
    "setAddAccountOpen",
    "syncNow"
  );

  const [page, setPage] = useState<"root" | "move">("root");
  const [query, setQuery] = useState("");
  // Widened by「在全部账号中搜索」and kept until the palette closes.
  const [allAccounts, setAllAccounts] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [response, setResponse] = useState<{ key: string; results: SearchResultItem[] | null }>();
  // Enter pressed before any result was there: open the first one when it arrives.
  const pendingEnter = useRef<string | null>(null);
  const runningSearch = useRef<Promise<SearchResultItem[]> | null>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const trimmed = query.trim();
  const mailQuery = page === "root" ? trimmed : "";
  const searchAccountId = allAccounts ? null : activeAccountId;
  const searchKey = JSON.stringify([searchAccountId, mailQuery, attempt]);
  const current = response?.key === searchKey ? response : undefined;
  const results = current?.results ?? [];
  const searching = Boolean(mailQuery && !current);
  const failed = current?.results === null;

  const runAndClose = (fn: () => void) => {
    setCommandOpen(false);
    fn();
  };

  const openResult = (item: SearchResultItem) => runAndClose(() => {
    setViewMode("inbox");
    void selectThread(item.threadId, undefined, item);
  });

  useEffect(() => {
    if (!commandOpen) {
      setQuery("");
      setPage("root");
      setAllAccounts(false);
      setResponse(undefined);
      pendingEnter.current = null;
      return;
    }
    if (!mailQuery) return;
    // A slower, older query must never overwrite the results of a newer one.
    let stale = false;
    const timer = window.setTimeout(async () => {
      try {
        // Only the latest input may start a query after the current SQLite read.
        if (runningSearch.current) await runningSearch.current.catch(() => {});
        if (stale) return;
        const search = api.searchMessages({
          query: mailQuery,
          accountId: searchAccountId,
          onlyUnread: false,
          hasAttachment: false,
          limit: 20,
        });
        runningSearch.current = search;
        const res = await search.finally(() => { runningSearch.current = null; });
        if (stale) return;
        setResponse({ key: searchKey, results: res });
        if (pendingEnter.current === searchKey) {
          pendingEnter.current = null;
          if (res[0]) openResult(res[0]);
        }
      } catch {
        if (!stale) setResponse({ key: searchKey, results: null });
      }
    }, 120);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
  }, [commandOpen, mailQuery, searchAccountId, searchKey]);

  // What thread actions apply to: the Flow card, else the checked rows, else the open thread.
  const flowThread = viewMode === "flow" ? (threads[flowIndex] ?? threads[0]) : undefined;
  const targetIds = flowThread
    ? [flowThread.id]
    : selectedIds.length > 0
      ? selectedIds
      : selectedThreadId
        ? [selectedThreadId]
        : [];
  const targetThreads = useMemo(
    () => commandOpen ? threadsInSelectionOrder(threads, targetIds) : [],
    [commandOpen, threads, targetIds],
  );
  const targetsKnown = targetThreads.length > 0 && targetThreads.length === targetIds.length;

  const switchPage = (next: "root" | "move") => {
    setPage(next);
    setQuery("");
    searchInput.current?.focus();
  };

  const buildCommands = (): PaletteCommand[] => {
    const close = (fn: () => void) => () => runAndClose(fn);
    const list: PaletteCommand[] = [
      {
        id: "compose",
        group: "actions",
        label: uiText("撰写新邮件"),
        terms: ["撰写新邮件", "写信", "写新邮件", "compose", "new mail", "new message", "write", "zxxyj", "xxyj"],
        icon: SquarePen,
        iconClass: ACCENT,
        shortcut: "C",
        run: close(() => openCompose()),
      },
    ];
    if (targetIds.length > 0) {
      const starred = targetThreads[0]?.isStarred ?? false;
      list.push(
        {
          id: "archive",
          group: "actions",
          label: uiText("归档当前会话"),
          terms: ["归档当前会话", "归档", "完成", "archive", "done", "gd", "gddqhh"],
          icon: Archive,
          shortcut: "E",
          run: close(() =>
            void (flowThread ? stepFlow("archive") : mutateThreads(targetIds, "archive"))
          ),
        },
        {
          id: "star",
          group: "actions",
          label: starred ? uiText("取消星标") : uiText("星标当前会话"),
          terms: ["星标当前会话", "取消星标", "星标", "star", "unstar", "flag", "xb", "qxxb"],
          icon: Star,
          iconClass: AMBER,
          shortcut: "S",
          run: close(() => void mutateThreads(targetIds, starred ? "unstar" : "star")),
        },
        {
          id: "move",
          group: "actions",
          label: uiText("移动到…"),
          terms: ["移动到", "移到", "移动", "文件夹", "标签", "move", "move to", "folder", "label", "ydd", "yd"],
          icon: FolderInput,
          run: () => switchPage("move"),
        },
        {
          id: "snooze",
          group: "actions",
          label: uiText("稍后处理…"),
          terms: ["稍后处理", "稍后提醒", "稍后", "推迟", "snooze", "remind me", "later", "shcl", "shtx"],
          icon: Clock,
          iconClass: AMBER,
          shortcut: "L",
          // The same snooze times as pressing L, opened once the palette is out of the way.
          run: close(() => {
            const scope = !flowThread && selectedIds.length > 0 ? "selection" : "thread";
            window.setTimeout(() => requestSnoozeChoices(scope), 0);
          }),
        }
      );
    }
    // TODO(全部标为已读): add it here once the store has that action; it is being added separately.
    list.push(
      {
        id: "flow",
        group: "actions",
        label: uiText("进入逐封处理"),
        terms: ["进入逐封处理", "逐封处理", "zfcl", "待处理", "flow", "focus", "triage", "dcl", "jrdclst"],
        icon: ListTodo,
        iconClass: ACCENT,
        run: close(() => setViewMode("flow")),
      },
      {
        id: "sync",
        group: "actions",
        label: uiText("立即同步邮箱"),
        terms: ["立即同步邮箱", "同步", "刷新", "收信", "sync", "refresh", "fetch", "check mail", "tb", "ljtbyx", "sx"],
        icon: RefreshCw,
        run: close(() => void syncNow(activeAccountId)),
      },
      {
        id: "go-inbox",
        group: "goto",
        label: uiText("收件箱"),
        terms: ["收件箱", "inbox", "sjx"],
        icon: Inbox,
        run: close(() => void selectFolder("inbox")),
      },
      {
        id: "go-snoozed",
        group: "goto",
        label: uiText("稍后处理"),
        terms: ["稍后处理", "snoozed", "shcl"],
        icon: Clock,
        run: close(() => void selectFolder("snoozed")),
      },
      {
        id: "go-sent",
        group: "goto",
        label: uiText("已发送"),
        terms: ["已发送", "sent", "yfs"],
        icon: Send,
        run: close(() => void selectFolder("sent")),
      },
      {
        id: "tour",
        group: "goto",
        label: uiText("新手引导"),
        terms: ["新手引导", "引导", "教程", "帮助", "tour", "guide", "onboarding", "getting started", "help", "tutorial", "xsyd"],
        icon: Compass,
        run: close(() => useFirstRun.getState().replayTour()),
      }
    );
    if (activeAccountId !== null) {
      list.push({
        id: "account-all",
        group: "accounts",
        label: uiText("切换到 {0}", uiText("全部邮箱")),
        terms: ["全部邮箱", "统一视图", "切换账号", "all accounts", "all inboxes", "unified", "switch account", "qbyx", "qhzh"],
        icon: Layers,
        iconClass: ACCENT,
        run: close(() => void selectAccount(null)),
      });
    }
    for (const account of accounts) {
      if (account.id === activeAccountId) continue;
      const name = account.displayName || account.email;
      list.push({
        id: `account-${account.id}`,
        group: "accounts",
        label: uiText("切换到 {0}", name),
        terms: [name, account.email, "切换账号", "switch account", "account", "qhzh"],
        dot: account.color,
        hint: name === account.email ? undefined : account.email,
        run: close(() => void selectAccount(account.id)),
      });
    }
    list.push(
      {
        id: "account-add",
        group: "accounts",
        label: uiText("添加新邮箱账号"),
        terms: ["添加新邮箱账号", "添加邮箱", "添加账号", "登录邮箱", "add account", "sign in", "new account", "tjzh", "tjyx", "tjxyxzh"],
        icon: Plus,
        iconClass: ACCENT,
        run: close(() => setAddAccountOpen(true)),
      },
      {
        id: "settings",
        group: "settings",
        label: uiText("打开 waftmail 设置"),
        terms: ["设置", "偏好设置", "settings", "preferences", "options", "sz", "pz"],
        icon: Settings,
        shortcut: PRIMARY_MODIFIER + ",",
        run: close(() => setSettingsOpen(true)),
      }
    );
    const pages: Array<[SettingsTab, string, LucideIcon, string[]]> = [
      ["general", uiText("通用"), Sliders, ["通用", "外观", "主题", "语言", "general", "appearance", "theme", "language", "ty"]],
      ["accounts", uiText("账号"), User, ["账号", "邮箱账号", "accounts", "zh"]],
      ["reading", uiText("阅读"), Eye, ["阅读", "隐私", "远程图片", "追踪", "reading", "privacy", "images", "trackers", "yd"]],
      ["compose", uiText("撰写与签名"), PenLine, ["撰写与签名", "签名", "撤销发送", "compose", "signature", "qm", "zxyqm"]],
      ["ai", uiText("AI 与安全"), Sparkles, ["AI 与安全", "模型", "安全", "钓鱼", "ai", "model", "security", "phishing", "mx", "aiyaq"]],
      ["translation", uiText("翻译"), Languages, ["翻译", "translation", "translate", "fy"]],
      ["shortcuts", uiText("快捷键"), Keyboard, ["快捷键", "键盘", "shortcuts", "keyboard", "hotkeys", "kjj"]],
      ["about", uiText("关于"), Info, ["关于", "版本", "更新", "about", "version", "update", "gy"]],
    ];
    for (const [tab, name, icon, terms] of pages) {
      list.push({
        id: `settings-${tab}`,
        group: "settings",
        label: uiText("设置：{0}", name),
        // Also "设置快捷键", "快捷键设置", "settings shortcuts" and pinyin initials such as "szkjj".
        terms: [
          ...terms,
          `设置${terms[0]}`,
          `${terms[0]}设置`,
          ...terms.filter((term) => /^[a-z ]+$/.test(term)).map((term) => `settings ${term}`),
          `sz${terms[terms.length - 1]}`,
        ],
        icon,
        run: close(() => setSettingsOpen(true, tab)),
      });
    }
    return list;
  };

  const buildMoveTargets = (): PaletteCommand[] => {
    const move = (fn: () => Promise<boolean>) => () => runAndClose(() => void fn());
    const accountIds = new Set(targetThreads.map((t) => t.accountId));
    const list: PaletteCommand[] = [];
    // Leave out places the conversation is already in.
    if (!(targetsKnown && targetThreads.every((t) => t.inInbox))) {
      list.push({
        id: "move-inbox",
        group: "actions",
        label: uiText("收件箱"),
        terms: ["收件箱", "inbox", "sjx"],
        icon: Inbox,
        run: move(() => mutateThreads(targetIds, "moveToInbox")),
      });
    }
    if (!(targetsKnown && targetThreads.every((t) => t.isArchived))) {
      list.push({
        id: "move-archive",
        group: "actions",
        label: uiText("归档邮件"),
        terms: ["归档", "archive", "gd"],
        icon: Archive,
        run: move(() =>
          flowThread ? stepFlow("archive").then(() => true) : mutateThreads(targetIds, "archive")
        ),
      });
    }
    if (targetsKnown && accountIds.size === 1) {
      const [accountId] = accountIds;
      for (const folder of folders) {
        if (folder.accountId !== accountId || folder.role !== "label") continue;
        if (targetThreads.every((t) => t.folderId === folder.id)) continue;
        list.push({
          id: `move-${folder.id}`,
          group: "actions",
          label: folderPath(folder),
          terms: [folder.remoteName],
          icon: FolderInput,
          run: move(() => mutateThreads(targetIds, "move", { targetFolderId: folder.id })),
        });
      }
    }
    return list;
  };

  const commands = commandOpen && page === "root" ? buildCommands() : [];
  const matched = filterCommands(commands, trimmed);
  const moveTargets = commandOpen && page === "move" ? filterCommands(buildMoveTargets(), trimmed) : [];
  const offerAllAccounts =
    page === "root" && Boolean(trimmed) && activeAccountId !== null && !allAccounts &&
    current?.results?.length === 0;

  const groups: Array<[CommandGroupId, string]> = [
    ["actions", uiText("快捷动作")],
    ["goto", uiText("前往")],
    ["accounts", uiText("账号")],
    ["settings", uiText("设置")],
  ];

  return (
    <AnimatePresence>
      {commandOpen && (
        <motion.div
          key="cmd-backdrop"
          data-ignore-keyboard
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={TRANSITION_FAST}
          onClick={() => setCommandOpen(false)}
          className="fixed inset-0 z-[220] flex items-start justify-center pt-[14vh] bg-black/30 backdrop-blur-xs px-4"
        >
          <motion.div
            key="cmd-panel"
            initial={{ opacity: 0, scale: 0.97, y: -8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: -6 }}
            transition={SPRING_GENTLE}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-[580px] overflow-hidden rounded-2xl border border-[var(--waftmail-border)] waftmail-glass shadow-[var(--waftmail-modal-shadow)]"
          >
            <Command
              label={uiText("搜索邮件或执行命令")}
              shouldFilter={false}
              onKeyDown={(event) => {
                if (event.nativeEvent.isComposing || event.keyCode === 229) return;
                if (page !== "root" && event.key === "Backspace" && !query) {
                  event.preventDefault();
                  switchPage("root");
                  return;
                }
                if (event.key === "Enter" && searching && matched.length === 0) {
                  event.preventDefault();
                  pendingEnter.current = searchKey;
                }
              }}
              className="flex flex-col"
            >
              <div className="flex items-center gap-2.5 border-b border-[var(--waftmail-border)] px-4 h-12">
                {page === "move" ? (
                  <button
                    type="button"
                    onClick={() => switchPage("root")}
                    className="flex shrink-0 items-center gap-0.5 rounded-md bg-[var(--waftmail-wash)] py-0.5 pl-1 pr-2 text-[12px] font-medium text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)] cursor-default"
                  >
                    <ChevronLeft className="w-3.5 h-3.5" />
                    {uiText("移动到…")}
                  </button>
                ) : (
                  <Search className="w-4 h-4 text-[var(--waftmail-ink-3)] shrink-0" />
                )}
                <Command.Input
                  autoFocus
                  ref={searchInput}
                  value={query}
                  onValueChange={(value) => {
                    if (value.trim() !== trimmed) setResponse(undefined);
                    setQuery(value);
                  }}
                  placeholder={
                    page === "move"
                      ? uiText("移动到哪个文件夹？")
                      : uiText("搜索邮件全文（支持中/英文）或执行快捷命令…")
                  }
                  className="flex-1 bg-transparent text-[14px] text-[var(--waftmail-ink)] placeholder:text-[var(--waftmail-ink-3)] outline-none"
                />
                {searching && (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--waftmail-ink-3)]" />
                )}
              </div>

              {failed && (
                <div className="mx-2 mt-2 flex items-center justify-between gap-3 rounded-xl bg-[var(--waftmail-wash)] px-3 py-2">
                  <span role="alert" className="text-[13px] text-[var(--waftmail-ink-2)]">
                    {uiText("邮件搜索失败")}
                  </span>
                  <PressButton
                    variant="subtle"
                    aria-label={uiText("重试搜索")}
                    onKeyDown={(event) => { if (event.key === "Enter") event.stopPropagation(); }}
                    onClick={() => {
                      setAttempt((n) => n + 1);
                      searchInput.current?.focus();
                    }}
                  >
                    {uiText("重试")}
                  </PressButton>
                </div>
              )}

              <Command.List aria-busy={searching} className="max-h-[400px] overflow-y-auto waftmail-scroll p-2 space-y-2">
                {page === "move" ? (
                  moveTargets.length > 0 ? (
                    <Command.Group>
                      {moveTargets.map((target) => (
                        <CommandRow key={target.id} command={target} />
                      ))}
                    </Command.Group>
                  ) : (
                    <div role="status" className="py-8 text-center text-[13px] text-[var(--waftmail-ink-3)]">
                      {uiText("没有匹配的文件夹")}
                    </div>
                  )
                ) : trimmed ? (
                  <>
                    {/* Commands that match come first, so Enter runs the best one. */}
                    {matched.length > 0 && (
                      <Command.Group heading={<GroupHeading>{uiText("命令")}</GroupHeading>}>
                        {matched.map((command) => (
                          <CommandRow key={command.id} command={command} />
                        ))}
                      </Command.Group>
                    )}

                    {results.length > 0 && (
                      <Command.Group
                        heading={
                          <GroupHeading>
                            {allAccounts
                              ? uiText("全部账号中的邮件 ({0})", results.length)
                              : uiText("邮件全文检索 ({0})", results.length)}
                          </GroupHeading>
                        }
                      >
                        {results.map((item) => (
                          <Command.Item
                            key={item.messageId}
                            value={`mail:${item.messageId}`}
                            onSelect={() => openResult(item)}
                            className="flex items-start gap-2.5 rounded-xl px-3 py-2 text-left transition-colors aria-selected:bg-[var(--waftmail-accent-soft)] cursor-default"
                          >
                            <span
                              className="mt-1.5 w-2 h-2 rounded-full shrink-0"
                              style={{ background: item.accountColor }}
                            />
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center justify-between gap-2">
                                <span className="text-[13px] font-medium text-[var(--waftmail-ink)] truncate">
                                  {item.subject}
                                </span>
                                <span className="text-[11px] text-[var(--waftmail-ink-3)] shrink-0 flex items-center gap-1">
                                  {item.hasAttachments && (
                                    <Paperclip className="w-3 h-3" />
                                  )}
                                  {item.fromName}
                                </span>
                              </div>
                              <div className="text-[12px] text-[var(--waftmail-ink-2)] truncate mt-0.5 [&_mark]:bg-[var(--waftmail-accent-soft)] [&_mark]:text-[var(--waftmail-accent-text)] [&_mark]:rounded [&_mark]:px-0.5">
                                {item.highlightedSnippet
                                  .split(/(\u0001[^\u0002]*\u0002)/g)
                                  .map((part, i) =>
                                    part.startsWith("\u0001") &&
                                    part.endsWith("\u0002") ? (
                                      <mark key={i}>{part.slice(1, -1)}</mark>
                                    ) : (
                                      part
                                    )
                                  )}
                              </div>
                            </div>
                          </Command.Item>
                        ))}
                      </Command.Group>
                    )}

                    {current?.results?.length === 0 && (
                      <div
                        role="status"
                        className={cn(
                          "text-center text-[13px] text-[var(--waftmail-ink-3)]",
                          matched.length > 0 || offerAllAccounts ? "py-2" : "py-8"
                        )}
                      >
                        {uiText("未找到匹配 “{0}” 的邮件", query)}
                      </div>
                    )}

                    {offerAllAccounts && (
                      <Command.Item
                        value="search-all-accounts"
                        onSelect={() => {
                          setAllAccounts(true);
                          searchInput.current?.focus();
                        }}
                        className={ITEM_CLASS}
                      >
                        <span className="flex min-w-0 items-center gap-2.5">
                          <Layers className={cn("h-4 w-4 shrink-0", ACCENT)} />
                          <span className="truncate">{uiText("在全部账号中搜索 “{0}”", trimmed)}</span>
                        </span>
                        <kbd className="font-mono text-[11px] text-[var(--waftmail-ink-3)]">↵</kbd>
                      </Command.Item>
                    )}
                  </>
                ) : (
                  groups.map(([group, heading]) => {
                    const items = commands.filter((command) => command.group === group);
                    if (items.length === 0) return null;
                    return (
                      <Command.Group key={group} heading={<GroupHeading>{heading}</GroupHeading>}>
                        {items.map((command) => (
                          <CommandRow key={command.id} command={command} />
                        ))}
                      </Command.Group>
                    );
                  })
                )}
              </Command.List>

              <div className="h-8 px-4 border-t border-[var(--waftmail-border-subtle)] flex items-center justify-between text-[11px] text-[var(--waftmail-ink-3)]">
                <span>{uiText("SQLite FTS5 毫秒级本地全文检索")}</span>
                <span>{uiText("↑↓ 选择 · ↵ 打开 · ESC 关闭")}</span>
              </div>
            </Command>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
