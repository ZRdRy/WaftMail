import { editAsNewFields, latestReplyMessage, replyFields, signatureHtml, type ComposeAction } from "@/lib/reply";
import { readMessageBody, trimMessageBodyCache, warmMessageBody } from "@/lib/messageBody";
import { senderChecks } from "@/lib/senderChecks";
import { clearSanitizeCache } from "@/lib/emailSanitizer";
import { clearDarkHtmlCache } from "@/lib/darkFormatter";
import { confirmMailAction } from "@/lib/mailConfirmation";
import { threadsInListOrder } from "@/lib/threadSelection";
import { destinationName, inSent, rememberMoveTarget, restoreTitle, type MoveDestination, type RestoreReport } from "@/lib/moveTargets";
import { jsonEqual } from "@/lib/jsonEqual";
import { perfMark } from "@/lib/perf";
import { effectiveTriageFilter } from "@/lib/triage";
import { holdRestoredPlaces, type ReleasedView } from "@/lib/releasedView";
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { toast } from "sonner";
import { api } from "@/lib/tauri";
import { composeWindowTitle, type ComposeFinished } from "@/lib/composeWindow";
import { discardsDrafts } from "@/lib/draftDiscard";
import { uiDiagnostic, applyUiLanguage, getUiLanguage, uiText } from "@/i18n";
import type {
  Account,
  AiConfig,
  DecisionConfig,
  AppSettings,
  ComposeDraft,
  DiscardedDrafts,
  FocusArea,
  Folder,
  MailTodo,
  MessageDetail,
  ProviderPreset,
  SearchResultItem,
  SyncDataChange,
  SyncStatusPayload,
  ThreadAction,
  ThreadCursor,
  ThreadDetail,
  ThreadSummary,
  ThreadTriageChange,
  TranslationConfig,
} from "@/types/mail";

export type SettingsTab =
  | "general"
  | "accounts"
  | "reading"
  | "compose"
  | "contacts"
  | "ai"
  | "aiReply"
  | "aiTodos"
  | "translation"
  | "shortcuts"
  | "about"
  | "privacy";

type SettingsChange = Partial<AppSettings> | ((saved: AppSettings) => Partial<AppSettings>);
type ViewMode = "inbox" | "flow" | "todos";
type TodoSelection = { id: MailTodo["id"]; messageId: string };

interface WaftmailState {
  presets: ProviderPreset[];
  accounts: Account[];
  /** The account list has been read from disk at least once. */
  accountsReady: boolean;
  /** The account whose browser sign-in is under way, if any. */
  reauthorizingId: string | null;
  folders: Folder[];
  threads: ThreadSummary[];
  listStatus: "loading" | "ready" | "error";
  listLimit: number;
  hasMoreThreads: boolean;
  loadMoreThreads: () => Promise<void>;
  selectedThreadId: string | null;
  todoSelection: TodoSelection | null;
  searchMessageId?: string;
  activeDetail: ThreadDetail | null;
  selectedIds: string[];
  /** Moving end of a Shift range; the list scrolls to keep it in view. */
  selectionCursor: string | null;
  /** Conversations the folder picker (V) is open for. */
  movePicker: { threadIds: string[] } | null;

  // Navigation & layout
  viewMode: ViewMode;
  activeAccountId: string | null; // null = unified inbox across all accounts
  activeFolderRole: string;
  activeFolderId: string | null;
  onlyUnread: boolean;
  hasAttachment: boolean;
  sidebarCollapsed: boolean;
  listWidth: number;
  viewportWidth: number;

  // Flow queue state
  flowIndex: number;
  flowHandledToday: number;
  flowActionPending: boolean;

  // Modals & focus stack
  focusStack: FocusArea[];
  commandOpen: boolean;
  settingsOpen: boolean;
  settingsTab: SettingsTab;
  addAccountOpen: boolean;

  // Settings & sync
  settings: AppSettings;
  resolvedTheme: "light" | "dark";
  aiConfig: AiConfig | null;
  /** The optional decision model's settings; null until loaded. */
  decisionConfig: DecisionConfig | null;
  /** "reply" or a category id: narrows the inbox to what the decision model concluded. */
  triageFilter: string | null;
  translationConfig: TranslationConfig | null;
  syncStatus: Record<string, SyncStatusPayload>;
  openReply: (source: MessageDetail | string, mode: ComposeAction) => Promise<void>;

  // Actions
  bootstrap: () => Promise<void>;
  refreshAll: (changes?: SyncDataChange[]) => Promise<void>;
  refreshThreads: (changes?: SyncDataChange[]) => Promise<void>;
  selectThread: (threadId: string | null, todo?: TodoSelection, hit?: SearchResultItem) => Promise<void>;
  selectFolder: (role: string, folderId?: string | null) => Promise<void>;
  selectAccount: (accountId: string | null) => Promise<void>;
  setViewMode: (mode: ViewMode) => void;
  toggleFilterUnread: () => Promise<void>;
  toggleFilterAttachment: () => Promise<void>;
  setTriageFilter: (filter: string | null) => Promise<void>;
  /** Files conversations the way the user says: a category, or (not) needing a reply. */
  fileThreads: (threadIds: string[], change: Omit<ThreadTriageChange, "threadIds">) => Promise<void>;
  setDecisionConfig: (cfg: DecisionConfig) => void;
  toggleSidebar: () => void;
  setListWidth: (w: number) => void;
  setViewportWidth: (w: number) => void;
  toggleSelection: (threadId: string) => void;
  /** Shift-click: select from the anchor to this thread. */
  selectRange: (threadId: string) => void;
  /** Shift+↑/↓: grow or shrink the range by one thread. */
  extendSelection: (step: 1 | -1) => void;
  clearSelection: () => void;
  selectAllVisible: () => void;
  openMovePicker: (threadIds: string[]) => void;
  closeMovePicker: () => void;

  // Mutations
  mutateThreads: (
    threadIds: string[],
    action: ThreadAction,
    opts?: { targetFolderId?: string; snoozeUntil?: number; silent?: boolean; moveTokens?: string[] }
  ) => Promise<boolean>;
  /** Removes one draft and leaves the rest of its conversation alone. Offers an undo. */
  discardDraft: (messageId: string) => Promise<boolean>;
  /** Move with one undo that returns every conversation to where it was. */
  moveThreads: (threadIds: string[], destination: MoveDestination) => Promise<boolean>;
  /** Mark everything unread in the current folder view read, loaded or not. */
  markFolderRead: () => Promise<void>;
  syncNow: (accountId?: string | null) => Promise<void>;
  /** Signs an OAuth account in again in the browser; resolves whether it worked. */
  reauthorizeAccount: (account: Account) => Promise<boolean>;

  // Focus & modals
  pushFocus: (area: FocusArea) => void;
  popFocus: () => void;
  setCommandOpen: (open: boolean) => void;
  setSettingsOpen: (open: boolean, tab?: SettingsTab) => void;
  setAiConfig: (cfg: AiConfig) => void;
  setTranslationConfig: (cfg: TranslationConfig) => void;
  setAddAccountOpen: (open: boolean) => void;
  /** Opens a window to write a message, or brings forward the one already editing this draft. */
  openCompose: (partial?: Partial<ComposeDraft>) => void;
  /** Main window: the follow-up after a compose window queued or saved its message. */
  finishCompose: (result: ComposeFinished) => Promise<void>;
  /** Compose window: loads just what writing a message needs. */
  loadComposeContext: () => Promise<void>;

  // Settings
  updateSettings: (change: SettingsChange) => Promise<void>;
  setSyncStatus: (payload: SyncStatusPayload) => void;
  stepFlow: (action: "archive" | "snooze", snoozeUntil?: number) => Promise<void>;
}

// The saved theme lives in the database, which answers a moment after first paint. Remember
// the last choice locally so the window opens in the right theme instead of flashing light.
const THEME_KEY = "waftmail.theme";

function readCachedTheme(): AppSettings["theme"] {
  try {
    const value = window.localStorage.getItem(THEME_KEY);
    if (value === "light" || value === "dark" || value === "system")
      return value;
  } catch {
    // Fall through to the system preference.
  }
  return "system";
}

function cacheTheme(theme: AppSettings["theme"]) {
  try {
    window.localStorage.setItem(THEME_KEY, theme);
  } catch {
    // Best-effort only.
  }
}

const DEFAULT_SETTINGS: AppSettings = {
  language: getUiLanguage(),
  theme: typeof window !== "undefined" ? readCachedTheme() : "system",
  listDensity: "card",
  shortcutPreset: "modern",
  // Keep automatic image requests off until the saved preference is loaded.
  blockRemoteImages: true,
  blockTrackers: true,
  darkenMessages: true,
  sendDelaySeconds: 0,
  markReadOnOpen: true,
  archiveAfterReply: false,
  confirmBeforeTrash: false,
  textZoom: 1.0,
  syncWindowDays: null,
  autoExtractTodos: false,
  todoScanHours: 48,
  todoRules: "",
  newMailNotifications: true,
  signInNotch: true,
  // As on the Rust side: off on Linux, where not every desktop shows tray icons.
  closeToTray: typeof navigator === "undefined" || !/^Linux/i.test(navigator.platform),
  launchAtLogin: false,
  startMinimized: false,
  menuBarMode: false,
};

