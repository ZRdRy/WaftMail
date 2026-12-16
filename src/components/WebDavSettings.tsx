import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight, Cloud, ExternalLink, Loader2, ShieldCheck } from "lucide-react";
import { PressButton } from "@/components/motion/PressButton";
import { SettingsCard } from "@/components/SettingsRows";
import { WebDavCredentialSettings } from "./WebDavCredentialSettings";
import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { api } from "@/lib/tauri";
import type { WebDavCertificate, WebDavChoice, WebDavPreview, WebDavSetup, WebDavStatus, WebDavVersion } from "@/types/mail";
import { MACHINE_TEXT } from "@/lib/machineText";

const EMPTY_SETUP: WebDavSetup = { url: "", username: "", password: "", passphrase: "" };
const INPUT_CLASS = "h-8 w-full min-w-0 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-settings-bg)] px-2.5 text-[12px] outline-none focus:border-[var(--waftmail-accent)]";
// Answers from the app that this card meets with its own controls instead of plain text.
const UNTRUSTED_CERTIFICATE = "这台设备使用自己签发的证书，需要确认后才能连接";
const LOCAL_NETWORK_DENIED = "macOS 未允许 Waft 访问本地网络。请在“隐私与安全性 › 本地网络”中打开 Waft";

function message(reason: unknown) {
  return reason instanceof Error ? reason.message : String(reason);
}

function OpenLocalNetworkSettings({ onError }: { onError: (reason: unknown) => void }) {
  return (
    <PressButton className="-ml-2 h-6 px-2 text-[11px]"
      onClick={() => void api.openLocalNetworkSettings().catch(onError)}>
      {uiText("打开隐私与安全性")}
      <ExternalLink className="size-3 shrink-0" aria-hidden />
    </PressButton>
  );
}

/** A self-made certificate from a device on the person's network, shown once before trusting it. */
function CertificateReview({ certificate, busy, onTrust, onCancel }: {
  certificate: WebDavCertificate;
  busy: boolean;
  onTrust: () => void;
  onCancel: () => void;
}) {
  const locale = useUiLanguage();
  const pairs = certificate.fingerprint.toUpperCase().match(/../g) ?? [];
  return (
    <div role="group" aria-label={uiText("确认这台设备的证书")}
      className="space-y-2.5 rounded-lg border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-wash)] p-3">
      <div className="flex items-start gap-2">
        <ShieldCheck className="mt-px size-4 shrink-0 text-[var(--waftmail-accent)]" aria-hidden />
        <div className="min-w-0 space-y-1">
          <h4 className="text-[12px] font-semibold leading-snug">{uiText("确认这台设备的证书")}</h4>
          <p className="break-words text-[11px] leading-snug text-[var(--waftmail-ink-2)]">
            {uiText("{0} 使用自己签发的证书，Waft 无法自动核实。如果这是你自己的 NAS，信任后 Waft 只接受这一张证书；证书一变就停止同步。", certificate.host)}
          </p>
        </div>
      </div>
      <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 pl-6 text-[11px] leading-snug">
        {certificate.name && <>
          <dt className="text-[var(--waftmail-ink-3)]">{uiText("名称")}</dt>
          <dd className="min-w-0 break-words">{certificate.name}</dd>
        </>}
        {certificate.expires !== null && <>
          <dt className="text-[var(--waftmail-ink-3)]">{uiText("有效期至")}</dt>
          <dd>{new Intl.DateTimeFormat(locale, { dateStyle: "medium" }).format(certificate.expires)}</dd>
        </>}
        <dt className="text-[var(--waftmail-ink-3)]">SHA-256</dt>
        <dd className="min-w-0 font-mono text-[10.5px] leading-relaxed text-[var(--waftmail-ink-2)]" data-fingerprint={certificate.fingerprint}>
          {pairs.join(" ")}
        </dd>
      </dl>
      <div className="flex flex-wrap justify-end gap-1.5">
        <PressButton disabled={busy} onClick={onCancel}>{uiText("取消")}</PressButton>
        <PressButton variant="primary" disabled={busy} onClick={onTrust}>
          {busy ? <Loader2 className="size-3.5 animate-spin" aria-hidden /> : <ShieldCheck className="size-3.5" aria-hidden />}
          {uiText("信任并连接")}
        </PressButton>
      </div>
    </div>
  );
}

