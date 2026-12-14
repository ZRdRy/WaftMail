import { useRef, useState } from "react";
import { ExternalLink, Eye, EyeOff, Loader2 } from "lucide-react";
import { toast } from "sonner";
import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { PressButton } from "@/components/motion/PressButton";
import { useWaftmailSelect } from "@/store/useWaftmailStore";
import { passwordHelpUrl } from "@/lib/passwordHelp";
import { api } from "@/lib/tauri";
import { cn } from "@/lib/cn";
import type { Account } from "@/types/mail";
import { MACHINE_TEXT } from "@/lib/machineText";

/**
 * Replaces the password or authorization code of an account the server stopped accepting.
 * Waft tries the new one before saving it; the account then syncs again on its own.
 */
export function AccountPasswordForm({
  account,
  onDone,
  onCancel,
  className,
}: {
  account: Account;
  onDone: () => void;
  onCancel: () => void;
  className?: string;
}) {
  useUiLanguage();
  const { presets, refreshAll } = useWaftmailSelect("presets", "refreshAll");
  const [password, setPassword] = useState("");
  const [visible, setVisible] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  // The provider's own words on which password it wants (an app password, an authorization
  // code…). The custom server hint is about finding servers, which is not the question here.
  const hint =
    account.provider === "customImap"
      ? null
      : presets.find((preset) => preset.id === account.provider)?.authHint;
  const helpUrl = passwordHelpUrl(account.provider);
  const label =
    account.provider === "gmail" ? uiText("应用专用密码") : uiText("密码 / 授权码 / App 专用密码");
  const ready = password.trim() !== "" && !saving;

  const submit = async () => {
    if (!ready) return;
    setSaving(true);
    setError(null);
    try {
      await api.updateAccountPassword(account.id, password);
      toast.success(uiText("已更新 {0} 的密码，正在同步", account.email));
      onDone();
      void refreshAll().catch(() => {});
    } catch (e) {
      setError(uiDiagnostic(e));
      setSaving(false);
      // Ready for another try: typing replaces what the server refused.
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  };

  return (
    <form
      className={cn("space-y-1.5", className)}
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      {account.needsReauth && !account.lastSyncedAt && (
        <p className="break-words text-[11px] leading-relaxed text-[var(--waftmail-ink-3)]">
          {account.serverConfig.receiveOnly
            ? `${uiText("仅收信")} · ${account.serverConfig.pop3?.host ?? account.serverConfig.imapHost}`
            : uiText(
              "收件服务器 {0} · 发件服务器 {1}",
              account.serverConfig.pop3?.host ?? account.serverConfig.imapHost,
              account.serverConfig.smtpHost,
            )}
        </p>
      )}
      {hint && (
        <p className="text-[11px] leading-relaxed text-[var(--waftmail-ink-3)]">
          {uiText(hint)}
          {helpUrl && (
            <button
              type="button"
              onClick={() =>
                void api.openExternalUrl(helpUrl).catch((e) => toast.error(uiDiagnostic(e)))
              }
              className="ml-1 inline-flex items-center gap-0.5 font-medium text-[var(--waftmail-accent-text)] hover:underline cursor-default"
            >
              {uiText("查看官方授权码获取入口")}
              <ExternalLink aria-hidden="true" className="size-3 shrink-0" />
            </button>
          )}
        </p>
      )}
      <div className="flex items-center gap-1.5">
        <div className="relative min-w-0 flex-1">
          <input {...MACHINE_TEXT}
            ref={inputRef}
            autoFocus
            type={visible ? "text" : "password"}
            value={password}
            // Read-only rather than disabled while checking, so the field keeps the focus.
            readOnly={saving}
            onChange={(event) => {
              setPassword(event.target.value);
              setError(null);
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                onCancel();
              }
            }}
            aria-label={label}
            aria-invalid={error ? true : undefined}
            placeholder={label}
            autoComplete="off"
            spellCheck={false}
            className="h-7 w-full rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] pl-2.5 pr-8 text-[12px] text-[var(--waftmail-ink)] outline-none placeholder:text-[var(--waftmail-ink-3)] focus:border-[var(--waftmail-accent)] read-only:opacity-60"
          />
          <button
            type="button"
            aria-label={visible ? uiText("隐藏密码") : uiText("显示密码")}
            onClick={() => setVisible((shown) => !shown)}
            className="absolute inset-y-0 right-0 grid w-7 place-items-center rounded-r-lg text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] cursor-default"
          >
            {visible ? (
              <EyeOff aria-hidden="true" className="size-3.5" />
            ) : (
              <Eye aria-hidden="true" className="size-3.5" />
            )}
          </button>
        </div>
        <PressButton type="submit" variant="primary" size="sm" disabled={!ready} className="shrink-0">
          {saving && <Loader2 aria-hidden="true" className="size-3.5 animate-spin" />}
          {saving ? uiText("验证中…") : uiText("验证并保存")}
        </PressButton>
      </div>
      {error && (
        <p role="alert" className="break-words text-[11px] leading-relaxed text-[var(--waftmail-red)]">
          {error}
        </p>
      )}
    </form>
  );
}