function resolveThemeMode(theme: AppSettings["theme"]): "light" | "dark" {
  if (theme === "dark") return "dark";
  if (theme === "light") return "light";
  if (typeof window !== "undefined") {
    return window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "dark"
      : "light";
  }
  return "light";
}

function applyThemeClass(theme: AppSettings["theme"]): "light" | "dark" {
  const mode = resolveThemeMode(theme);
  if (typeof document !== "undefined") {
    document.documentElement.classList.toggle("dark", mode === "dark");
  }
  return mode;
}

let settingsLoad: Promise<void> | undefined;
let settingsWrites = Promise.resolve();
const syncRequests = new Set<string | null>();

function showSettings(settings: AppSettings) {
  const resolvedTheme = applyThemeClass(settings.theme);
  cacheTheme(settings.theme);
  const language = applyUiLanguage(settings.language);
  useWaftmailStore.setState({
    settings: {
      ...settings,
      language,
      launchAtLogin: Boolean(settings.launchAtLogin),
      startMinimized: Boolean(settings.startMinimized),
    },
    resolvedTheme,
  });
}

async function adoptSettings(settings: AppSettings) {
  if (settings.language) {
    showSettings(settings);
    return;
  }
  // First run: keep the language the window opened in (the system one) and save it, so a
  // later change of system language does not switch the app under the user.
  const adopted = { ...settings, language: getUiLanguage() };
  showSettings(adopted);
  await api.saveSettings(adopted).catch(() => {
    // Not saved: the next launch adopts the system language again.
  });
}

export function loadSettings() {
  settingsLoad ??= api.getSettings().then(adoptSettings).catch((error) => {
    settingsLoad = undefined;
    throw error;
  });
  return settingsLoad;
}

export function refreshSyncedAccountSettings() {
  settingsWrites = settingsWrites.then(async () => {
    await loadSettings();
    const fresh = await api.getSettings();
    showSettings({ ...useWaftmailStore.getState().settings, accountOrganization: fresh.accountOrganization });
  }).catch(() => {});
  return settingsWrites;
}

if (typeof window !== "undefined") {
  applyThemeClass(DEFAULT_SETTINGS.theme);
  window
    .matchMedia("(prefers-color-scheme: dark)")
    .addEventListener("change", () => {
      const state = useWaftmailStore.getState();
      if (state.settings.theme === "system") {
        const resolved = applyThemeClass("system");
        useWaftmailStore.setState({ resolvedTheme: resolved });
      }
    });
}

let composeIntent = 0;

const ACTION_LABELS: Record<ThreadAction, string> = {
  archive: "已归档",
  unarchive: "操作已完成",
  moveToInbox: "已移回收件箱",
  trash: "已移至废纸篓",
  restore: "操作已完成",
  spam: "已标记为垃圾邮件",
  notSpam: "已移出垃圾邮件",
  read: "已标记为已读",
  unread: "已标记为未读",
  star: "已添加星标",
  unstar: "已取消星标",
  snooze: "已设稍后提醒",
  unsnooze: "已取消稍后提醒",
  move: "已移动会话",
};

const UNDO_ACTION: Partial<Record<ThreadAction, ThreadAction>> = {
  archive: "unarchive",
  // Back to the folder it was in, which is not always the Inbox.
  trash: "restore",
  read: "unread",
  unread: "read",
  star: "unstar",
  unstar: "star",
  snooze: "unsnooze",
};

export const SIDEBAR_WIDTH = 220;
export const MIN_LIST_WIDTH = 304;
export const MIN_DETAIL_WIDTH = 440;
// Switching earlier keeps the reader clear while the sidebar expands.
export const NARROW_BREAKPOINT = SIDEBAR_WIDTH + MIN_LIST_WIDTH + MIN_DETAIL_WIDTH;
export const DEFAULT_LIST_WIDTH = 368;

const THREAD_PAGE_SIZE = 150;
let listVersion = 0;
let listScopeVersion = 0;
let loadedListScope = -1;
let listRead: Promise<ThreadSummary[]> | undefined;
let pageCursor: ThreadCursor | undefined;
let detailVersion = 0;
let accountsVersion = 0;
let foldersVersion = 0;
let lastRefreshStartedAt = 0;

/** When the last full refresh began; lets event-driven refreshes skip work already done. */
export function getLastRefreshStartedAt(): number {
  return lastRefreshStartedAt;
}

// ---- Layout memory (survives restarts; purely local UI state) ----
const LAYOUT_KEY = "waftmail.layout.v1";

function readLayout(): { listWidth?: number; sidebarCollapsed?: boolean } {
  try {
    const raw = window.localStorage.getItem(LAYOUT_KEY);
    return raw ? (JSON.parse(raw) as ReturnType<typeof readLayout>) : {};
  } catch {
    return {};
  }
}

function writeLayout(patch: ReturnType<typeof readLayout>) {
  try {
    window.localStorage.setItem(
      LAYOUT_KEY,
      JSON.stringify({ ...readLayout(), ...patch })
    );
  } catch {
    // Storage can be unavailable; layout memory is best-effort.
  }
}

const savedLayout = typeof window !== "undefined" ? readLayout() : {};

// ---- Structural sharing ----
// Every refresh returns freshly deserialized objects. Reusing the previous object when
// nothing changed keeps memoized rows and the sanitized mail body from re-rendering.
// `jsonEqual` gives the answer of comparing the two JSON texts without writing them out.
function sameJson(a: unknown, b: unknown): boolean {
  return a === b || jsonEqual(a, b);
}

function shareList<T extends { id: string }>(prev: T[], next: T[]): T[] {
  if (prev.length === 0) return next;
  if (prev.length === next.length && prev.every((row, i) => row.id === next[i].id)) {
    let changed = false;
    const rows = next.map((row, i) => {
      if (sameJson(prev[i], row)) return prev[i];
      changed = true;
      return row;
    });
    return changed ? rows : prev;
  }
  const byId = new Map(prev.map((item) => [item.id, item]));
  let identical = prev.length === next.length;
  const out = next.map((item, i) => {
    const old = byId.get(item.id);
    const kept = old && sameJson(old, item) ? old : item;
    if (kept !== prev[i]) identical = false;
    return kept;
  });
  return identical ? prev : out;
}

function shareDetail(
  prev: ThreadDetail | null,
  next: ThreadDetail | null
): ThreadDetail | null {
  if (!prev || !next || prev.summary.id !== next.summary.id) return next;
  const messages = shareList(prev.messages, next.messages);
  const summary = sameJson(prev.summary, next.summary)
    ? prev.summary
    : next.summary;
  return messages === prev.messages && summary === prev.summary
    ? prev
    : { messages, summary };
}

// ---- Recently opened threads ----
// Shown instantly when a thread is reopened, then replaced by the fresh copy from disk.
const DETAIL_CACHE_MAX = 12;
const DETAIL_MESSAGE_BUDGET = 500;
const detailCache = new Map<string, ThreadDetail>();
let cacheGeneration = 0;

function detailKey(id: string, spam: boolean) {
  return `${spam ? "spam" : "regular"}:${id}`;
}

function cacheDetail(detail: ThreadDetail | null | undefined) {
  if (!detail) return;
  const key = detailKey(detail.summary.id, detail.summary.isSpam);
  detailCache.delete(key);
  if (detail.messages.length > DETAIL_MESSAGE_BUDGET) return;
  detailCache.set(key, detail);
  const latest = detail.messages[detail.messages.length - 1];
  if (latest) warmMessageBody(latest);
  let messages = 0;
  for (const cached of detailCache.values()) messages += cached.messages.length;
  while (detailCache.size > DETAIL_CACHE_MAX || messages > DETAIL_MESSAGE_BUDGET) {
    const oldest = detailCache.keys().next().value;
    if (oldest === undefined) break;
    messages -= detailCache.get(oldest)!.messages.length;
    detailCache.delete(oldest);
  }
}

/**
 * Releases cached historical thread details, bodies, and sanitized HTML when the window is
 * hidden, while keeping the currently open thread intact so reopening never flickers.
 */
export function trimInactiveCaches(): void {
  cacheGeneration++;
  window.clearTimeout(prefetchTimer);
  const { selectedThreadId, activeDetail } = useWaftmailStore.getState();
  for (const [key, detail] of detailCache) {
    if (detail.summary.id !== selectedThreadId) {
      detailCache.delete(key);
    }
  }
  const keepIds = new Set(activeDetail?.messages.map((message) => message.id) ?? []);
  trimMessageBodyCache(keepIds);
  clearSanitizeCache();
  clearDarkHtmlCache();
}

