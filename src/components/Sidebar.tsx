import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { Fragment, useEffect, useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import * as Popover from "@radix-ui/react-popover";
import * as ContextMenu from "@radix-ui/react-context-menu";
import {
  Inbox,
  Star,
  Clock,
  Send,
  FileText,
  Archive,
  ShieldAlert,
  Trash2,
  ChevronDown,
  ChevronRight,
  Plus,
  Layers,
  Tag,
  Check,
  PanelLeft,
  Settings,
  Sun,
  Moon,
  Monitor,
  SquarePen,
  Pencil,
  Eye,
  EyeOff,
  ListTodo,
} from "lucide-react";
import { SIDEBAR_WIDTH, useWaftmailSelect, useWaftmailStore } from "@/store/useWaftmailStore";
import { AccountIcon } from "@/components/ProviderIcon";
import { PressButton } from "@/components/motion/PressButton";
import { PRIMARY_MODIFIER } from "@/components/KeyCap";
import { AnimatedNumber } from "@/components/motion/AnimatedNumber";
import { DesktopUpdateCard } from "@/components/DesktopUpdateCard";
import { ModalDialog } from "@/components/ModalDialog";
import type { DesktopUpdater } from "@/hooks/useDesktopUpdater";
import { EASE_APPLE, SPRING_GENTLE, SPRING_SNAPPY } from "@/lib/motion";
import { api } from "@/lib/tauri";
import { loadDomainIcon } from "@/lib/domainIcon";
import { cn } from "@/lib/cn";
import { folderPath, labelRows, mailboxGroups, mailboxName, usesGmailLabels } from "@/lib/mailboxOrganization";
import { confirmMailAction } from "@/lib/mailConfirmation";
import type { Account, Folder } from "@/types/mail";
import { toast } from "sonner";

// Center the collapsed controls under the macOS traffic lights and keep the green button inside the rail.
const COLLAPSED_SIDEBAR_WIDTH = /^Mac/i.test(navigator.platform) ? 92 : 64;

// Two groups: what still needs you above the line, where mail is kept below it. Only the
// inbox (unread) and drafts (unfinished) carry a number; anywhere else it would be noise.
const SYSTEM_FOLDERS = [
  { role: "inbox", label: "收件箱", icon: Inbox, counted: true },
  { role: "starred", label: "星标邮件", icon: Star, counted: false },
  { role: "snoozed", label: "稍后处理", icon: Clock, counted: false },
  { role: "sent", label: "已发送", icon: Send, counted: false, startsGroup: true },
  { role: "drafts", label: "草稿箱", icon: FileText, counted: true },
  { role: "archive", label: "归档邮件", icon: Archive, counted: false },
  { role: "spam", label: "垃圾邮件", icon: ShieldAlert, counted: false },
  { role: "trash", label: "废纸篓", icon: Trash2, counted: false },
] as const;

/** Folders a dragged conversation can be dropped on (see lib/threadDrag). */
const DROP_ROLES = new Set(["inbox", "archive", "trash"]);
const DROP_HIGHLIGHT =
  "data-[drop-active=true]:bg-[var(--waftmail-accent-soft)] data-[drop-active=true]:text-[var(--waftmail-accent-text)] data-[drop-active=true]:ring-1 data-[drop-active=true]:ring-[var(--waftmail-accent)]/45";

const LABEL_COLORS = [
  "#0088FF",
  "#16A34A",
  "#F59E0B",
  "#8E4EC6",
  "#E5484D",
  "#0D9488",
  "",
];

const LABEL_MENU_ITEM =
  "flex items-center gap-2 rounded-lg px-2 py-1.5 text-[12.5px] outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-wash)] data-[disabled]:opacity-50";

export function Sidebar({ updater }: { updater: DesktopUpdater }) {
  useUiLanguage();
  const {
    accounts,
    folders,
    activeAccountId,
    activeFolderRole,
    activeFolderId,
    viewMode,
    setViewMode,
    sidebarCollapsed,
    toggleSidebar,
    selectAccount,
    selectFolder,
    setAddAccountOpen,
    setSettingsOpen,
    openCompose,
    settings,
    updateSettings,
    refreshAll,
  } = useWaftmailSelect(
    "accounts",
    "folders",
    "activeAccountId",
    "activeFolderRole",
    "activeFolderId",
    "viewMode",
    "setViewMode",
    "sidebarCollapsed",
    "toggleSidebar",
    "selectAccount",
    "selectFolder",
    "setAddAccountOpen",
    "setSettingsOpen",
    "openCompose",
    "settings",
    "updateSettings",
    "refreshAll"
  );
  const syncingIdsKey = useWaftmailStore((s) =>
    Object.values(s.syncStatus)
      .filter((st) => st.state === "syncing")
      .map((st) => st.accountId)
      .sort()
      .join("\n")
  );
  const syncingIds = useMemo(
    () => new Set(syncingIdsKey ? syncingIdsKey.split("\n") : []),
    [syncingIdsKey]
  );
  const showTodos = viewMode === "todos";

  const [accountMenuOpen, setAccountMenuOpen] = useState(false);
  const [collapsedLabels, setCollapsedLabels] = useState<Set<string>>(() => {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem("waftmail.collapsedLabels") ?? "[]");
      if (Array.isArray(saved)) return new Set(saved.filter((item): item is string => typeof item === "string"));
    } catch {
      // Sidebar remains usable when local preferences are unavailable.
    }
    return new Set();
  });
  const toggleLabelChildren = (key: string) => {
    const next = new Set(collapsedLabels);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    setCollapsedLabels(next);
    try {
      localStorage.setItem("waftmail.collapsedLabels", JSON.stringify([...next]));
    } catch {
      // Still remember the change for this session.
    }
  };
  const [editingLabel, setEditingLabel] = useState<Folder | null>(null);
  const [labelName, setLabelName] = useState("");
  const [labelError, setLabelError] = useState("");
  const [labelBusy, setLabelBusy] = useState(false);

  // Load website icons for custom-domain accounts up front, so the account menu opens
  // with them already in place.
  const customDomainEmails = accounts
    .filter((account) => account.provider === "customImap")
    .map((account) => account.email)
    .join("\n");
  useEffect(() => {
    for (const email of customDomainEmails.split("\n")) {
      if (email) void loadDomainIcon(email);
    }
  }, [customDomainEmails]);

  const countForRole = (role: string) => {
    // Default and server folders can share one account-wide count for a role.
    const counted = new Set<string>();
    let count = 0;
    for (const folder of folders) {
      if (folder.role !== role || (activeAccountId && folder.accountId !== activeAccountId)) continue;
      if (counted.has(folder.accountId)) continue;
      counted.add(folder.accountId);
      count += role === "drafts" ? folder.totalCount : folder.unreadCount;
    }
    return count;
  };

  const totalUnread = accounts.reduce((sum, a) => sum + a.unreadCount, 0);
  // With a single mailbox, "all mailboxes" is just that mailbox: show it by name.
  const currentAccount =
    accounts.find((a) => a.id === activeAccountId) ??
    (accounts.length === 1 ? accounts[0] : undefined);

  const labelFolders = folders.filter(
    (f) =>
      f.role === "label" &&
      (!activeAccountId || f.accountId === activeAccountId)
  );
  const labelFoldersByAccount = new Map<string, Folder[]>();
  for (const folder of labelFolders) {
    const owned = labelFoldersByAccount.get(folder.accountId) ?? [];
    owned.push(folder);
    labelFoldersByAccount.set(folder.accountId, owned);
  }
  const unifiedLabels = !activeAccountId && accounts.length > 1;

  const startRenameLabel = (folder: Folder, account: Account) => {
    setLabelError("");
    setLabelName(account.provider === "gmail" && account.authMethod === "oauth"
      ? folder.name.slice(folder.name.lastIndexOf("/") + 1)
      : folder.name);
    setEditingLabel(folder);
  };

  const renameLabel = async () => {
    if (!editingLabel || labelBusy || !labelName.trim()) return;
    setLabelBusy(true);
    setLabelError("");
    try {
      await api.renameFolder(editingLabel.id, labelName.trim());
      setEditingLabel(null);
      await refreshAll().catch(() => {});
    } catch (error) {
      setLabelError(uiDiagnostic(error));
    } finally {
      setLabelBusy(false);
    }
  };

  const deleteLabel = async (folder: Folder, account: Account) => {
    if (labelBusy) return;
    const gmail = usesGmailLabels(account);
    setLabelBusy(true);
    try {
      const confirmed = await confirmMailAction({
        title: uiText(gmail ? "删除标签？" : "删除文件夹？"),
        reason: uiText(gmail
          ? "此标签会从 Gmail 邮件上移除，邮件会保留。"
          : "删除会同步到邮箱服务器。里面的邮件可能永久删除，子文件夹也可能受影响。"),
        rows: [
          { label: uiText(gmail ? "标签" : "文件夹"), value: folder.name },
          { label: uiText("邮箱"), value: account.email },
        ],
        cancel: uiText("取消"),
        accept: uiText("删除"),
      });
      if (confirmed) {
        await api.deleteFolder(folder.id);
        await refreshAll().catch(() => {});
      }
    } catch (error) {
      toast.error(uiDiagnostic(error));
    } finally {
      setLabelBusy(false);
    }
  };

  const setLabelHidden = async (folder: Folder, hidden: boolean) => {
    try {
      await api.setFolderHidden(folder.id, hidden);
      await refreshAll().catch(() => {});
    } catch (error) {
      toast.error(uiDiagnostic(error));
    }
  };

  const handleSetFolderColor = async (folderId: string, color: string) => {
    await api.updateFolderMeta(folderId, color, null);
    await refreshAll();
    toast.success(uiText("标签颜色已更新"));
  };

  const cycleTheme = () => {
    const order: Array<"system" | "light" | "dark"> = [
      "system",
      "light",
      "dark",
    ];
    void updateSettings((saved) => ({
      theme: order[(order.indexOf(saved.theme) + 1) % order.length],
    }));
  };

  const renderLabelList = (owned: Folder[]) => {
    const visibleLabels = labelRows(owned.filter((folder) => !folder.isHidden), accounts, collapsedLabels);
    const hiddenLabels = owned.filter((folder) => folder.isHidden);
    return (
      <>
      <div className="space-y-0.5">
        {visibleLabels.map(({ key, label, folder, depth, hasChildren }) => {
          const expanded = !collapsedLabels.has(key);
          const indent = 10 + Math.min(depth, 5) * 14;
          const chevron = expanded ? <ChevronDown className="h-3 w-3" /> : <ChevronRight className="h-3 w-3" />;
          if (!folder) {
            return (
              <button key={key} type="button" aria-expanded={expanded} onClick={() => toggleLabelChildren(key)}
                style={{ paddingLeft: indent }}
                className="flex h-[30px] w-full items-center gap-1.5 rounded-[8px] pr-2 text-[12.5px] text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)]">
                {chevron}
                <Tag className="h-3.5 w-3.5 shrink-0 text-[var(--waftmail-ink-3)]" />
                <span className="truncate">{label}</span>
              </button>
            );
          }
          const active = activeFolderId === folder.id;
          const account = accounts.find((item) => item.id === folder.accountId);
          const editable = !folder.isSystem && account &&
            account.provider !== "demo" && !account.serverConfig.pop3;
          return (
            <div key={key} className="relative">
              {hasChildren && (
                <button type="button" aria-expanded={expanded}
                  aria-label={uiText(expanded ? "收起 {0}" : "展开 {0}", label)}
                  onClick={() => toggleLabelChildren(key)}
                  style={{ left: indent - 4 }}
                  className="absolute top-1 z-20 grid h-[22px] w-5 place-items-center rounded text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash-strong)]">
                  {chevron}
                </button>
              )}
            <ContextMenu.Root>
              <ContextMenu.Trigger asChild>
                <button
                  type="button"
                  onClick={() => void selectFolder("label", folder.id)}
                  data-drop-folder={folder.id}
                  data-drop-account={folder.accountId}
                  data-drop-name={folderPath(folder)}
                  style={{ paddingLeft: indent + (hasChildren || depth > 0 ? 18 : 0) }}
                  title={folderPath(folder)}
                  className={cn(
                    "relative z-10 w-full h-[30px] flex items-center gap-2.5 rounded-[8px] pl-[10px] pr-2 text-[12.5px] transition-colors duration-120 cursor-default",
                    active
                      ? "text-[var(--waftmail-ink)] font-medium"
                      : "text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)]",
                    DROP_HIGHLIGHT
                  )}
                >
                  {active && (
                    <motion.span
                      layoutId="waftmail-folder-pill"
                      transition={SPRING_SNAPPY}
                      className="absolute inset-0 -z-10 rounded-[8px] bg-[var(--waftmail-wash-strong)]"
                    />
                  )}
                  <Tag
                    className="w-3.5 h-3.5 shrink-0"
                    style={{
                      color: folder.color ?? "var(--waftmail-ink-3)",
                    }}
                  />
                  <span className="truncate flex-1 text-left">
                    {label}
                  </span>
                  {folder.unreadCount > 0 && (
                    <AnimatedNumber
                      value={folder.unreadCount}
                      className="text-[11px] text-[var(--waftmail-ink-3)]"
                    />
                  )}
                </button>
              </ContextMenu.Trigger>
              <ContextMenu.Portal>
                <ContextMenu.Content className="waftmail-context-content z-[200] w-48 rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-1.5 shadow-[var(--waftmail-modal-shadow)]">
                  <div className="px-2 py-1 text-[11px] text-[var(--waftmail-ink-3)]">
                    {uiText("选择标签颜色")}
                  </div>
                  <div className="flex items-center gap-1.5 px-2 py-1.5">
                    {LABEL_COLORS.map((c) => (
                      <button
                        key={c}
                        type="button"
                        onClick={() =>
                          void handleSetFolderColor(folder.id, c)
                        }
                        className="w-4 h-4 rounded-full border border-white/20 hover:scale-110 transition-transform"
                        title={c || uiText("默认")}
                        aria-label={c || uiText("默认")}
                        style={{ background: c || "var(--waftmail-ink-3)" }}
                      />
                    ))}
                  </div>
                  {(folder.isSystem || editable) && (
                    <ContextMenu.Separator className="my-1 h-px bg-[var(--waftmail-border)]" />
                  )}
                  {folder.isSystem && (
                    <ContextMenu.Item className={LABEL_MENU_ITEM} onSelect={() => void setLabelHidden(folder, true)}>
                      <EyeOff className="h-3.5 w-3.5" />
                      {uiText("隐藏标签")}
                    </ContextMenu.Item>
                  )}
                  {editable && (
                    <>
                      <ContextMenu.Item className={LABEL_MENU_ITEM} disabled={labelBusy}
                        onSelect={() => startRenameLabel(folder, account)}>
                        <Pencil className="h-3.5 w-3.5" />
                        {uiText("重命名")}
                      </ContextMenu.Item>
                      <ContextMenu.Item className={cn(LABEL_MENU_ITEM, "text-[var(--waftmail-red)]")}
                        disabled={labelBusy} onSelect={() => void deleteLabel(folder, account)}>
                        <Trash2 className="h-3.5 w-3.5" />
                        {uiText(usesGmailLabels(account) ? "删除标签" : "删除文件夹")}
                      </ContextMenu.Item>
                    </>
                  )}
                </ContextMenu.Content>
              </ContextMenu.Portal>
            </ContextMenu.Root>
            </div>
          );
        })}
      </div>
      {hiddenLabels.length > 0 && (
        <details className="group mt-1">
          <summary className="flex list-none items-center gap-2 rounded-lg px-2.5 py-1.5 text-[11px] text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] [&::-webkit-details-marker]:hidden">
            <ChevronRight className="h-3 w-3 group-open:rotate-90" />
            {uiText("已隐藏的标签")}
          </summary>
          {hiddenLabels.map((folder) => (
            <button key={folder.id} type="button" onClick={() => void setLabelHidden(folder, false)}
              aria-label={uiText("恢复显示 {0}", folder.name)}
              title={accounts.find((account) => account.id === folder.accountId)?.email}
              className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-[12.5px] text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)]">
              <Eye className="h-3.5 w-3.5 shrink-0" />
              <span className="truncate">{folder.name}</span>
            </button>
          ))}
        </details>
      )}
      </>
    );
  };

  return (
    <motion.aside
      data-tour="sidebar"
      initial={false}
      animate={{ width: sidebarCollapsed ? COLLAPSED_SIDEBAR_WIDTH : SIDEBAR_WIDTH }}
      transition={SPRING_GENTLE}
      className="shrink-0 h-full flex flex-col border-r border-[var(--waftmail-border)] bg-[var(--waftmail-sidebar)] overflow-hidden select-none"
    >
      <header
        data-tauri-drag-region
        data-collapsed={sidebarCollapsed}
        className="waftmail-sidebar-header grid shrink-0 px-2.5 pb-2"
      >
        <PressButton
          size="icon"
          tooltip={sidebarCollapsed ? uiText("展开侧栏") : uiText("收起侧栏")}
          aria-expanded={!sidebarCollapsed}
          onClick={toggleSidebar}
          className="waftmail-liquid-pill [grid-area:toggle] place-self-center w-8 h-8 p-0 hover:bg-[var(--waftmail-liquid-hover)]"
        >
          <PanelLeft className="w-[15px] h-[15px]" />
        </PressButton>
        <Popover.Root open={accountMenuOpen} onOpenChange={setAccountMenuOpen}>
          <Popover.Trigger asChild>
            <button
              type="button"
              aria-label={sidebarCollapsed ? (currentAccount ? mailboxName(currentAccount, settings.accountOrganization) : uiText("全部邮箱")) : undefined}
              className={cn(
                "[grid-area:account] self-center w-full min-w-0 flex items-center gap-2 rounded-[8px] py-1.5 text-left transition-colors duration-120 hover:bg-[var(--waftmail-wash)] press-scale cursor-default",
                sidebarCollapsed ? "justify-center px-0" : "px-2"
              )}
            >
              <span className="w-5 h-5 shrink-0 flex items-center justify-center">
                {currentAccount ? (
                  <AccountIcon account={currentAccount} size={17} />
                ) : (
                  <Layers className="w-[16px] h-[16px] text-[var(--waftmail-ink-2)]" />
                )}
              </span>

              <motion.div
                initial={false}
                animate={{
                  opacity: sidebarCollapsed ? 0 : 1,
                  x: sidebarCollapsed ? -6 : 0,
                }}
                transition={{ duration: 0.14, ease: EASE_APPLE }}
                className={cn(
                  "min-w-0 flex-1 flex items-center gap-1.5",
                  sidebarCollapsed && "hidden"
                )}
              >
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[13px] font-semibold text-[var(--waftmail-ink)] leading-tight">
                    {currentAccount ? mailboxName(currentAccount, settings.accountOrganization) : uiText("全部邮箱")}
                  </div>
                  <div className="truncate text-[10.5px] text-[var(--waftmail-ink-3)] leading-tight mt-0.5 tabular-nums">
                    {currentAccount
                      ? currentAccount.email
                      : uiText("{0} 个账号", accounts.length)}
                  </div>
                </div>
                <ChevronDown className="w-3.5 h-3.5 text-[var(--waftmail-ink-3)] shrink-0" />
              </motion.div>
            </button>
          </Popover.Trigger>

          <Popover.Portal>
            <Popover.Content
              align="start"
              sideOffset={6}
              className="waftmail-popover-content z-[150] w-64 max-h-[var(--radix-popover-content-available-height)] overflow-y-auto rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-1.5 shadow-[var(--waftmail-modal-shadow)]"
            >
              <button
                type="button"
                onClick={() => {
                  setAccountMenuOpen(false);
                  void selectAccount(null);
                }}
                className={cn(
                  "w-full flex items-center justify-between rounded-lg px-2.5 py-2 text-[12.5px] hover:bg-[var(--waftmail-wash)] cursor-default",
                  activeAccountId === null && "bg-[var(--waftmail-wash)] font-medium"
                )}
              >
                <span className="flex items-center gap-2.5">
                  <Layers className="w-4 h-4 text-[var(--waftmail-accent)]" />
                  <span>{uiText("全部邮箱（统一视图）")}</span>
                </span>
                {totalUnread > 0 && (
                  <span className="text-[11px] text-[var(--waftmail-ink-3)] tabular-nums">
                    {totalUnread}
                  </span>
                )}
              </button>

              <div className="my-1 h-px bg-[var(--waftmail-border)]" />

              {mailboxGroups(accounts, settings.accountOrganization).map(([group, members]) => (
                <div key={group}>
                  {group && <div className="truncate px-2.5 pb-0.5 pt-2 text-[10.5px] font-semibold text-[var(--waftmail-ink-3)]" title={group}>{group}</div>}
                  {members.map((acc) => {
                const isAccountSyncing = syncingIds.has(acc.id);
                return (
                  <button
                    key={acc.id}
                    type="button"
                    onClick={() => {
                      setAccountMenuOpen(false);
                      void selectAccount(acc.id);
                    }}
                    className={cn(
                      "w-full flex items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left hover:bg-[var(--waftmail-wash)] cursor-default",
                      activeAccountId === acc.id && "bg-[var(--waftmail-wash)]"
                    )}
                  >
                    <AccountIcon account={acc} size={16} />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate text-[12.5px] font-medium text-[var(--waftmail-ink)]">
                          {mailboxName(acc, settings.accountOrganization)}
                        </span>
                        {acc.needsReauth && (
                          <span className="w-1.5 h-1.5 rounded-full bg-[var(--waftmail-amber)] shrink-0" title={uiText("需要重新授权")} />
                        )}
                        {isAccountSyncing && (
                          <span className="w-1.5 h-1.5 rounded-full bg-[var(--waftmail-accent)] animate-pulse shrink-0" />
                        )}
                      </div>
                      <div className="truncate text-[11px] text-[var(--waftmail-ink-3)]">
                        {acc.email}
                      </div>
                    </div>
                    {activeAccountId === acc.id && (
                      <Check className="w-3.5 h-3.5 text-[var(--waftmail-accent)]" />
                    )}
                  </button>
                );
                  })}
                </div>
              ))}

              <div className="my-1 h-px bg-[var(--waftmail-border)]" />

              <button
                type="button"
                onClick={() => {
                  setAccountMenuOpen(false);
                  setAddAccountOpen(true);
                }}
                className="w-full flex items-center gap-2 rounded-lg px-2.5 py-2 text-[12.5px] font-medium text-[var(--waftmail-accent-text)] hover:bg-[var(--waftmail-accent-soft)] cursor-default"
              >
                <Plus className="w-4 h-4" />
                <span>{uiText("添加邮箱账号…")}</span>
              </button>
            </Popover.Content>
          </Popover.Portal>
        </Popover.Root>
      </header>

      {/* Primary Navigation: System Folders on Fixed Left Axis */}
      <nav className="flex-1 overflow-y-auto waftmail-scroll px-2.5 pb-3 space-y-0.5">
        {sidebarCollapsed && (
          <button
            type="button"
            onClick={() => openCompose()}
            title={uiText("写邮件 (C)")}
            className="w-full h-[30px] flex items-center justify-center rounded-[7px] text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)] hover:bg-[var(--waftmail-wash)] press-scale cursor-default mb-1"
          >
            <SquarePen className="w-[15px] h-[15px] shrink-0" />
          </button>
        )}

        {SYSTEM_FOLDERS.map((item) => {
          const Icon = item.icon;
          // Going through the inbox one message at a time still counts as being in the inbox.
          const active = !showTodos && activeFolderRole === item.role && activeFolderId === null;
          const count = item.counted ? countForRole(item.role) : 0;

          return (
            <Fragment key={item.role}>
              {"startsGroup" in item && (
                <button type="button" onClick={() => setViewMode("todos")}
                  aria-label={uiText("待办事项")} title={sidebarCollapsed ? uiText("待办事项") : undefined}
                  aria-current={showTodos ? "page" : undefined}
                  className={cn(
                    "relative z-10 flex h-[30px] w-full cursor-default items-center gap-2.5 rounded-[7px] text-[12.5px] press-scale",
                    showTodos ? "font-medium text-[var(--waftmail-ink)]" : "text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)]",
                    sidebarCollapsed ? "justify-center" : "pl-[10px] pr-2",
                  )}>
                  {showTodos && (
                    <motion.span layoutId="waftmail-folder-pill" transition={SPRING_SNAPPY}
                      className="absolute inset-0 -z-10 rounded-[7px] bg-[var(--waftmail-wash-strong)] shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]" />
                  )}
                  <ListTodo className={cn("h-[15px] w-[15px] shrink-0", !showTodos && "text-[var(--waftmail-ink-3)]")} />
                  {!sidebarCollapsed && uiText("待办事项")}
                </button>
              )}
              {"startsGroup" in item && (
                <div className="my-1.5 h-px bg-[var(--waftmail-border-subtle)] mx-1" />
              )}
              <button
                type="button"
                onClick={() => void selectFolder(item.role, null)}
                title={sidebarCollapsed ? uiText(item.label) : undefined}
                data-drop-role={DROP_ROLES.has(item.role) ? item.role : undefined}
                className={cn(
                  "relative z-10 w-full h-[30px] flex items-center gap-2.5 rounded-[7px] text-[12.5px] transition-colors duration-120 press-scale cursor-default",
                  sidebarCollapsed ? "justify-center px-0" : "pl-[10px] pr-2",
                  active
                    ? "text-[var(--waftmail-ink)] font-medium"
                    : "text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)]",
                  DROP_HIGHLIGHT
                )}
              >
                {active && (
                  <motion.span
                    layoutId="waftmail-folder-pill"
                    transition={SPRING_SNAPPY}
                    className="absolute inset-0 -z-10 rounded-[7px] bg-[var(--waftmail-wash-strong)] shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
                  />
                )}
                <Icon
                  className={cn(
                    "w-[15px] h-[15px] shrink-0 transition-colors",
                    active
                      ? "text-[var(--waftmail-ink)]"
                      : "text-[var(--waftmail-ink-3)]"
                  )}
                />
                {!sidebarCollapsed && (
                  <>
                    <span className="truncate flex-1 text-left">{uiText(item.label)}</span>
                    {count > 0 && (
                      <AnimatedNumber
                        value={count}
                        className="text-[11px] font-medium text-[var(--waftmail-ink-3)]"
                      />
                    )}
                  </>
                )}
              </button>
            </Fragment>
          );
        })}

        {labelFolders.length > 0 && !sidebarCollapsed && (
          <div className="pt-3.5">
            {unifiedLabels ? (
              <details className="group/folders">
                <summary className="flex list-none items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] [&::-webkit-details-marker]:hidden">
                  <ChevronRight className="size-3 shrink-0 group-open/folders:rotate-90" aria-hidden="true" />
                  {uiText("文件夹 / 标签")}
                </summary>
                {accounts.map((account) => {
                  const owned = labelFoldersByAccount.get(account.id);
                  return owned ? (
                    <details key={account.id} data-folder-owner={account.id} className="group/mailbox">
                      <summary title={account.email} className="flex list-none items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] [&::-webkit-details-marker]:hidden">
                        <ChevronRight className="size-3 shrink-0 group-open/mailbox:rotate-90" aria-hidden="true" />
                        <AccountIcon account={account} size={14} />
                        <span className="min-w-0 flex-1 truncate">{mailboxName(account, settings.accountOrganization)}</span>
                      </summary>
                      <div className="ml-3 border-l border-[var(--waftmail-border)] pl-1">
                        {renderLabelList(owned)}
                      </div>
                    </details>
                  ) : null;
                })}
              </details>
            ) : (
              <>
                <div className="px-2.5 pb-1 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--waftmail-ink-3)]">
                  {uiText("文件夹 / 标签")}
                </div>
                {renderLabelList(labelFolders)}
              </>
            )}
          </div>
        )}
      </nav>

      <DesktopUpdateCard updater={updater} collapsed={sidebarCollapsed} />

      {/* Quiet 40px Footer Strip */}
      <div className="h-10 shrink-0 px-2.5 border-t border-[var(--waftmail-border)] flex items-center justify-between gap-1">
        {!sidebarCollapsed ? (
          <>
            <button
              type="button"
              data-tour="add-account"
              onClick={() => setAddAccountOpen(true)}
              className="flex min-w-0 items-center gap-1 rounded-lg px-1.5 py-1 text-[11.5px] font-medium text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)] press-scale cursor-default"
            >
              <Plus className="w-3.5 h-3.5 shrink-0 text-[var(--waftmail-ink-3)]" />
              <span className="truncate">{uiText("添加邮箱")}</span>
            </button>
            <div className="flex shrink-0 items-center gap-0.5">
              <PressButton size="icon" tooltip={uiText("切换主题")} onClick={cycleTheme}>
                <AnimatePresence mode="wait" initial={false}>
                  <motion.span
                    key={settings.theme}
                    initial={{ opacity: 0, rotate: -25, scale: 0.75 }}
                    animate={{ opacity: 1, rotate: 0, scale: 1 }}
                    exit={{ opacity: 0, rotate: 25, scale: 0.75 }}
                    transition={{ duration: 0.14, ease: EASE_APPLE }}
                    className="inline-flex"
                  >
                    {settings.theme === "light" ? (
                      <Sun className="w-3.5 h-3.5" />
                    ) : settings.theme === "dark" ? (
                      <Moon className="w-3.5 h-3.5" />
                    ) : (
                      <Monitor className="w-3.5 h-3.5" />
                    )}
                  </motion.span>
                </AnimatePresence>
              </PressButton>
              <PressButton
                size="icon"
                tooltip={uiText("设置")}
                shortcut={PRIMARY_MODIFIER + ","}
                onClick={() => setSettingsOpen(true)}
              >
                <Settings className="w-3.5 h-3.5" />
              </PressButton>
            </div>
          </>
        ) : (
          <div className="w-full flex items-center justify-center">
            <PressButton
              size="icon"
              tooltip={uiText("设置")}
              shortcut={PRIMARY_MODIFIER + ","}
              onClick={() => setSettingsOpen(true)}
            >
              <Settings className="w-4 h-4" />
            </PressButton>
          </div>
        )}
      </div>
      <ModalDialog
        open={editingLabel !== null}
        onOpenChange={(open) => { if (!open && !labelBusy) setEditingLabel(null); }}
        label={uiText("重命名")}
        backdropClassName="z-[210] bg-black/30"
        panelClassName="w-full max-w-[380px] rounded-2xl border border-[var(--waftmail-border)] bg-[var(--waftmail-surface-elevated)] p-5 shadow-[var(--waftmail-modal-shadow)]"
      >
        <form onSubmit={(event) => { event.preventDefault(); void renameLabel(); }}>
          <h2 className="text-base font-semibold">{uiText("重命名")}</h2>
          <label className="mb-1 mt-3 block text-xs text-[var(--waftmail-ink-2)]" htmlFor="label-rename-input">
            {uiText("新名称")}
          </label>
          <input id="label-rename-input" value={labelName} readOnly={labelBusy}
            onChange={(event) => setLabelName(event.target.value)}
            onFocus={(event) => event.currentTarget.select()}
            aria-invalid={Boolean(labelError)}
            aria-describedby={labelError ? "label-rename-error" : undefined}
            className="h-9 w-full rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-3 text-sm outline-none focus:border-[var(--waftmail-accent)]"
          />
          {labelError && <p id="label-rename-error" role="alert" className="mt-2 text-xs text-[var(--waftmail-red)]">{labelError}</p>}
          <div className="mt-4 flex justify-end gap-2 text-sm">
            <button type="button" onClick={() => setEditingLabel(null)} disabled={labelBusy}
              className="rounded-lg border border-[var(--waftmail-border)] px-3 py-1.5 disabled:opacity-50">
              {uiText("取消")}
            </button>
            <button type="submit" disabled={labelBusy || !labelName.trim()}
              className="rounded-lg bg-[var(--waftmail-wash)] px-3 py-1.5 font-medium disabled:opacity-50">
              {uiText(labelBusy ? "保存中…" : "保存")}
            </button>
          </div>
        </form>
      </ModalDialog>
    </motion.aside>
  );
}