function VersionChoice({ id, side, value, selected, onChange }: {
  id: string;
  side: WebDavChoice;
  value: WebDavVersion | null;
  selected: boolean;
  onChange: () => void;
}) {
  return (
    <label className="min-w-0 cursor-pointer rounded-lg border border-[var(--waftmail-border-subtle)] p-2 has-[:checked]:border-[var(--waftmail-accent)] has-[:checked]:bg-[var(--waftmail-wash)]">
      <span className="flex items-center gap-1.5 text-[12px] font-medium">
        <input type="radio" name={id} checked={selected} onChange={onChange} className="accent-[var(--waftmail-accent)]" />
        {side === "local" ? uiText("保留本机") : uiText("保留网盘")}
      </span>
      <span className="mt-1 flex min-w-0 items-center gap-1.5 break-words text-[11px] text-[var(--waftmail-ink-2)]">
        {value && <span title={value.color} aria-hidden className="size-2 shrink-0 rounded-full" style={{ backgroundColor: value.color }} />}
        <span className="min-w-0">{value ? [value.displayName, value.alias, value.group].filter(Boolean).join(" · ") : uiText("停止共享此账号")}</span>
      </span>
      {value && (
        <span className="mt-0.5 block break-all text-[10.5px] text-[var(--waftmail-ink-2)]">
          {value.incoming && <span className="block">{value.incoming}</span>}
          {value.outgoing && <span className="block">{value.outgoing}</span>}
          {value.signature && <span className="mt-0.5 block truncate" title={value.signature}>{value.signature}</span>}
        </span>
      )}
    </label>
  );
}