/** What the window is showing, for the page that will replace this one (see `releasedView`). */
export function captureView(
  page: Pick<ReleasedView, "showCompletedTodos" | "listScrollTop" | "readerScrollTop" | "translationTarget">
): ReleasedView {
  const s = useWaftmailStore.getState();
  return {
    version: 1,
    viewMode: s.viewMode,
    activeAccountId: s.activeAccountId,
    activeFolderRole: s.activeFolderRole,
    activeFolderId: s.activeFolderId,
    onlyUnread: s.onlyUnread,
    hasAttachment: s.hasAttachment,
    triageFilter: s.triageFilter,
    listLimit: s.listLimit,
    selectedThreadId: s.selectedThreadId,
    todoSelection: s.todoSelection,
    ...(s.searchMessageId && s.activeDetail?.messages.some((m) => m.id === s.searchMessageId)
      ? { searchMessageId: s.searchMessageId } : {}),
    detachedSelection: s.selectedThreadId !== null && detachedSelection?.id === s.selectedThreadId,
    flowIndex: s.flowIndex,
    flowHandledToday: s.flowHandledToday,
    ...page,
  };
}

/** Starts this page from the view its predecessor handed over. Call before `bootstrap`. */
export function restoreView(view: ReleasedView): void {
  detachedSelection =
    view.detachedSelection && view.selectedThreadId ? { id: view.selectedThreadId } : null;
  holdRestoredPlaces(view);
  useWaftmailStore.setState({
    viewMode: view.viewMode,
    focusStack: view.viewMode === "flow" ? ["flow"] : ["list"],
    activeAccountId: view.activeAccountId,
    activeFolderRole: view.activeFolderRole,
    activeFolderId: view.activeFolderId,
    onlyUnread: view.onlyUnread,
    hasAttachment: view.hasAttachment,
    triageFilter: view.triageFilter,
    listLimit: Math.max(THREAD_PAGE_SIZE, view.listLimit),
    selectedThreadId: view.selectedThreadId,
    todoSelection: view.todoSelection,
    searchMessageId: view.searchMessageId,
    flowIndex: view.flowIndex,
    flowHandledToday: view.flowHandledToday,
  });
}

let prefetchTimer: number | undefined;

/** Warm the neighbours of the open thread so ↑/↓ navigation opens without a round trip. */
function prefetchNeighbours(threads: ThreadSummary[], threadId: string, spam: boolean) {
  window.clearTimeout(prefetchTimer);
  const generation = cacheGeneration;
  prefetchTimer = window.setTimeout(() => {
    const idx = threads.findIndex((t) => t.id === threadId);
    if (idx < 0) return;
    for (const neighbour of [threads[idx + 1], threads[idx - 1]]) {
      if (!neighbour || neighbour.messageCount > DETAIL_MESSAGE_BUDGET ||
        detailCache.has(detailKey(neighbour.id, spam))) continue;
      void api
        .getThreadDetail(neighbour.id, spam)
        .then((detail) => {
          if (generation === cacheGeneration) cacheDetail(detail);
        })
        .catch(() => {});
    }
  }, 160);
}

// Keep search results open across refreshes. An unread letter that just became read
// stays open only in the list scope where the user selected it.
let detachedSelection: { id: string; scope?: number } | null = null;

function threadListQuery(state: WaftmailState) {
  return {
    accountId: state.activeAccountId,
    folderRole: state.activeFolderRole,
    folderId: state.activeFolderId,
    onlyUnread: state.onlyUnread,
    hasAttachment: state.hasAttachment,
    triage: effectiveTriageFilter(state.decisionConfig, state.activeFolderRole, state.triageFilter),
  };
}

function cursorFor(thread: ThreadSummary | undefined): ThreadCursor | undefined {
  return thread && { id: thread.id, lastDate: thread.lastDate };
}

function hasChangedThreads(change: SyncDataChange) {
  return change.threadIds === null || change.threadIds.length > 0;
}

function changedThread(changes: SyncDataChange[], id: string, accountId?: string | null) {
  return changes.some((change) =>
    change.threadIds === null
      ? !accountId || change.accountId === accountId
      : change.threadIds.includes(id)
  );
}

async function refreshAccounts() {
  const version = ++accountsVersion;
  const accounts = await api.listAccounts();
  if (version !== accountsVersion) return;
  const previous = useWaftmailStore.getState().accounts;
  useWaftmailStore.setState((s) => ({ accounts: shareList(s.accounts, accounts), accountsReady: true }));
  const gone = previous.filter((old) => !accounts.some((account) => account.id === old.id));
  if (gone.length) forgetAccounts(gone, accounts);
  // A view restored after the page was released may name a mailbox removed meanwhile.
  const state = useWaftmailStore.getState();
  if (state.activeAccountId !== null && !accounts.some((account) => account.id === state.activeAccountId)) {
    void state.selectAccount(null).catch(() => {});
  }
}

/**
 * Takes what the window still shows of removed accounts off the screen at once: their
 * threads, the open letter, cached letters, sync messages and an account-only view.
 */
function forgetAccounts(gone: Account[], remaining: Account[]) {
  const ids = new Set(gone.map((account) => account.id));
  for (const [key, checks] of senderChecks) {
    if (ids.has(checks.accountId)) senderChecks.delete(key);
  }
  for (const [key, detail] of detailCache) {
    if (ids.has(detail.summary.accountId)) detailCache.delete(key);
  }
  const state = useWaftmailStore.getState();
  const selected = state.selectedThreadId;
  const selectedGone =
    selected !== null &&
    ((state.activeDetail?.summary.id === selected && ids.has(state.activeDetail.summary.accountId)) ||
      state.threads.some((thread) => thread.id === selected && ids.has(thread.accountId)));
  if (selectedGone) {
    detailVersion += 1;
    detachedSelection = null;
  }
  const threads = state.threads.filter((thread) => !ids.has(thread.accountId));
  useWaftmailStore.setState({
    syncStatus: Object.fromEntries(
      Object.entries(state.syncStatus).filter(([accountId]) => !ids.has(accountId))
    ),
    threads: threads.length === state.threads.length ? state.threads : threads,
    selectedIds: state.selectedIds.filter((id) => threads.some((thread) => thread.id === id)),
    flowIndex: Math.min(state.flowIndex, Math.max(0, threads.length - 1)),
    ...(selectedGone ? { selectedThreadId: null, todoSelection: null, activeDetail: null } : {}),
  });
  if (state.activeAccountId !== null && ids.has(state.activeAccountId)) {
    void state.selectAccount(null).catch(() => {});
  }
  // The samples leave as soon as the first real mailbox arrives.
  if (gone.some((a) => a.provider === "demo") && remaining.some((a) => a.provider !== "demo")) {
    toast.success(uiText("示例邮件已移除"));
  }
}

async function refreshFolders(accountId: string | null) {
  const version = ++foldersVersion;
  const folders = await api.listFolders(accountId);
  if (version === foldersVersion && accountId === useWaftmailStore.getState().activeAccountId) {
    useWaftmailStore.setState((s) => ({ folders: shareList(s.folders, folders) }));
    const { activeFolderId, selectFolder } = useWaftmailStore.getState();
    if (activeFolderId && !folders.some((folder) => folder.id === activeFolderId && !folder.isHidden)) {
      await selectFolder("inbox");
    }
  }
}

async function refreshOpenThread(id: string, spam: boolean) {
  const request = ++detailVersion;
  const generation = cacheGeneration;
  const detail = await api.getThreadDetail(id, spam);
  const state = useWaftmailStore.getState();
  if (request !== detailVersion || id !== state.selectedThreadId) return;
  if (!detail) {
    detailCache.delete(detailKey(id, spam));
    if (state.viewMode === "todos" || id === detachedSelection?.id) {
      // The detached thread is gone for good; fall back to the list.
      detachedSelection = null;
      useWaftmailStore.setState({ selectedThreadId: null, todoSelection: null, activeDetail: null });
      return;
    }
  }
  const shared = shareDetail(state.activeDetail, detail);
  cacheDetail(shared);
  if (shared !== state.activeDetail) useWaftmailStore.setState({ activeDetail: shared });
  if (generation === cacheGeneration) prefetchNeighbours(state.threads, id, spam);
}

const REMOVING_ACTIONS: ThreadAction[] = [
  "archive",
  "trash",
  "restore",
  "spam",
  "notSpam",
  "snooze",
  "move",
];

/** Folders where the action leaves the thread in place, so it must not vanish optimistically. */
const ACTION_HOME_ROLE: Partial<Record<ThreadAction, string>> = {
  archive: "archive",
  trash: "trash",
  spam: "spam",
  snooze: "snoozed",
};

function optimisticPatch(
  action: ThreadAction
): Partial<ThreadSummary> | null {
  switch (action) {
    case "read":
      return { isUnread: false };
    case "unread":
      return { isUnread: true };
    case "star":
      return { isStarred: true };
    case "unstar":
      return { isStarred: false };
    default:
      return null;
  }
}

// Where Shift ranges start (the last thread picked by hand) and the selection that existed
// before the current range, so a range can shrink again without dropping earlier picks.
let selectionAnchor: string | null = null;
let rangeBase: string[] = [];

function resetRange() {
  selectionAnchor = null;
  rangeBase = [];
}

/** Brings back what `discardDrafts` removed. */
async function undoDiscard(done: DiscardedDrafts) {
  try {
    for (const request of done.requests) await api.saveDraft(request, false);
    if (done.trashedMessages.length) await api.restoreMessages(done.trashedMessages);
    if (done.trashedThreads.length) {
      await api.mutateThreads({ threadIds: done.trashedThreads, action: "restore" });
    }
  } catch (error) {
    toast.error(uiText("操作未完成：{0}", String(error)));
  }
  detailCache.clear();
  const state = useWaftmailStore.getState();
  await state.refreshAll().catch(() => {});
  if (state.selectedThreadId) {
    await refreshOpenThread(state.selectedThreadId, state.activeFolderRole === "spam").catch(() => {});
  }
}

function discardedToast(done: DiscardedDrafts) {
  const anything = done.requests.length + done.trashedMessages.length + done.trashedThreads.length > 0;
  if (!anything) return;
  // A discarded draft written here is gone for good once the notice leaves, so it stays
  // twice as long as the others.
  toast.success(uiText("已舍弃草稿"), {
    duration: 8000,
    action: { label: uiText("撤销"), onClick: () => void undoDiscard(done) },
  });
}

type ReturnStep = { action: ThreadAction; targetFolderId?: string; snoozeUntil?: number };

/** The actions that put a moved conversation back where it was. */
function returnTrip(t: ThreadSummary): ReturnStep[] {
  if (t.isTrash) return [{ action: "trash" }];
  if (t.isSpam) return [{ action: "spam" }];
  if (t.snoozeUntil) return [{ action: "unarchive" }, { action: "snooze", snoozeUntil: t.snoozeUntil }];
  if (t.inInbox) return [{ action: "unarchive" }];
  if (t.isArchived || !t.folderId) return [{ action: "archive" }];
  return [{ action: "move", targetFolderId: t.folderId }];
}

async function cancelMoves(tokens: string[]) {
  try {
    if (!(await api.undoMoves(tokens))) {
      toast.error(uiText("邮件位置已变化或撤销时间已过，请刷新邮箱。"));
    }
    detailCache.clear();
    await useWaftmailStore.getState().refreshAll();
  } catch (error) {
    toast.error(uiText("操作未完成：{0}", String(error)));
  }
}

async function undoMove(trips: Array<{ id: string; steps: ReturnStep[] }>) {
  const groups = new Map<string, { ids: string[]; steps: ReturnStep[] }>();
  for (const trip of trips) {
    const key = JSON.stringify(trip.steps);
    const group = groups.get(key) ?? { ids: [], steps: trip.steps };
    group.ids.push(trip.id);
    groups.set(key, group);
  }
  for (const { ids, steps } of groups.values()) {
    for (const step of steps) {
      await useWaftmailStore.getState().mutateThreads(ids, step.action, {
        targetFolderId: step.targetFolderId,
        snoozeUntil: step.snoozeUntil,
        silent: true,
      });
    }
  }
}