export function WebDavSettings() {
  const locale = useUiLanguage();
  const [status, setStatus] = useState<WebDavStatus | null>(null);
  const [setup, setSetup] = useState(EMPTY_SETUP);
  const [expanded, setExpanded] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);
  const [preview, setPreview] = useState<WebDavPreview | null>(null);
  const [choices, setChoices] = useState<Record<string, WebDavChoice>>({});
  const [busy, setBusy] = useState(false);
  // The app's own message; it is translated where it is shown.
  const [error, setError] = useState<string | null>(null);
  const [certificate, setCertificate] = useState<WebDavCertificate | null>(null);
  const [trusted, setTrusted] = useState<{ url: string; fingerprint: string } | null>(null);
  const [askingMac, setAskingMac] = useState(false);
  const mounted = useRef(false);
  const previewToken = useRef<string | null>(null);
  const setupActions = useRef<HTMLDivElement>(null);
  const urlInput = useRef<HTMLInputElement>(null);

  async function loadStatus() {
    const saved = await api.webdavStatus();
    if (mounted.current) setStatus(saved);
  }

  useEffect(() => {
    mounted.current = true;
    const refresh = () => void loadStatus().catch((reason) => {
      if (mounted.current) setError(message(reason));
    });
    refresh();
    const listener = api.onAccountSyncChanged(refresh);
    const asking = api.onLocalNetworkWaiting((waiting) => {
      if (mounted.current) setAskingMac(waiting);
    });
    return () => {
      mounted.current = false;
      void listener.then((unlisten) => unlisten()).catch(() => {});
      void asking.then((unlisten) => unlisten()).catch(() => {});
      const token = previewToken.current;
      if (token) void api.cancelWebdavPreview(token).catch(() => {});
    };
  }, []);

  function openPreview(next: WebDavPreview) {
    if (!mounted.current) {
      void api.cancelWebdavPreview(next.token).catch(() => {});
      return;
    }
    previewToken.current = next.token;
    setChoices({});
    setPreview(next);
  }

  function closePreview() {
    const token = previewToken.current;
    previewToken.current = null;
    if (token) void api.cancelWebdavPreview(token).catch(() => {});
    setPreview(null);
  }

  async function perform(action: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (reason) {
      if (mounted.current) setError(message(reason));
    } finally {
      if (mounted.current) {
        setBusy(false);
        setAskingMac(false);
      }
    }
  }

  // A device on the person's network with a certificate it made itself is shown for review
  // instead of failing; once trusted, that certificate goes with every later attempt.
  async function connect(request: WebDavSetup) {
    try {
      const next = await api.previewWebdavSync(request);
      setCertificate(null);
      openPreview(next);
    } catch (reason) {
      if (message(reason) !== UNTRUSTED_CERTIFICATE || request.certificate) throw reason;
      const found = await api.inspectWebdavCertificate(request.url);
      if (mounted.current) setCertificate(found);
    }
  }

  const certificateFor = (url: string) => trusted?.url === url ? trusted.fingerprint : undefined;

  const connected = !!status?.url;
  const showSetup = expanded && !connected && !preview;
  useLayoutEffect(() => {
    if (!showSetup) return;
    const actions = setupActions.current;
    if (!actions) return;
    const pane = actions.closest<HTMLElement>(".waftmail-scroll");
    if (!pane) {
      actions.scrollIntoView({ block: "nearest", behavior: "instant" });
      return;
    }
    // The viewport can settle after the first paint. Watch the action row
    // itself so a late resize or scroll adjustment cannot hide the submit button.
    const reveal = () => {
      const bounds = pane.getBoundingClientRect();
      const row = actions.getBoundingClientRect();
      if (row.bottom > bounds.bottom) {
        const margin = parseFloat(getComputedStyle(actions).scrollMarginBottom) || 0;
        pane.scrollTop += Math.ceil(row.bottom - bounds.bottom + margin);
      } else if (row.top < bounds.top) {
        pane.scrollTop -= Math.ceil(bounds.top - row.top);
      }
    };
    reveal();
    const userInput = new AbortController();
    const observer = new IntersectionObserver(() => {
      if (!userInput.signal.aborted) reveal();
    }, { root: pane, threshold: [0, 1] });
    observer.observe(actions);

    // Scrollbars, touch, keyboard navigation and field focus take priority.
    const stop = () => {
      observer.disconnect();
      userInput.abort();
    };
    for (const event of ["wheel", "pointerdown", "touchstart", "keydown", "focusin", "click"]) {
      pane.addEventListener(event, stop, { capture: true, passive: true, signal: userInput.signal });
    }
    return stop;
  }, [showSetup]);

  const note = connected && status.lastSyncedAt
    ? uiText("{0} 个邮箱 · 同步于 {1}", status.accountCount, new Intl.DateTimeFormat(locale, {
        dateStyle: "short", timeStyle: "short",
      }).format(status.lastSyncedAt))
    : uiText("加密同步邮箱账号配置。");
  const issueSource = error || (!preview && status?.issue) || null;
  const issue = issueSource && uiDiagnostic(issueSource);
  const showError = (reason: unknown) => setError(message(reason));
  const waitingForChoice = preview?.items.some((item) => item.action === "conflict" && !choices[item.id]);
  const services = [
    {
      name: uiText("坚果云"), url: "https://dav.jianguoyun.com/dav/WaftMail/",
      guide: "https://help.jianguoyun.com/?p=2064", hasPreset: true,
    },
    {
      name: "Koofr", url: "https://app.koofr.net/dav/Koofr/WaftMail/",
      guide: "https://koofr.eu/help/koofr_with_webdav/how-do-i-connect-a-service-to-koofr-through-webdav/", hasPreset: true,
    },
    {
      name: "Nextcloud", url: "https://cloud.example.com/remote.php/dav/files/USERNAME/WaftMail/",
      guide: "https://docs.nextcloud.com/server/stable/user_manual/en/files/access_webdav.html",
    },
    {
      name: uiText("群晖 NAS"), url: "https://nas.example.com:5006/WaftMail/",
      guide: "https://kb.synology.com/en-global/DSM/tutorial/How_to_access_files_on_Synology_NAS_with_WebDAV",
    },
  ];
  const labels = {
    upload: uiText("上传配置"),
    import: uiText("添加 · 待登录"),
    update: uiText("更新资料"),
    stopSharing: uiText("停止共享"),
    conflict: uiText("选择保留的版本"),
  };

  return (
    <section aria-label={uiText("WebDAV 同步")}>
      <SettingsCard>
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-2 px-4 py-3">
          <div className="min-w-0 flex-1 basis-40" title={status?.url ?? undefined}>
            <h3 className="text-[13px] font-medium leading-snug">{uiText("WebDAV 同步")}</h3>
            <p className="mt-0.5 text-[11px] leading-snug text-[var(--waftmail-ink-2)]">{note}</p>
          </div>
          {connected ? (
            <div className="ml-auto flex flex-wrap justify-end gap-1">
              <PressButton className="rounded-full" disabled={busy || !!preview || disconnecting} onClick={() => setDisconnecting(true)}>
                {uiText("断开连接")}
              </PressButton>
              <PressButton variant="subtle" className="rounded-full" disabled={busy || !!preview || disconnecting} onClick={() => void perform(async () => {
                const result = await api.syncWebdavAccounts();
                if (result) openPreview(result);
                await loadStatus();
              })}>
                {busy && !preview && <Loader2 className="size-3.5 animate-spin" aria-hidden />}
                {uiText("立即同步")}
              </PressButton>
            </div>
          ) : (
            <PressButton variant="subtle" className="group ml-auto shrink-0 rounded-full px-3"
              disabled={!status || busy || !!preview} aria-expanded={expanded}
              aria-label={expanded ? uiText("收起") : uiText("连接 WebDAV")}
              onClick={() => { setExpanded(!expanded); setError(null); setCertificate(null); }}>
              {expanded ? uiText("收起") : uiText("连接")}
              <ChevronDown className="size-3 shrink-0 group-aria-expanded:rotate-180" aria-hidden />
            </PressButton>
          )}
        </div>

        {connected && <div hidden={!!preview || disconnecting}><WebDavCredentialSettings /></div>}

        {askingMac && busy && (
          <div role="status" className="flex items-start gap-2 px-4 py-2.5">
            <Loader2 className="mt-px size-3.5 shrink-0 animate-spin text-[var(--waftmail-accent)]" aria-hidden />
            <div className="min-w-0 space-y-1.5">
              <p className="text-[11.5px] font-medium leading-snug">{uiText("等待 macOS 允许访问本地网络")}</p>
              <p className="text-[11px] leading-snug text-[var(--waftmail-ink-2)]">
                {uiText("在系统提示中点「允许」，Waft 会接着连接。没看到提示时，到“隐私与安全性 › 本地网络”中打开 Waft。")}
              </p>
              <OpenLocalNetworkSettings onError={showError} />
            </div>
          </div>
        )}

        {issue && !(askingMac && busy) && (
          issueSource === LOCAL_NETWORK_DENIED ? (
            <div className="space-y-1.5 px-4 py-2.5">
              <p role="alert" className="break-words text-[11.5px] text-[var(--waftmail-amber)]">{issue}</p>
              <OpenLocalNetworkSettings onError={showError} />
            </div>
          ) : (
            <p role="alert" className="break-words px-4 py-2.5 text-[11.5px] text-[var(--waftmail-amber)]">{issue}</p>
          )
        )}

        {showSetup && (
          <form className="space-y-2.5 px-4 py-3" onSubmit={(event) => {
            event.preventDefault();
            void perform(() => connect({ ...setup, certificate: certificateFor(setup.url) }));
          }}>
            <details className="group rounded-lg border border-[var(--waftmail-border-subtle)]">
              <summary className="flex list-none items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-[11.5px] font-medium text-[var(--waftmail-ink-2)] hover:bg-[var(--waftmail-wash)] focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--waftmail-accent)] [&::-webkit-details-marker]:hidden">
                <ChevronRight className="size-3 shrink-0 group-open:rotate-90" aria-hidden />
                {uiText("常用 WebDAV 服务")}
              </summary>
              <div className="border-t border-[var(--waftmail-border-subtle)] px-2.5 pb-0.5 pt-2">
                <p className="text-[11px] leading-snug text-[var(--waftmail-ink-2)]">
                  {uiText("先在网盘创建私有文件夹，例如 WaftMail。")}
                </p>
                <ul className="mt-0.5 divide-y divide-[var(--waftmail-border-subtle)]">
                  {services.map(({ name, url, guide, hasPreset }) => (
                    <li key={name} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 py-1.5">
                      <span className="text-[11.5px] font-medium">{name}</span>
                      <div className="flex justify-end gap-0.5">
                        {hasPreset && (
                          <PressButton variant="subtle" className="h-6 px-2 text-[11px]" aria-label={name + " · " + uiText("填入地址")}
                            disabled={busy || !!setup.username || !!setup.password}
                            onClick={() => {
                              setSetup({ ...setup, url });
                              urlInput.current?.focus();
                            }}>
                            {uiText("填入地址")}
                          </PressButton>
                        )}
                        <PressButton className="h-6 px-2 text-[11px]" aria-label={name + " · " + uiText("配置指南")}
                          onClick={() => void api.openExternalUrl(guide).catch(showError)}>
                          {uiText("配置指南")}
                          <ExternalLink className="size-3 shrink-0" aria-hidden />
                        </PressButton>
                      </div>
                      <code className="col-span-2 block break-words text-[10.5px] leading-snug text-[var(--waftmail-ink-2)]">{url}</code>
                    </li>
                  ))}
                </ul>
              </div>
            </details>
            <label className="block space-y-1 text-[11.5px] font-medium">
              <span>{uiText("WebDAV 文件夹地址")}</span>
              <input {...MACHINE_TEXT} required autoComplete="off" type="url" maxLength={2048} placeholder="https://" className={INPUT_CLASS}
                ref={urlInput} value={setup.url} onChange={(event) => {
                  setSetup({ ...setup, url: event.target.value });
                  setCertificate(null);
                }} readOnly={busy} />
            </label>
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <label className="space-y-1 text-[11.5px] font-medium">
                <span>{uiText("WebDAV 用户名")}</span>
                <input {...MACHINE_TEXT} required autoComplete="off" maxLength={256} className={INPUT_CLASS}
                  value={setup.username} onChange={(event) => setSetup({ ...setup, username: event.target.value })} readOnly={busy} />
              </label>
              <label className="space-y-1 text-[11.5px] font-medium">
                <span>{uiText("WebDAV 应用密码")}</span>
                <input required type="password" autoComplete="new-password" maxLength={1024} className={INPUT_CLASS}
                  value={setup.password} onChange={(event) => setSetup({ ...setup, password: event.target.value })} readOnly={busy} />
              </label>
            </div>
            <label className="block space-y-1 text-[11.5px] font-medium">
              <span>{uiText("同步密码")}</span>
              <input required type="password" autoComplete="new-password" minLength={12} maxLength={1024} className={INPUT_CLASS}
                value={setup.passphrase} onChange={(event) => setSetup({ ...setup, passphrase: event.target.value })} readOnly={busy} />
              <span className="block font-normal leading-snug text-[var(--waftmail-ink-3)]">
                {uiText("至少 12 个字符。其他设备用同一个同步密码解密。")}
              </span>
            </label>
            <div ref={setupActions} className="flex justify-end scroll-mb-6">
              {certificate ? (
                <div className="min-w-0 flex-1">
                  <CertificateReview certificate={certificate} busy={busy}
                    onCancel={() => setCertificate(null)}
                    onTrust={() => {
                      const choice = { url: setup.url, fingerprint: certificate.fingerprint };
                      setTrusted(choice);
                      void perform(() => connect({ ...setup, certificate: choice.fingerprint }));
                    }} />
                </div>
              ) : (
                <PressButton type="submit" variant="primary" disabled={busy}>
                  {busy ? <Loader2 className="size-3.5 animate-spin" aria-hidden /> : <Cloud className="size-3.5" aria-hidden />}
                  {uiText("连接并预览")}
                </PressButton>
              )}
            </div>
          </form>
        )}

        {preview && (
          <div className="space-y-2.5 px-4 py-3">
            <h4 className="text-[12px] font-semibold">{uiText("同步预览")}</h4>
            {preview.items.length ? (
              <ul className="max-h-60 divide-y divide-[var(--waftmail-border-subtle)] overflow-y-auto overscroll-contain">
                {preview.items.map((item) => (
                  <li key={item.id} className="space-y-1.5 py-2 first:pt-0 last:pb-0">
                    <div className="flex flex-wrap items-baseline justify-between gap-x-2">
                      <span className="min-w-0 break-all text-[12px] font-medium">{item.email}</span>
                      <span className="text-[11px] text-[var(--waftmail-ink-3)]">{labels[item.action]}</span>
                    </div>
                    {item.keepLocalServer && <p className="text-[11px] text-[var(--waftmail-ink-3)]">{uiText("保留本机收发服务器")}</p>}
                    {item.action === "conflict" && (
                      <fieldset className="grid min-w-0 grid-cols-2 gap-2" aria-label={item.email} disabled={busy}>
                        <VersionChoice id={item.id} side="local" value={item.local} selected={choices[item.id] === "local"} onChange={() => setChoices({ ...choices, [item.id]: "local" })} />
                        <VersionChoice id={item.id} side="cloud" value={item.cloud} selected={choices[item.id] === "cloud"} onChange={() => setChoices({ ...choices, [item.id]: "cloud" })} />
                      </fieldset>
                    )}
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-[11.5px] text-[var(--waftmail-ink-3)]">{uiText("邮箱配置已一致")}</p>
            )}
            <div className="flex flex-wrap justify-end gap-1.5">
              <PressButton disabled={busy} onClick={closePreview}>{uiText("取消")}</PressButton>
              <PressButton variant="primary" disabled={busy || waitingForChoice} onClick={() => void perform(async () => {
                try {
                  await api.confirmWebdavSync(preview.token, choices);
                  setSetup(EMPTY_SETUP);
                  setExpanded(false);
                  await loadStatus();
                } finally {
                  closePreview();
                }
              })}>
                {busy && <Loader2 className="size-3.5 animate-spin" aria-hidden />}
                {connected ? uiText("应用同步") : uiText("开始同步")}
              </PressButton>
            </div>
          </div>
        )}

        {disconnecting && (
          <div className="space-y-2 px-4 py-3">
            <p className="text-[11.5px] text-[var(--waftmail-ink-2)]">{uiText("断开后停止同步，本机邮箱与网盘加密文件会保留。")}</p>
            <div className="flex justify-end gap-1.5">
              <PressButton disabled={busy} onClick={() => setDisconnecting(false)}>{uiText("取消")}</PressButton>
              <PressButton variant="danger" disabled={busy} onClick={() => void perform(async () => {
                await api.disconnectWebdav();
                setDisconnecting(false);
                await loadStatus();
              })}>
                {uiText("确认断开")}
              </PressButton>
            </div>
          </div>
        )}
      </SettingsCard>
    </section>
  );
}