export const useWaftmailStore = create<WaftmailState>((set, get) => ({
  presets: [],
  accounts: [],
  accountsReady: false,
  reauthorizingId: null,
  folders: [],
  threads: [],
  listStatus: "loading",
  listLimit: THREAD_PAGE_SIZE,
  hasMoreThreads: false,
  loadMoreThreads: async () => {
    const scope = listScopeVersion;
    while (scope === listScopeVersion) {
      if (listRead) {
        await listRead;
        continue;
      }
      const before = pageCursor;
      if (loadedListScope !== scope || !before || !get().hasMoreThreads) return;
      const version = listVersion;
      const result = await api.listThreads({
        ...threadListQuery(get()),
        limit: THREAD_PAGE_SIZE + 1,
        before,
      });
      if (scope !== listScopeVersion) return;
      // A sync may have replaced the prefix while this page was being read.
      if (version !== listVersion) continue;
      if (before !== pageCursor) return;
      const page = result.slice(0, THREAD_PAGE_SIZE);
      pageCursor = cursorFor(page.at(-1));
      const state = get();
      const loaded = new Set(state.threads.map((thread) => thread.id));
      const older = page.filter((thread) => !loaded.has(thread.id));
      const hasMoreThreads = result.length > THREAD_PAGE_SIZE;
      set({
        hasMoreThreads,
        threads: older.length ? [...state.threads, ...older] : state.threads,
        listLimit: state.listLimit + (older.length ? THREAD_PAGE_SIZE : 0),
      });
      if (older.length || !hasMoreThreads) return;
    }
  },
  selectedThreadId: null,
  todoSelection: null,
  activeDetail: null,
  selectedIds: [],
  selectionCursor: null,
  movePicker: null,

  viewMode: "inbox",
  activeAccountId: null,
  activeFolderRole: "inbox",
  activeFolderId: null,
  onlyUnread: false,
  hasAttachment: false,
  sidebarCollapsed: savedLayout.sidebarCollapsed ?? false,
  listWidth:
    typeof savedLayout.listWidth === "number"
      ? savedLayout.listWidth
      : DEFAULT_LIST_WIDTH,
  viewportWidth: typeof window !== "undefined" ? window.innerWidth : 1280,

  flowIndex: 0,
  flowHandledToday: 0,
  flowActionPending: false,

  focusStack: ["list"],
  commandOpen: false,
  settingsOpen: false,
  settingsTab: "general",
  addAccountOpen: false,

  settings: DEFAULT_SETTINGS,
  resolvedTheme: resolveThemeMode(DEFAULT_SETTINGS.theme),
  aiConfig: null,
  decisionConfig: null,
  triageFilter: null,
  translationConfig: null,
  syncStatus: {},

  bootstrap: async () => {
    // A view restored after a background release can hold a filter that only applies once
    // the decision settings are known, so those come first. A normal start has no filter.
    const decisionFirst = get().triageFilter === null ? null : api.getDecisionConfig().catch(() => null);
    if (decisionFirst) set({ decisionConfig: await decisionFirst });
    // The thread list does not otherwise depend on settings; fetch it alongside everything else.
    const threadsDone = get().refreshThreads().catch(() => {
      toast.error(uiText("暂时无法加载邮件正文，请稍后重试"));
    });
    const [presets, aiConfig, translationConfig, decisionConfig] = await Promise.all([
      api.listProviderPresets(),
      api.getAiConfig().catch(() => null),
      api.getTranslationConfig().catch(() => null),
      decisionFirst ?? api.getDecisionConfig().catch(() => null),
      loadSettings().catch(() => { toast.error(uiText("无法读取设置，请稍后重试")); }),
      refreshAccounts(),
      refreshFolders(get().activeAccountId),
    ]);
    set({ presets, aiConfig, translationConfig, decisionConfig });
    await threadsDone;
  },

  refreshAll: async (changes) => {
    if (!changes) lastRefreshStartedAt = performance.now();
    const state = get();
    const accountId = state.activeAccountId;
    const visible = changes?.filter((change) => !accountId || change.accountId === accountId);
    if (changes) {
      for (const [key, { summary }] of detailCache) {
        if (changedThread(changes, summary.id, summary.accountId)) detailCache.delete(key);
      }
    }

    const reads: Promise<void>[] = [];
    if (!changes || changes.some((change) => change.accountChanged || hasChangedThreads(change))) {
      reads.push(refreshAccounts());
    }
    if (!visible || visible.some((change) => change.foldersChanged || hasChangedThreads(change))) {
      reads.push(refreshFolders(accountId));
    }
    if (!visible || visible.some((change) =>
      hasChangedThreads(change) || (change.foldersChanged && state.activeFolderId !== null)
    )) {
      reads.push(get().refreshThreads(changes));
    } else if (changes && state.selectedThreadId && changedThread(
      changes, state.selectedThreadId, state.activeDetail?.summary.accountId ?? accountId,
    )) {
      reads.push(refreshOpenThread(state.selectedThreadId, state.activeFolderRole === "spam"));
    }
    await Promise.all(reads);
  },

  refreshThreads: async (changes) => {
    const version = ++listVersion;
    const scope = listScopeVersion;
    const state = get();
    const { listLimit } = state;
    if (loadedListScope !== scope || state.listStatus === "error") {
      set({ listStatus: "loading" });
    }
    const query = threadListQuery(state);
    const full = () => api.listThreads({ ...query, limit: listLimit + 1 });
    // A precise event for rows already on a deep page can only change the
    // loaded prefix if a row leaves the filter or its sort key changes.
    const canPatch = changes && !listRead && loadedListScope === scope &&
      state.listStatus === "ready" && state.threads.length === listLimit &&
      listLimit > THREAD_PAGE_SIZE && !query.triage && query.folderRole === "inbox" &&
      !query.folderId && !query.onlyUnread && !query.hasAttachment &&
      changes.every((c) => c.threadIds && !c.foldersChanged && !c.accountChanged);
    const ids = canPatch ? new Set(changes.flatMap((c) => c.threadIds ?? [])) : null;
    let patched = false;
    const read = (async () => {
      if (!ids?.size || ids.size > 50) return full();
      const visible = state.threads.filter((row) => ids.has(row.id));
      if (visible.length !== ids.size) return full();
      const rows = await api.listThreads({ ...query, limit: ids.size, threadIds: [...ids] });
      if (version !== listVersion) return [];
      const byId = new Map(rows.map((row) => [row.id, row]));
      if (get().threads !== state.threads || rows.length !== visible.length ||
        !visible.every((row) => byId.get(row.id)?.lastDate === row.lastDate &&
          byId.get(row.id)?.accountId === row.accountId)) return full();
      patched = true;
      return state.threads.map((row) => byId.get(row.id) ?? row);
    })();
    listRead = read;
    let result: ThreadSummary[];
    try {
      result = await read;
    } catch {
      if (version === listVersion) {
        if (loadedListScope === scope) {
          set({ listStatus: "error" });
        } else {
          pageCursor = undefined;
          set({ listStatus: "error", threads: [], hasMoreThreads: false });
        }
      }
      return;
    } finally {
      if (listRead === read) listRead = undefined;
    }
    if (version !== listVersion) return;
    loadedListScope = listScopeVersion;
    const spam = state.activeFolderRole === "spam";
    const threads = shareList(get().threads, result.slice(0, listLimit));
    pageCursor = cursorFor(threads.at(-1));
    const selected = get().selectedThreadId;
    const inTodos = get().viewMode === "todos";
    const keepSelected =
      selected !== null &&
      (inTodos || threads.some((t) => t.id === selected) ||
        (selected === detachedSelection?.id &&
          (detachedSelection.scope === undefined || detachedSelection.scope === scope)));
    const id = keepSelected
      ? selected
      : inTodos || get().viewportWidth < NARROW_BREAKPOINT
        ? null
        : (threads[0]?.id ?? null);
    if (!keepSelected) detachedSelection = null;
    const current = get().activeDetail;
    set({
      threads,
      listStatus: "ready",
      hasMoreThreads: patched ? state.hasMoreThreads : result.length > listLimit,
      selectedThreadId: id,
      activeDetail:
        current?.summary.id === id
          ? current
          : id
            ? (detailCache.get(detailKey(id, spam)) ?? null)
            : null,
    });
    if (id && (id !== selected || !changes || changedThread(
      changes, id, current?.summary.accountId ?? state.activeAccountId,
    ))) {
      await refreshOpenThread(id, spam);
    }
  },

  selectThread: async (threadId, todo, hit) => {
    if (threadId) perfMark("waft:thread-open");
    const request = ++detailVersion;
    const generation = cacheGeneration;
    const scope = listScopeVersion;
    const spam = hit?.isSpam ?? (get().activeFolderRole === "spam");
    let matched: ThreadDetail | undefined;
    if (hit && threadId) {
      try {
        const detail = await api.getThreadDetail(threadId, spam);
        if (request !== detailVersion || scope !== listScopeVersion) return;
        if (!detail || detail.summary.accountId !== hit.accountId ||
          !detail.messages.some((m) => m.id === hit.messageId && m.threadId === threadId &&
            m.accountId === hit.accountId && Boolean(m.isSpam) === spam)) {
          toast.error(uiText("找不到原邮件"));
          return;
        }
        matched = detail;
      } catch (e) {
        if (request === detailVersion) toast.error(uiDiagnostic(e));
        return;
      }
    }
    const state = get();
    const accountChanged = !!hit && state.activeAccountId !== null && state.activeAccountId !== hit.accountId;
    const scopeChanged = accountChanged || spam !== (state.activeFolderRole === "spam");
    if (scopeChanged) ++listScopeVersion;
    const current = matched ?? state.activeDetail;
    detachedSelection =
      threadId && (hit || !state.threads.some((t) => t.id === threadId))
        ? { id: threadId }
        : null;
    set({
      selectedThreadId: threadId,
      todoSelection: todo ?? null,
      searchMessageId: hit?.messageId,
      ...(hit && { selectedIds: [], selectionCursor: null }),
      ...(scopeChanged && {
        activeAccountId: accountChanged ? hit!.accountId : state.activeAccountId,
        activeFolderRole: spam ? "spam" : "inbox", activeFolderId: null,
        listLimit: THREAD_PAGE_SIZE, threads: [],
      }),
      // Reopened threads paint from memory at once; the fresh copy replaces it below.
      activeDetail: threadId
        ? current?.summary.id === threadId
          ? current
          : (detailCache.get(detailKey(threadId, spam)) ?? null)
        : null,
    });
    if (!threadId) return;
    let detail: ThreadDetail | null;
    try {
      detail = matched ?? await api.getThreadDetail(threadId, spam);
    } catch (e) {
      if (request === detailVersion) {
        if (todo && !get().activeDetail) set({ selectedThreadId: null, todoSelection: null });
        toast.error(uiDiagnostic(e));
      }
      return;
    }
    if (request !== detailVersion || threadId !== get().selectedThreadId) {
      if (generation === cacheGeneration) cacheDetail(detail);
      return;
    }
    if (!detail) {
      detailCache.delete(detailKey(threadId, spam));
      if (todo) {
        detachedSelection = null;
        set({ selectedThreadId: null, todoSelection: null, activeDetail: null });
        toast.error(uiText("找不到原邮件"));
        return;
      }
    }
    const shared = shareDetail(get().activeDetail, detail);
    cacheDetail(shared);
    if (shared !== get().activeDetail) set({ activeDetail: shared });
    const openingScope = listScopeVersion;
    if (accountChanged) void refreshFolders(hit!.accountId).catch((e) => toast.error(uiDiagnostic(e)));
    if (!todo && generation === cacheGeneration) prefetchNeighbours(get().threads, threadId, spam);

    if (detail?.summary.isUnread && get().settings.markReadOnOpen) {
      if (get().onlyUnread && detachedSelection?.id !== threadId) {
        detachedSelection = { id: threadId, scope: listScopeVersion };
      }
      // Clear the unread dot right away; the write and the count refresh follow.
      set((s) => ({
        threads: s.threads.map((t) =>
          t.id === threadId ? { ...t, isUnread: false } : t
        ),
        activeDetail:
          s.activeDetail?.summary.id === threadId
            ? {
                ...s.activeDetail,
                summary: { ...s.activeDetail.summary, isUnread: false },
              }
            : s.activeDetail,
      }));
      cacheDetail(
        get().activeDetail?.summary.id === threadId ? get().activeDetail : null
      );
      try {
        // The backend announces the change, which refreshes folder and account counts.
        await api.mutateThreads({ threadIds: [threadId], action: "read" }, spam, hit?.messageId);
      } catch (e) {
        toast.error(uiDiagnostic(e));
        void get().refreshAll().catch(() => {});
        return;
      }
    }
    // A cross-folder search has no list yet. Read it after the automatic write,
    // so a pre-write snapshot cannot put the unread indicator back.
    if (scopeChanged && openingScope === listScopeVersion) void get().refreshThreads();
  },

  selectFolder: async (role, folderId = null) => {
    ++listScopeVersion;
    set({
      activeFolderRole: role,
      listLimit: THREAD_PAGE_SIZE,
      activeFolderId: folderId,
      selectedIds: [],
      selectionCursor: null,
      selectedThreadId: null,
      todoSelection: null,
      activeDetail: null,
      viewMode: "inbox",
    });
    await get().refreshThreads();
  },

  selectAccount: async (accountId) => {
    ++listScopeVersion;
    set({
      activeAccountId: accountId,
      listLimit: THREAD_PAGE_SIZE,
      activeFolderRole: "inbox",
      activeFolderId: null,
      selectedIds: [],
      selectionCursor: null,
      selectedThreadId: null,
      todoSelection: null,
      activeDetail: null,
    });
    await Promise.all([get().refreshThreads(), refreshFolders(accountId)]);
  },

  setViewMode: (mode) => {
    const state = get();
    if (mode === "todos" && state.viewMode === "todos") return;
    const changingTodoView = mode === "todos" || state.viewMode === "todos";
    const resetFolder = mode === "todos" && (state.activeFolderRole !== "inbox" || state.activeFolderId !== null);
    if (changingTodoView) {
      ++detailVersion;
      detachedSelection = null;
    }
    if (resetFolder) ++listScopeVersion;
    set({
      viewMode: mode,
      flowIndex: 0,
      focusStack: mode === "flow" ? ["flow"] : ["list"],
      ...(changingTodoView && {
        selectedThreadId: null,
        todoSelection: null,
        activeDetail: null,
        selectedIds: [],
        selectionCursor: null,
      }),
      ...(resetFolder && { activeFolderRole: "inbox", activeFolderId: null, listLimit: THREAD_PAGE_SIZE }),
    });
    if (resetFolder) void get().refreshThreads();
  },

  toggleFilterUnread: async () => {
    ++listScopeVersion;
    set((s) => ({ onlyUnread: !s.onlyUnread }));
    await get().refreshThreads();
  },

  toggleFilterAttachment: async () => {
    ++listScopeVersion;
    set((s) => ({ hasAttachment: !s.hasAttachment }));
    await get().refreshThreads();
  },

  setTriageFilter: async (filter) => {
    if (filter === get().triageFilter) return;
    ++listScopeVersion;
    set({ triageFilter: filter, listLimit: THREAD_PAGE_SIZE, selectedIds: [], selectionCursor: null });
    await get().refreshThreads();
  },

  fileThreads: async (threadIds, change) => {
    const ids = new Set(threadIds);
    const patch = (thread: ThreadSummary): ThreadSummary =>
      ids.has(thread.id)
        ? {
            ...thread,
            ...(change.category !== undefined ? { triageCategory: change.category } : {}),
            ...(change.needsReply !== undefined ? { needsReply: change.needsReply } : {}),
          }
        : thread;
    // Shown at once; the list is read again after, since under a filter the conversation
    // may now belong somewhere else.
    set((s) => ({
      threads: s.threads.map(patch),
      activeDetail:
        s.activeDetail && ids.has(s.activeDetail.summary.id)
          ? { ...s.activeDetail, summary: patch(s.activeDetail.summary) }
          : s.activeDetail,
    }));
    for (const [key, { summary }] of detailCache) {
      if (ids.has(summary.id)) detailCache.delete(key);
    }
    try {
      await api.setThreadTriage({ threadIds, ...change });
    } catch (e) {
      toast.error(uiDiagnostic(e));
    }
    await get().refreshThreads();
  },

  setDecisionConfig: (cfg) => {
    const before = threadListQuery(get()).triage;
    set({ decisionConfig: cfg });
    // Turning the decision model off (or a filter's feature) lifts that filter at once.
    if (threadListQuery(get()).triage !== before) {
      ++listScopeVersion;
      void get().refreshThreads().catch(() => {});
    }
  },

  toggleSidebar: () => {
    set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed }));
    writeLayout({ sidebarCollapsed: get().sidebarCollapsed });
  },

  setListWidth: (w) => {
    if (w === get().listWidth) return;
    set({ listWidth: w });
    writeLayout({ listWidth: w });
  },

  setViewportWidth: (w) => {
    if (w === get().viewportWidth) return;
    set({
      viewportWidth: w,
      sidebarCollapsed: w <= 740 ? true : get().sidebarCollapsed,
    });
  },

  toggleSelection: (threadId) => {
    set((s) => {
      const exists = s.selectedIds.includes(threadId);
      const selectedIds = exists
        ? s.selectedIds.filter((id) => id !== threadId)
        : [...s.selectedIds, threadId];
      selectionAnchor = threadId;
      rangeBase = selectedIds;
      return { selectedIds, selectionCursor: threadId };
    });
  },

  selectRange: (threadId) => {
    const s = get();
    const ids = s.threads.map((t) => t.id);
    const to = ids.indexOf(threadId);
    if (to < 0) return;
    if (!s.selectedIds.length || !selectionAnchor || !ids.includes(selectionAnchor)) {
      // No hand-picked start: begin at the open thread and keep whatever is selected.
      selectionAnchor =
        s.selectedThreadId && ids.includes(s.selectedThreadId) ? s.selectedThreadId : threadId;
      rangeBase = s.selectedIds;
    }
    const from = ids.indexOf(selectionAnchor);
    const picked = new Set([
      ...rangeBase,
      ...ids.slice(Math.min(from, to), Math.max(from, to) + 1),
    ]);
    set({ selectedIds: ids.filter((id) => picked.has(id)), selectionCursor: threadId });
  },

  extendSelection: (step) => {
    const s = get();
    const ids = s.threads.map((t) => t.id);
    if (!ids.length) return;
    const valid = (id: string | null): id is string => id !== null && ids.includes(id);
    const cursor =
      s.selectedIds.length && valid(s.selectionCursor)
        ? s.selectionCursor
        : valid(s.selectedThreadId)
          ? s.selectedThreadId
          : null;
    if (cursor === null) {
      get().selectRange(ids[0]);
      return;
    }
    const next = Math.min(ids.length - 1, Math.max(0, ids.indexOf(cursor) + step));
    get().selectRange(ids[next]);
  },

  clearSelection: () => {
    resetRange();
    set({ selectedIds: [], selectionCursor: null });
  },

  selectAllVisible: () => {
    const selectedIds = get().threads.map((t) => t.id);
    rangeBase = selectedIds;
    set({ selectedIds });
  },

  openMovePicker: (threadIds) => {
    if (threadIds.length) set({ movePicker: { threadIds } });
  },

  closeMovePicker: () => {
    if (get().movePicker) set({ movePicker: null });
  },

  mutateThreads: async (threadIds, action, opts) => {
    if (threadIds.length === 0) return false;
    const origin = get();
    const originScope = listScopeVersion;
    if (action === "spam" && !opts?.silent) {
      const selected = threadsInListOrder(origin.threads, threadIds);
      const count = selected.reduce((sum, t) => sum + t.messageCount, 0);
      const confirmed = await confirmMailAction({
        title: uiText("将选中的会话移入垃圾邮件？"),
        reason: uiText("此操作会移动选中会话中的邮件。"),
        rows: [
          { label: uiText("会话"), value: String(threadIds.length) },
          ...(selected.length === threadIds.length ? [{ label: uiText("邮件"), value: String(count) }] : []),
        ],
        cancel: uiText("返回邮件"),
        accept: uiText("移动会话"),
      });
      if (!confirmed) return false;
    }
    // In Drafts, deleting removes the drafts and leaves the mail they answer where it is. That
    // holds for what the user deletes there: an Undo puts mail back as it was, and mail without
    // a draft that was opened from a search is deleted as usual.
    const holdsDraft = (id: string) =>
      (origin.threads.find((t) => t.id === id)
        ?? (origin.activeDetail?.summary.id === id ? origin.activeDetail.summary : undefined))?.isDraft ?? false;
    const discarding = action === "trash" && !opts?.silent
      && discardsDrafts(origin.activeFolderRole, threadIds.map(holdsDraft));
    let discarded: DiscardedDrafts | null = null;
    const moveTokens = opts?.moveTokens ?? [];
    if (action === "trash" && !opts?.silent && origin.settings.confirmBeforeTrash) {
      const confirmed = await confirmMailAction(discarding
        ? {
            title: uiText("舍弃草稿？"),
            reason: uiText("只删除草稿，会话里的其他邮件不受影响。"),
            rows: [{ label: uiText("会话"), value: String(threadIds.length) }],
            cancel: uiText("取消"),
            accept: uiText("舍弃草稿"),
          }
        : {
            title: uiText("移至废纸篓？"),
            reason: uiText("所选会话可在废纸篓中找回。"),
            rows: [{ label: uiText("会话"), value: String(threadIds.length) }],
            cancel: uiText("取消"),
            accept: uiText("移至废纸篓"),
          });
      if (!confirmed) return false;
    }

    if (originScope !== listScopeVersion) return false;
    const refreshAfterCommit = () => get().refreshAll().catch(() => {
      toast.error(uiText("操作已保存，刷新邮箱失败"));
    });
    let report: RestoreReport | undefined;
    const commit = async () => {
      try {
        if (discarding) {
          discarded = await api.discardDrafts(threadIds);
          return true;
        }
        if ((!opts?.silent || opts.moveTokens) && ["trash", "archive", "move", "spam"].includes(action)) {
          const token = await api.moveWithUndo({ threadIds, action, targetFolderId: opts?.targetFolderId ?? null }, origin.activeFolderRole === "spam");
          moveTokens.push(token);
          return true;
        }
        report = await api.mutateThreads({
          threadIds,
          action,
          targetFolderId: opts?.targetFolderId ?? null,
          snoozeUntil: opts?.snoozeUntil ?? null,
        }, origin.activeFolderRole === "spam");
        return true;
      } catch (error) {
        toast.error(uiText("操作未完成：{0}", String(error)));
        return false;
      }
    };
    // Keep the current Flow card in place until its archive or snooze is committed.
    const waitForCommit = origin.viewMode === "flow" && (action === "archive" || action === "snooze");
    if (waitForCommit && !(await commit())) return false;
    if (waitForCommit && originScope !== listScopeVersion) {
      await refreshAfterCommit();
      return true;
    }

    // Select next thread smoothly if removing current one from current list
    const before = get();
    const spam = before.activeFolderRole === "spam";
    const removing =
      REMOVING_ACTIONS.includes(action) &&
      !(
        before.activeFolderId === null &&
        ACTION_HOME_ROLE[action] === before.activeFolderRole
      );
    const idSet = new Set(threadIds);
    const currentIdx = before.threads.findIndex(
      (t) => t.id === before.selectedThreadId
    );
    let nextThreadId = before.selectedThreadId;
    if (before.viewMode !== "todos" && removing && nextThreadId !== null && idSet.has(nextThreadId)) {
      const remaining = before.threads.filter((t) => !idSet.has(t.id));
      nextThreadId =
        remaining[Math.min(Math.max(currentIdx, 0), remaining.length - 1)]
          ?.id ?? null;
    }

    // Reflect the result at once: the list reacts on the same frame as the key press,
    // and the authoritative state from disk replaces it right after.
    const patch = optimisticPatch(action);
    const selectionMoved = nextThreadId !== before.selectedThreadId;
    if (selectionMoved) {
      detailVersion += 1;
      detachedSelection = null;
    }
    resetRange();
    set((s) => ({
      selectedIds: [],
      selectionCursor: null,
      selectedThreadId: nextThreadId,
      threads: removing
        ? s.threads.filter((t) => !idSet.has(t.id))
        : patch
          ? s.threads.map((t) => (idSet.has(t.id) ? { ...t, ...patch } : t))
          : s.threads,
      activeDetail: selectionMoved
        ? nextThreadId
          ? (detailCache.get(detailKey(nextThreadId, spam)) ?? null)
          : null
        : patch && s.activeDetail && idSet.has(s.activeDetail.summary.id)
          ? {
              ...s.activeDetail,
              summary: { ...s.activeDetail.summary, ...patch },
            }
          : s.activeDetail,
    }));
    for (const id of threadIds) {
      const key = detailKey(id, spam);
      detailCache.delete(detailKey(id, !spam));
      const cached = detailCache.get(key);
      if (removing || !patch || !cached) detailCache.delete(key);
      else
        detailCache.set(key, {
          ...cached,
          summary: { ...cached.summary, ...patch },
        });
    }
    if (selectionMoved && nextThreadId && !get().activeDetail) {
      // Not in memory yet: load the next thread now rather than after the write lands.
      const request = detailVersion;
      const id = nextThreadId;
      void api
        .getThreadDetail(id, spam)
        .then((detail) => {
          cacheDetail(detail);
          if (
            request === detailVersion &&
            id === get().selectedThreadId &&
            !get().activeDetail
          )
            set({ activeDetail: detail });
        })
        .catch(() => {});
    }

    if (!waitForCommit && !(await commit())) {
      // Put the list back to what is really stored.
      await get()
        .refreshAll()
        .catch(() => {});
      return false;
    }

    await refreshAfterCommit();

    if (discarded) {
      if (!opts?.silent) discardedToast(discarded);
      return true;
    }
    if (!opts?.silent) {
      const undo = UNDO_ACTION[action];
      const message = action === "snooze" && opts?.snoozeUntil
        ? uiText("将于 {0} 回到收件箱", new Date(opts.snoozeUntil).toLocaleString(getUiLanguage(), { dateStyle: "medium", timeStyle: "short" }))
        : restoreTitle(report, get().folders, get().accounts) ?? uiText(ACTION_LABELS[action] || "操作已完成");
      toast.success(message, {
        action: undo
          ? {
              label: uiText("撤销"),
              onClick: () => {
                if (moveTokens.length) void cancelMoves(moveTokens);
                else void get().mutateThreads(threadIds, undo, { silent: true });
              },
            }
          : undefined,
      });
    }
    return true;
  },

  discardDraft: async (messageId) => {
    let done: DiscardedDrafts;
    try {
      done = await api.discardDrafts([], messageId);
    } catch (error) {
      toast.error(uiText("操作未完成：{0}", String(error)));
      return false;
    }
    detailCache.clear();
    const state = get();
    await state.refreshAll().catch(() => {});
    const open = get().selectedThreadId;
    if (open) await refreshOpenThread(open, get().activeFolderRole === "spam").catch(() => {});
    discardedToast(done);
    return true;
  },

  moveThreads: async (threadIds, destination) => {
    const state = get();
    const known = new Map(state.threads.map((t) => [t.id, t] as const));
    const open = state.activeDetail?.summary;
    if (open && !known.has(open.id)) known.set(open.id, open);
    const targets = threadIds
      .map((id) => known.get(id))
      .filter((t): t is ThreadSummary => t !== undefined);
    const name = destinationName(destination);

    const calls: Array<{ ids: string[]; action: ThreadAction; targetFolderId?: string }> = [];
    if (destination.kind === "folder" || destination.kind === "sent") {
      const byFolder = new Map<string, string[]>();
      for (const t of targets) {
        const folderId = destination.folderIds[t.accountId];
        if (!folderId || (destination.kind === "sent" ? inSent(t) : t.folderId === folderId)) continue;
        byFolder.set(folderId, [...(byFolder.get(folderId) ?? []), t.id]);
      }
      for (const [folderId, ids] of byFolder) {
        calls.push({ ids, action: "move", targetFolderId: folderId });
      }
    } else {
      const inbox = destination.kind === "inbox";
      const ids = targets
        .filter((t) => t.isTrash || t.isSpam || !(inbox ? t.inInbox : t.isArchived))
        .map((t) => t.id);
      if (ids.length) calls.push({ ids, action: inbox ? "moveToInbox" : "archive" });
    }
    if (!calls.length) {
      toast(uiText("已在「{0}」中", name));
      return false;
    }

    const moving = new Set<string>();
    const moveTokens: string[] = [];
    for (const call of calls) {
      if (
        await get().mutateThreads(call.ids, call.action, {
          targetFolderId: call.targetFolderId,
          silent: true,
          moveTokens,
        })
      ) {
        for (const id of call.ids) moving.add(id);
      }
    }
    if (!moving.size) return false;
    const trips = targets.filter((t) => moving.has(t.id)).map((t) => ({ id: t.id, steps: returnTrip(t) }));
    rememberMoveTarget(destination);
    toast.success(uiText("已移到「{0}」", name), {
      action: { label: uiText("撤销"), onClick: () => void (moveTokens.length ? cancelMoves(moveTokens) : undoMove(trips)) },
    });
    return true;
  },

  markFolderRead: async () => {
    const query = threadListQuery(get());
    // Clear the dots at once; the stored state replaces this right after.
    set((s) => ({
      threads: s.threads.some((t) => t.isUnread)
        ? s.threads.map((t) => (t.isUnread ? { ...t, isUnread: false } : t))
        : s.threads,
      activeDetail: s.activeDetail?.summary.isUnread
        ? { ...s.activeDetail, summary: { ...s.activeDetail.summary, isUnread: false } }
        : s.activeDetail,
    }));
    detailCache.clear();
    let result: { threadCount: number; messageIds: string[] };
    try {
      result = await api.markFolderRead(query);
    } catch (e) {
      toast.error(uiText("操作未完成：{0}", uiDiagnostic(e)));
      await get().refreshAll().catch(() => {});
      return;
    }
    await get().refreshAll().catch(() => {});
    if (!result.threadCount) {
      toast(uiText("没有未读邮件"));
      return;
    }
    const { messageIds } = result;
    toast.success(uiText("已将 {0} 个会话标为已读", result.threadCount), {
      action: {
        label: uiText("撤销"),
        onClick: () => {
          detailCache.clear();
          void api
            .restoreUnread(messageIds)
            .then(() => get().refreshAll())
            .catch((e) => toast.error(uiDiagnostic(e)));
        },
      },
    });
  },

  syncNow: async (accountId = null) => {
    if (syncRequests.has(null) || syncRequests.has(accountId) || (accountId === null && syncRequests.size > 0)) return;
    syncRequests.add(accountId);
    try {
      const count = await api.syncAccount(accountId);
      const unfinished = Object.values(get().syncStatus).some(
        (status) => (accountId === null || accountId === status.accountId) && status.pendingOpsCount > 0,
      );
      if (count > 0 || !unfinished) {
        toast.success(count > 0 ? uiText("已同步 {0} 封新邮件", count) : uiText("邮箱已是最新状态"));
      }
    } catch (e) {
      // Paused actions are not retried by syncing again; point to where they are resolved.
      const paused = Object.values(get().syncStatus).some(
        (status) => status.state === "error" && status.needsReview
      );
      toast.error(uiDiagnostic(e), paused ? {
        action: {
          label: uiText("去处理"),
          onClick: () => get().setSettingsOpen(true, "accounts"),
        },
      } : undefined);
    } finally {
      syncRequests.delete(accountId);
    }
  },

  reauthorizeAccount: async (account) => {
    // One browser sign-in at a time: each waits on the same local callback.
    if (get().reauthorizingId) return false;
    set({ reauthorizingId: account.id });
    try {
      await api.startOAuthAccount(account.provider, undefined, account.id);
      await get().refreshAll().catch(() => {});
      toast.success(uiText("已重新授权 {0}", account.email));
      return true;
    } catch (error) {
      toast.error(uiDiagnostic(error));
      return false;
    } finally {
      set({ reauthorizingId: null });
    }
  },

  pushFocus: (area) => {
    set((s) => ({ focusStack: [...s.focusStack, area] }));
  },

  popFocus: () => {
    set((s) => ({
      focusStack: s.focusStack.length > 1 ? s.focusStack.slice(0, -1) : ["list"],
    }));
  },

  setCommandOpen: (open) => {
    if (get().commandOpen === open) return;
    set({ commandOpen: open });
    if (open) get().pushFocus("command");
    else get().popFocus();
  },

  setSettingsOpen: (open, tab) => {
    const wasOpen = get().settingsOpen;
    set((s) => ({
      settingsOpen: open,
      settingsTab: tab ?? s.settingsTab,
    }));
    if (open && !wasOpen) get().pushFocus("settings");
    else if (!open && wasOpen) get().popFocus();
  },

  setAiConfig: (cfg) => set({ aiConfig: cfg }),

  setTranslationConfig: (cfg) => set({ translationConfig: cfg }),

  setAddAccountOpen: (open) => {
    if (get().addAccountOpen === open) return;
    set({ addAccountOpen: open });
    if (open) get().pushFocus("addAccount");
    else get().popFocus();
  },

  openReply: async (source, mode) => {
    const intent = ++composeIntent;
    const start = get();
    let loading;
    try {
      const thread = typeof source === "string"
        ? await api.getThreadDetail(source, start.activeFolderRole === "spam")
        : null;
      const msg = typeof source === "string" ? latestReplyMessage(thread?.messages ?? []) : source;
      if (!msg) throw new Error(uiText("找不到要回复或转发的原邮件"));
      if (mode === "editAsNew" && (!msg.isSent || msg.isDraft)) return;
      const own = start.accounts.find((a) => a.id === msg.accountId)?.email ||
        thread?.summary.accountEmail || start.threads.find((t) => t.id === msg.threadId)?.accountEmail;
      if (mode !== "forward" && !own) throw new Error(uiText("找不到原邮件的发件账号，请刷新后重试"));
      const original = await readMessageBody(msg);
      const copyFiles = (mode === "forward" || mode === "editAsNew") && msg.attachments.length > 0;
      if (copyFiles) loading = toast.loading(uiText(mode === "forward" ? "正在准备转发的原附件…" : "正在准备原附件…"));
      const attachments = copyFiles ? await api.prepareForwardAttachments(msg.id) : [];
      const current = get();
      if (intent !== composeIntent || start.viewMode !== current.viewMode ||
          start.selectedThreadId !== current.selectedThreadId ||
          (start.viewMode === "flow" && start.threads[start.flowIndex]?.id !== current.threads[current.flowIndex]?.id)) return;
      const fields = mode === "editAsNew" ? editAsNewFields(original) : replyFields(original, mode, own);
      current.openCompose({ ...fields, attachments });
    } catch (e) {
      toast.error(uiDiagnostic(e));
    } finally {
      if (loading !== undefined) toast.dismiss(loading);
    }
  },

  openCompose: (partial) => {
    ++composeIntent;
    const defaultAcc =
      partial?.accountId ||
      get().activeAccountId ||
      get().accounts.find((a) => a.provider !== "demo")?.id ||
      get().accounts[0]?.id ||
      "";
    const acc = get().accounts.find((a) => a.id === defaultAcc);
    const sigHtml = signatureHtml(acc?.signature);
    const mode = partial?.mode ?? (partial?.inReplyTo != null ? "reply" : "new");
    const newReply = (mode === "reply" || mode === "replyAll") && !partial?.draftId;
    const draft: ComposeDraft = {
      attachments: partial?.attachments ?? [],
      mode,
      replyNotice: partial?.replyNotice,
      accountId: defaultAcc,
      to: partial?.to ?? [],
      cc: partial?.cc ?? [],
      bcc: partial?.bcc ?? [],
      subject: partial?.subject ?? "",
      htmlBody: newReply ? (partial?.htmlBody ?? "") + sigHtml : partial?.htmlBody ?? sigHtml,
      quotedReply: partial?.quotedReply ?? null,
      inReplyTo: partial?.inReplyTo ?? null,
      references: partial?.references ?? null,
      threadId: partial?.threadId ?? null,
      draftId: partial?.draftId ?? "draft:" + crypto.randomUUID(),
      aiReply: partial?.aiReply ?? null,
    };
    void api
      .openComposeWindow(draft, draft.subject.trim() || composeWindowTitle(mode))
      .catch((e) => toast.error(uiDiagnostic(e)));
  },

  finishCompose: async (result) => {
    if (result.kind === "saved") {
      toast.success(uiText("已保存至草稿箱"));
      return;
    }
    if (result.kind === "discarded") {
      await get().discardDraft(result.draftId);
      return;
    }
    const { deliveryId: id, sendAt, isReply, threadId } = result;
    if (sendAt > Date.now()) {
      const toastId = "delivery:" + id;
      let timer: number | undefined;
      let undoing = false;
      const clearTimer = () => window.clearTimeout(timer);
      const withdraw = async () => {
        if (undoing) return;
        undoing = true;
        clearTimer();
        toast.dismiss(toastId);
        try {
          const draft = await api.undoScheduledDelivery(id);
          if (!draft) {
            toast.info(uiText("邮件已进入投递流程"));
            return;
          }
          get().openCompose({ ...draft, draftId: id });
          toast.info(uiText("已撤销发送，返回草稿编辑"));
        } catch (error) {
          toast.error(uiDiagnostic(error));
        }
      };
      const tick = () => {
        const remaining = sendAt - Date.now();
        if (remaining <= 0) {
          toast.dismiss(toastId);
          return;
        }
        toast(uiText("邮件将在 {0} 秒后发出", Math.ceil(remaining / 1000)), {
          id: toastId,
          duration: Infinity,
          onDismiss: clearTimer,
          action: { label: uiText("撤销发送"), onClick: withdraw },
        });
        timer = window.setTimeout(tick, remaining % 1000 || 1000);
      };
      tick();
    }
    if (threadId && isReply && get().settings.archiveAfterReply) {
      await get().mutateThreads([threadId], "archive", { silent: true });
    }
    void get()
      .refreshAll()
      .catch((e) => toast.error(uiDiagnostic(e)));
  },

  loadComposeContext: async () => {
    const [aiConfig] = await Promise.all([
      api.getAiConfig().catch(() => null),
      loadSettings(),
      refreshAccounts(),
    ]);
    set({ aiConfig });
  },

  updateSettings: (change) => {
    // Read the persisted snapshot first, then apply queued changes in order.
    settingsWrites = settingsWrites.then(async () => {
      await loadSettings();
      const saved = get().settings;
      const patch = typeof change === "function" ? change(saved) : change;
      const next = { ...saved, ...patch };
      const before = saved.accountOrganization ?? {};
      const after = next.accountOrganization ?? {};
      const organizationPatch = Object.fromEntries(
        [...new Set([...Object.keys(before), ...Object.keys(after)])]
          .filter((id) => before[id]?.alias !== after[id]?.alias || before[id]?.group !== after[id]?.group)
          .map((id) => [id, after[id] ?? null]),
      );
      showSettings(next);
      try {
        const persisted = await api.saveSettings(next, organizationPatch);
        if (persisted) showSettings(persisted);
      } catch (error) {
        showSettings(saved);
        throw error;
      }
    }).catch(() => { toast.error(uiText("无法保存设置，请稍后重试")); });
    return settingsWrites;
  },

  setSyncStatus: (payload) => {
    set((s) => ({
      syncStatus: { ...s.syncStatus, [payload.accountId]: payload },
    }));
  },

  stepFlow: async (action, snoozeUntil) => {
    const { threads, flowIndex, flowActionPending } = get();
    const current = threads[flowIndex];
    if (!current || flowActionPending) return;
    set({ flowActionPending: true });
    try {
      if (await get().mutateThreads([current.id], action, { snoozeUntil, silent: action !== "snooze" })) {
        set((s) => ({
          flowHandledToday: s.flowHandledToday + 1,
          flowIndex: Math.min(s.flowIndex, Math.max(0, s.threads.length - 1)),
        }));
      }
    } finally {
      set({ flowActionPending: false });
    }
  },
}));

/**
 * Subscribe to just the named slices of the store. A component re-renders only when one
 * of them changes, instead of on every store write (sync progress, resize, typing…).
 */
export function useWaftmailSelect<K extends keyof WaftmailState>(
  ...keys: K[]
): Pick<WaftmailState, K> {
  return useWaftmailStore(
    useShallow((s) => {
      const out = {} as Pick<WaftmailState, K>;
      for (const key of keys) out[key] = s[key];
      return out;
    })
  );
}
