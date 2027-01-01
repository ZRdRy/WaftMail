import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, type Variants } from "motion/react";
import {
  X,
  CheckCircle2,
  AlertCircle,
  Sparkles,
  ArrowLeft,
  Shield,
  ChevronRight,
  ChevronDown,
  Check,
  ExternalLink,
  Eye,
  EyeOff,
  Loader2,
} from "lucide-react";
import { toast } from "sonner";
import { useWaftmailSelect } from "@/store/useWaftmailStore";
import { PressButton } from "@/components/motion/PressButton";
import { ModalDialog } from "@/components/ModalDialog";
import { DomainIcon, ProviderIcon } from "@/components/ProviderIcon";
import {
  EASE_APPLE,
} from "@/lib/motion";
import { api } from "@/lib/tauri";
import { loadDomainIcon, mailDomain, useDomainIcon } from "@/lib/domainIcon";
import { PROVIDER_HELP_URLS } from "@/lib/passwordHelp";
import type { AutoconfigResult, Pop3Config, ProviderKind, ProviderPreset } from "@/types/mail";
import { cn } from "@/lib/cn";
import { syncRangeDays, syncRangeOptions, syncRangeValue } from "@/lib/syncRange";
import { addressParts, joinAddress, PROVIDER_DOMAINS } from "@/lib/providerDomains";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { MACHINE_TEXT } from "@/lib/machineText";

const SHORT_LABELS: Partial<Record<ProviderKind, { title: string; sub?: string }>> = {
  gmail: { title: "Gmail", sub: "应用专用密码" },
  outlook: { title: "Outlook", sub: "Microsoft 365" },
  icloud: { title: "iCloud" },
  qq: { title: "QQ 邮箱" },
  netease163: { title: "网易 163" },
  netease126: { title: "网易 126" },
  fastmail: { title: "Fastmail" },
  yahoo: { title: "Yahoo" },
  zoho: { title: "Zoho" },
  exmailQq: { title: "腾讯企业邮" },
  aliyunQiye: { title: "阿里企业邮" },
  feishu: { title: "飞书邮箱" },
};

function GmailAppPasswordGuide() {
  const steps = [
    { title: uiText("开启两步验证"), url: "https://myaccount.google.com/signinoptions/two-step-verification" },
    { title: uiText("创建应用专用密码"), url: "https://myaccount.google.com/apppasswords" },
  ];

  return (
    <aside className="rounded-xl bg-[var(--waftmail-wash)] p-4 text-[12px] leading-relaxed text-[var(--waftmail-ink-2)]">
      <h4 className="font-semibold text-[var(--waftmail-ink)]">{uiText("如何获取应用专用密码？")}</h4>
      <ol className="mt-2 list-decimal space-y-2 pl-4">
        {steps.map(({ title, url }) => (
          <li key={url}>
            <button
              type="button"
              onClick={() => void api.openExternalUrl(url).catch((error) => toast.error(uiDiagnostic(error)))}
              className="inline-flex items-center gap-1 text-left font-medium text-[var(--waftmail-accent-text)] hover:underline"
            >
              {title}
              <ExternalLink aria-hidden="true" className="size-3 shrink-0" />
            </button>
          </li>
        ))}
      </ol>
      <p className="mt-3">{uiText("在 Google 页面输入应用名称 Waft 并生成密码，再把 16 位密码粘贴到这里。")}</p>
      <p className="mt-2 text-[var(--waftmail-ink-3)]">{uiText("某些工作或学校账号及启用高级保护的账号可能无法创建应用专用密码。")}</p>
    </aside>
  );
}

const stepVariants: Variants = {
  enter: (dir: number) => ({
    opacity: 0,
    x: dir > 0 ? 22 : -22,
  }),
  center: {
    opacity: 1,
    x: 0,
    transition: { duration: 0.18, ease: EASE_APPLE },
  },
  exit: (dir: number) => ({
    opacity: 0,
    x: dir > 0 ? -18 : 18,
    transition: { duration: 0.13, ease: EASE_APPLE },
  }),
};

function validPort(value: string) {
  const port = Number(value);
  return Number.isInteger(port) && port >= 1 && port <= 65535;
}

function PortField({ id, label, value, onChange }: {
  id: string; label: string; value: string; onChange: (value: string) => void;
}) {
  const invalid = !validPort(value);
  return (
    <div>
      <label htmlFor={id} className="block text-[10.5px] text-[var(--waftmail-ink-3)] mb-1">{label}</label>
      <input id={id} type="number" min={1} max={65535} step={1} value={value}
        aria-invalid={invalid} aria-describedby={invalid ? id + "-error" : undefined}
        onChange={(event) => onChange(event.target.value)}
        className="w-full h-8 rounded-lg border border-[var(--waftmail-border)] aria-invalid:border-[var(--waftmail-red)] bg-[var(--waftmail-surface)] px-2.5 text-[12px] outline-none focus:border-[var(--waftmail-accent)]" />
      {invalid && <p id={id + "-error"} role="status" className="mt-1 text-xs text-[var(--waftmail-red)]">{uiText("请输入 1 到 65535 之间的整数。")}</p>}
    </div>
  );
}

/** How much mail the first sync downloads; the same setting as in Settings → Accounts. */
function SyncRangeField() {
  const { settings, updateSettings } = useWaftmailSelect("settings", "updateSettings");
  return (
    <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1">
      <label htmlFor="waft-sync-range" className="text-[11.5px] text-[var(--waftmail-ink-2)]">
        {uiText("同步邮件范围")}
      </label>
      <select
        id="waft-sync-range"
        className="h-8 max-w-full rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2 text-[12.5px]"
        value={syncRangeValue(settings.syncWindowDays)}
        onChange={(event) => void updateSettings({ syncWindowDays: syncRangeDays(event.target.value) })}
      >
        {syncRangeOptions(settings.syncWindowDays).map((option) => (
          <option key={option.value} value={option.value}>{option.label}</option>
        ))}
      </select>
    </div>
  );
}

const DOMAIN_ITEM =
  "group flex items-center gap-2 rounded-[9px] px-2.5 py-1.5 outline-none cursor-default data-[highlighted]:bg-[var(--waftmail-accent)] data-[highlighted]:text-white";

export function AddAccountModal() {
  useUiLanguage();
  const { addAccountOpen, setAddAccountOpen, presets, refreshAll } = useWaftmailSelect(
    "addAccountOpen",
    "setAddAccountOpen",
    "presets",
    "refreshAll"
  );

  const [selectedPreset, setSelectedPreset] = useState<ProviderPreset | null>(
    null
  );
  const [stepDir, setStepDir] = useState<1 | -1>(1);
  const [email, setEmail] = useState("");
  // For a provider with its own domains, the user types the name and the domain stays put.
  // `fixedDomain` is null while the whole address is typed out instead.
  const [fixedDomain, setFixedDomain] = useState<string | null>(null);
  const [localPart, setLocalPart] = useState("");
  const emailInput = useRef<HTMLInputElement>(null);
  const [emailTouched, setEmailTouched] = useState(false);
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [zohoServer, setZohoServer] = useState("standard");
  const [imapHost, setImapHost] = useState("");
  const [imapPort, setImapPort] = useState("993");
  const [imapTls, setImapTls] = useState(true);
  const [incomingProtocol, setIncomingProtocol] = useState<"imap" | "pop3">("imap");
  const [pop3Host, setPop3Host] = useState("");
  const [pop3Port, setPop3Port] = useState("995");
  const [pop3Security, setPop3Security] = useState<Pop3Config["security"]>("tls");
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState("465");
  const [smtpTls, setSmtpTls] = useState("tls");
  const [receiveOnly, setReceiveOnly] = useState(false);
  const [needsImapId, setNeedsImapId] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [color, setColor] = useState("#0088FF");
  const [testing, setTesting] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [detecting, setDetecting] = useState(false);
  const detectionRequest = useRef(0);
  const [detection, setDetection] = useState<{ email: string; result: AutoconfigResult } | null>(null);
  const detectedIcon = useDomainIcon(detection?.email);
  const [testResult, setTestResult] = useState<{
    ok: boolean;
    message: string;
  } | null>(null);

  useEffect(() => {
    if (!addAccountOpen) {
      detectionRequest.current += 1;
      setSelectedPreset(null);
      setStepDir(1);
      setEmail("");
      setFixedDomain(null);
      setLocalPart("");
      setPassword("");
      setShowPassword(false);
      setShowAdvanced(false);
      setTesting(false);
      setSubmitting(false);
      setTestResult(null);
      setDetecting(false);
      setDetection(null);
    }
  }, [addAccountOpen]);

  useEffect(() => {
    if (selectedPreset?.id !== "netease126") return;
    const useYeah = email.trim().toLowerCase().endsWith("@yeah.net");
    setImapHost((current) =>
      current === "imap.126.com" || current === "imap.yeah.net"
        ? (useYeah ? "imap.yeah.net" : "imap.126.com")
        : current
    );
    setSmtpHost((current) =>
      current === "smtp.126.com" || current === "smtp.yeah.net"
        ? (useYeah ? "smtp.yeah.net" : "smtp.126.com")
        : current
    );
  }, [email, selectedPreset?.id]);

  const featuredPresets = presets.filter((p) => p.id === "gmail" || p.id === "outlook");
  const gridPresets = presets.filter((p) => p.id !== "customImap" && !featuredPresets.includes(p));
  const customPreset = presets.find((p) => p.id === "customImap") ?? null;
  const isOutlook = selectedPreset?.id === "outlook";
  const isGmail = selectedPreset?.id === "gmail";
  const isCustom = selectedPreset?.id === "customImap";
  const isPop3 = isCustom && incomingProtocol === "pop3";
  const incomingHost = isPop3 ? pop3Host : imapHost;
  const incomingPort = isPop3 ? pop3Port : imapPort;
  const connectionPassword = isGmail ? password.replace(/\s/g, "") : password.trim();
  const passwordServerConfig = {
    imapHost: isGmail ? selectedPreset.imapHost : imapHost.trim(),
    imapPort: isGmail ? selectedPreset.imapPort : validPort(imapPort) ? Number(imapPort) : 0,
    imapTls: isGmail ? selectedPreset.imapTls : imapTls,
    ...(isPop3 ? { pop3: { host: pop3Host.trim(), port: Number(pop3Port), security: pop3Security } } : {}),
    ...(receiveOnly ? { receiveOnly, smtpHost: "", smtpPort: 0, smtpTls: "" } : {
      smtpHost: isGmail ? selectedPreset.smtpHost : smtpHost.trim(),
      smtpPort: isGmail ? selectedPreset.smtpPort : Number(smtpPort),
      smtpTls: isGmail ? selectedPreset.smtpTls : smtpTls,
    }),
    needsImapId: isGmail ? selectedPreset.needsImapId : needsImapId,
    oauthClientId: null,
  };
  const validEmail = /^[^\s@<>]+@[^\s@<>]+$/.test(email.trim());
  const emailError = emailTouched && !!email.trim() && !validEmail;
  const portsValid = isGmail || (validPort(incomingPort) && (receiveOnly || validPort(smtpPort)));
  const canAddPassword = !submitting && !testing && !detecting && validEmail && portsValid && connectionPassword
    && (passwordServerConfig.pop3?.host ?? passwordServerConfig.imapHost) && (receiveOnly || passwordServerConfig.smtpHost);

  const resetPop3Settings = () => {
    setIncomingProtocol("imap");
    setPop3Host("");
    setPop3Port("995");
    setPop3Security("tls");
  };

  const choosePreset = (p: ProviderPreset) => {
    detectionRequest.current += 1;
    setDetecting(false);
    setStepDir(1);
    setSelectedPreset(p);
    setEmailTouched(false);
    const offered = PROVIDER_DOMAINS[p.id];
    const parts = addressParts(email, offered);
    if (offered && parts) {
      setFixedDomain(parts.domain);
      setLocalPart(parts.local);
    } else if (offered && !email.trim()) {
      setFixedDomain(offered[0]);
      setLocalPart("");
    } else {
      setFixedDomain(null);
    }
    setPassword("");
    setShowPassword(false);
    setZohoServer("standard");
    setImapHost(p.imapHost);
    setImapPort(String(p.imapPort));
    setImapTls(p.imapTls);
    resetPop3Settings();
    setReceiveOnly(false);
    setSmtpHost(p.smtpHost);
    setSmtpPort(String(p.smtpPort));
    setSmtpTls(p.smtpTls);
    setNeedsImapId(p.needsImapId);
    setShowAdvanced(p.id === "customImap");
    setColor(p.accentColor);
    setTestResult(null);
    setDetection(null);
  };

  const chooseZohoServer = (server: string) => {
    setZohoServer(server);
    setImapHost(server === "custom" ? "" : server === "organization" ? "imappro.zoho.com" : "imap.zoho.com");
    setSmtpHost(server === "custom" ? "" : server === "organization" ? "smtppro.zoho.com" : "smtp.zoho.com");
    setImapPort("993");
    setSmtpPort("465");
    setImapTls(true);
    setSmtpTls("tls");
    setShowAdvanced(server === "custom");
    setTestResult(null);
  };

  const goBack = () => {
    detectionRequest.current += 1;
    setDetecting(false);
    setStepDir(-1);
    setSelectedPreset(null);
  };

  const handleEmailChange = (address: string) => {
    if (detecting) {
      detectionRequest.current += 1;
      setDetecting(false);
    }
    setEmail(address);

    if (!detection || mailDomain(address) === mailDomain(detection.email)) return;

    // A mailbox on a different domain must not inherit auto-filled servers or the password.
    const { result } = detection;
    setDetection(null);
    setTestResult(null);
    setPassword("");
    if (imapHost.trim() === result.imapHost) {
      setImapHost("");
      setImapPort("993");
      setImapTls(true);
      setNeedsImapId(false);
    }
    if (pop3Host.trim() === result.pop3Host) resetPop3Settings();
    if (smtpHost.trim() === result.smtpHost) {
      setSmtpHost("");
      setSmtpPort("465");
      setSmtpTls("tls");
    }
  };

  const ownDomains = selectedPreset ? PROVIDER_DOMAINS[selectedPreset.id] : undefined;
  const domainFixed = !!ownDomains && fixedDomain !== null;
  const typeAddress = (value: string) => {
    if (!ownDomains || fixedDomain === null) {
      handleEmailChange(value);
      return;
    }
    if (value.includes("@")) {
      // A pasted address on one of the provider's domains keeps the split; any other "@" means
      // the user is writing a whole address.
      const parts = addressParts(value, ownDomains);
      if (parts) {
        setFixedDomain(parts.domain);
        setLocalPart(parts.local);
        handleEmailChange(joinAddress(parts.local, parts.domain));
      } else {
        setFixedDomain(null);
        handleEmailChange(value);
      }
      return;
    }
    setLocalPart(value);
    handleEmailChange(joinAddress(value, fixedDomain));
  };
  const chooseDomain = (domain: string) => {
    setFixedDomain(domain);
    handleEmailChange(joinAddress(localPart, domain));
  };
  const writeOwnDomain = () => {
    setFixedDomain(null);
    handleEmailChange(localPart.trim() ? `${localPart.trim()}@` : "");
  };
  // Back from a whole address to the split one, when the address is on the provider's domains.
  const settleAddress = () => {
    if (!ownDomains || fixedDomain !== null) return;
    const parts = addressParts(email, ownDomains);
    if (parts) {
      setFixedDomain(parts.domain);
      setLocalPart(parts.local);
    } else if (!email.trim()) {
      setFixedDomain(ownDomains[0]);
      setLocalPart("");
    }
  };

  const handleAutoconfig = async () => {
    const address = email.trim();
    if (!validEmail || !mailDomain(address) || detecting) return;
    const request = ++detectionRequest.current;
    setDetecting(true);
    setTestResult(null);
    // The website icon loads alongside detection and appears in the header when ready.
    void loadDomainIcon(address);
    try {
      const res = await api.discoverAutoconfig(address);
      if (request !== detectionRequest.current) return;
      setImapHost(res.imapHost);
      setImapPort(String(res.imapPort));
      setImapTls(res.imapTls);
      if (res.pop3Host && res.pop3Port) {
        setPop3Host(res.pop3Host);
        setPop3Port(String(res.pop3Port));
        setPop3Security(res.pop3Security ?? (res.pop3Port === 110 ? "starttls" : "tls"));
      } else if (pop3Host.trim() === detection?.result.pop3Host) {
        resetPop3Settings();
      }
      setSmtpHost(res.smtpHost);
      setSmtpPort(String(res.smtpPort));
      setSmtpTls(res.smtpTls);
      setNeedsImapId(res.needsImapId);
      setDetection({ email: address, result: res });
      if (!res.imapVerified || !res.smtpVerified) setShowAdvanced(true);
    } catch (e) {
      if (request === detectionRequest.current) toast.error(uiDiagnostic(e));
    } finally {
      if (request === detectionRequest.current) setDetecting(false);
    }
  };

  // Describe the detection only while the fields still hold what it filled in.
  const detected =
    detection &&
    detection.email === email.trim() &&
    (isPop3
      ? detection.result.pop3Host === pop3Host && detection.result.pop3Port === Number(pop3Port)
      : detection.result.imapHost === imapHost && detection.result.imapPort === Number(imapPort)) &&
    detection.result.smtpHost === smtpHost &&
    detection.result.smtpPort === Number(smtpPort)
      ? detection.result
      : null;
  const detectionNotice = (() => {
    if (!detected) return null;
    const domain = mailDomain(detection?.email) ?? "";
    if (detected.unsupported === "proton") {
      return {
        tone: "warning" as const,
        text: uiText("{0} 的邮箱由 Proton Mail 托管，它不直接提供 IMAP。请先安装 Proton Mail Bridge，再填写 Bridge 给出的地址和密码。", domain),
      };
    }
    if (detected.unsupported === "tuta") {
      return {
        tone: "warning" as const,
        text: uiText("{0} 的邮箱由 Tuta 托管，Tuta 不支持 IMAP，暂时无法在 Waft 中添加。", domain),
      };
    }
    if (detected.tlsProblem === "certificate") {
      return {
        tone: "warning" as const,
        text: uiText(
          "{0} 回应了 IMAP，但它的证书无法验证（可能是自签名或已过期），Waft 无法安全连接。请联系邮箱管理员更换证书。",
          `${detected.imapHost}:${detected.imapPort}`,
        ),
      };
    }
    if (detected.tlsProblem === "outdated") {
      return {
        tone: "warning" as const,
        text: uiText(
          "{0} 回应了 IMAP，但只支持过时的加密方式，Waft 无法安全连接。请联系邮箱管理员升级服务器的 TLS 设置。",
          `${detected.imapHost}:${detected.imapPort}`,
        ),
      };
    }
    if (detected.pop3Only && detected.pop3Host && detected.pop3Port) {
      return {
        tone: "neutral" as const,
        text: uiText(
          "检测到 POP3 收信服务器（{0}）",
          `${detected.pop3Host}:${detected.pop3Port}`,
        ),
      };
    }
    const imap = `${detected.imapHost}:${detected.imapPort}`;
    if (receiveOnly && detected.imapVerified) {
      return { tone: "success" as const, text: uiText("已确认收信服务器 {0}", imap) };
    }
    const smtp = `${detected.smtpHost}:${detected.smtpPort}`;
    if (detected.imapVerified && detected.smtpVerified) {
      return {
        tone: "success" as const,
        text: detected.source === "hint"
          ? uiText("根据域名的 DNS 记录推断，并已确认能连上：收信 {0}，发信 {1}", imap, smtp)
          : uiText("已确认能连上：收信 {0}，发信 {1}", imap, smtp),
      };
    }
    if (detected.imapVerified) {
      return {
        tone: "warning" as const,
        text: uiText("已确认收信 {0}；发信服务器 {1} 没有连上，请向邮箱管理员核对", imap, smtp),
      };
    }
    if (detected.source === "builtin") {
      return { tone: "success" as const, text: uiText("已填入 {0} 的服务器设置", domain) };
    }
    if (detected.found) {
      return {
        tone: "neutral" as const,
        text: uiText("已找到 {0} 公布的服务器设置，但暂时连不上，请检查网络后测试连接", domain),
      };
    }
    return {
      tone: "neutral" as const,
      text: uiText("没有找到能连上的服务器，已填入常见地址，请向邮箱管理员确认"),
    };
  })();
  const detectedPreset =
    detected && (detected.provider === "outlook" || detected.provider === "gmail")
      ? presets.find((p) => p.id === detected.provider) ?? null
      : null;

  const handleTest = async () => {
    if (!canAddPassword || isOutlook) return;
    setTesting(true);
    setTestResult(null);
    try {
      const res = await api.testImapConnection(
        passwordServerConfig,
        email.trim(),
        connectionPassword,
        selectedPreset?.id
      );
      setTestResult({ ok: res.ok, message: res.message });
    } catch (e) {
      setTestResult({ ok: false, message: String(e) });
    } finally {
      setTesting(false);
    }
  };

  const handleAddPassword = async () => {
    if (!selectedPreset || isOutlook || !canAddPassword) return;
    setSubmitting(true);
    setTestResult(null);
    const trimmedEmail = email.trim();
    try {
      await api.addPasswordAccount({
        provider: selectedPreset.id,
        email: trimmedEmail,
        password: connectionPassword,
        color,
        serverConfig: passwordServerConfig,
      });
      await refreshAll();
      toast.success(uiText("已添加邮箱 {0}，正在后台同步", trimmedEmail));
      setAddAccountOpen(false);
      setSelectedPreset(null);
      setEmail("");
      setPassword("");
    } catch (e) {
      const msg = String(e);
      setTestResult({ ok: false, message: msg });
      toast.error(msg);
    } finally {
      setSubmitting(false);
    }
  };

  const handleOAuth = async () => {
    if (selectedPreset?.id !== "outlook" || !selectedPreset.oauthConfigured || submitting) return;
    setSubmitting(true);
    try {
      const acc = await api.startOAuthAccount(selectedPreset.id, color);
      await refreshAll();
      toast.success(uiText("OAuth2 授权成功：{0}", acc.email));
      setAddAccountOpen(false);
      setSelectedPreset(null);
    } catch (e) {
      toast.error(uiDiagnostic(e));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <ModalDialog
      open={addAccountOpen}
      onOpenChange={setAddAccountOpen}
      focusPanelOnOpen
      label={selectedPreset ? uiText("连接 {0}", uiText(selectedPreset.name)) : uiText("添加邮箱账号")}
      backdropClassName="z-[225] bg-black/35"
      panelClassName={cn(
        "w-full max-h-[86vh] flex flex-col overflow-hidden rounded-2xl border border-[var(--waftmail-border)] bg-[var(--waftmail-modal-bg)] shadow-[var(--waftmail-modal-shadow)] outline-none",
        isGmail ? "max-w-[720px]" : "max-w-[540px]",
      )}
    >
            {/* Modal Header */}
            <div className="h-12 px-4 flex items-center justify-between border-b border-[var(--waftmail-border-subtle)] shrink-0">
              <div className="flex items-center gap-2.5 min-w-0">
                {selectedPreset ? (
                  <>
                    <PressButton size="icon" tooltip={uiText("返回服务商列表")} onClick={goBack}>
                      <ArrowLeft className="w-4 h-4" />
                    </PressButton>
                    {selectedPreset.id === "customImap" && detectedIcon && detection ? (
                      <DomainIcon email={detection.email} size={20} />
                    ) : (
                      <ProviderIcon provider={selectedPreset.id} size={20} />
                    )}
                    <h3 className="text-[14px] font-semibold text-[var(--waftmail-ink)] truncate">
                      {uiText("连接 {0}", uiText(selectedPreset.name))}
                    </h3>
                  </>
                ) : (
                  <>
                    <ProviderIcon provider="demo" size={20} />
                    <h3 className="text-[14px] font-semibold text-[var(--waftmail-ink)]">
                      {uiText("添加邮箱账号")}
                    </h3>
                  </>
                )}
              </div>
              <PressButton size="icon" tooltip={uiText("关闭添加邮箱")} onClick={() => setAddAccountOpen(false)}>
                <X className="w-4 h-4" />
              </PressButton>
            </div>

            {/* Body with Directional Push/Pop Transition */}
            <div className="flex-1 overflow-y-auto overflow-x-hidden waftmail-scroll p-5">
              <AnimatePresence mode="wait" custom={stepDir} initial={false}>
                {!selectedPreset ? (
                  <motion.div
                    key="step-gallery"
                    custom={stepDir}
                    variants={stepVariants}
                    initial="enter"
                    animate="center"
                    exit="exit"
                    className="space-y-5"
                  >
                    <p className="text-[12px] text-[var(--waftmail-ink-3)]">
                      {uiText("选择邮箱服务商，密码与令牌由本机系统加密保存")}
                    </p>

                    <div className="space-y-2">
                      <div className="grid grid-cols-2 gap-2.5">
                        {featuredPresets.map((p) => {
                          const meta = SHORT_LABELS[p.id];
                          return (
                            <button
                              key={p.id}
                              type="button"
                              onClick={() => choosePreset(p)}
                              className="group flex items-center justify-between gap-2.5 rounded-xl bg-[var(--waftmail-card-raised)] hover:bg-[var(--waftmail-card-raised-hover)] shadow-[var(--waftmail-card-raised-shadow)] px-3.5 py-3 text-left transition-colors duration-120 press-scale cursor-default"
                            >
                              <span className="flex items-center gap-3 min-w-0">
                                <span className="w-9 h-9 rounded-lg bg-[var(--waftmail-wash)] flex items-center justify-center shrink-0">
                                  <ProviderIcon provider={p.id} size={22} />
                                </span>
                                <span className="min-w-0">
                                  <span className="block text-[13.5px] font-semibold text-[var(--waftmail-ink)] leading-tight truncate">
                                    {uiText(meta?.title ?? p.name)}
                                  </span>
                                  <span className="block text-[11px] text-[var(--waftmail-ink-3)] mt-0.5 truncate">
                                    {meta?.sub ? uiText(meta.sub) : "OAuth 2.0"}
                                  </span>
                                </span>
                              </span>
                              <ChevronRight className="w-4 h-4 text-[var(--waftmail-ink-3)] opacity-60 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all shrink-0" />
                            </button>
                          );
                        })}
                      </div>
                    </div>

                    {/* Symmetrical 2x5 Icon Tile Grid */}
                    <div className="space-y-2">
                      <div className="text-[11px] font-medium text-[var(--waftmail-ink-3)]">
                        {uiText("常用邮箱与企业邮")}
                      </div>
                      <div className="grid grid-cols-5 gap-2">
                        {gridPresets.map((p) => (
                          <button
                            key={p.id}
                            type="button"
                            onClick={() => choosePreset(p)}
                            className="flex flex-col items-center justify-center gap-2 rounded-xl bg-[var(--waftmail-card-raised)] hover:bg-[var(--waftmail-card-raised-hover)] shadow-[var(--waftmail-card-raised-shadow)] px-2 py-3 text-center transition-colors duration-120 press-scale cursor-default"
                          >
                            <ProviderIcon provider={p.id} size={24} />
                            <span className="text-[11.5px] font-medium text-[var(--waftmail-ink)] leading-tight whitespace-nowrap">
                              {uiText(SHORT_LABELS[p.id]?.title ?? p.name)}
                            </span>
                          </button>
                        ))}
                      </div>
                    </div>

                    {/* Custom mailbox */}
                    {customPreset && (
                      <button
                        type="button"
                        onClick={() => choosePreset(customPreset)}
                        className="group w-full flex items-center justify-between rounded-xl bg-[var(--waftmail-card-raised)] hover:bg-[var(--waftmail-card-raised-hover)] shadow-[var(--waftmail-card-raised-shadow)] px-3.5 py-2.5 transition-colors duration-120 press-scale cursor-default"
                      >
                        <span className="flex items-center gap-3">
                          <span className="w-8 h-8 rounded-lg bg-[var(--waftmail-wash)] flex items-center justify-center shrink-0">
                            <ProviderIcon provider="customImap" size={17} />
                          </span>
                          <div className="text-left">
                            <div className="text-[13px] font-medium text-[var(--waftmail-ink)]">
                              {uiText(customPreset.name)}
                            </div>
                            <div className="text-[11px] text-[var(--waftmail-ink-3)]">
                              {uiText("自动查找服务器，并实际连接确认收发地址")}
                            </div>
                          </div>
                        </span>
                        <ChevronRight className="w-4 h-4 text-[var(--waftmail-ink-3)] opacity-60 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all shrink-0" />
                      </button>
                    )}
                  </motion.div>
                ) : (
                  <motion.div
                    key={`step-form-${selectedPreset.id}`}
                    custom={stepDir}
                    variants={stepVariants}
                    initial="enter"
                    animate="center"
                    exit="exit"
                    className={cn("grid items-start gap-4 text-[13px]", isGmail && "sm:grid-cols-[minmax(0,1fr)_220px]")}
                  >
                    <div className="col-span-full rounded-xl bg-[var(--waftmail-wash)] px-3.5 py-2.5 text-[12px] text-[var(--waftmail-ink-2)] flex items-start gap-2.5 leading-relaxed">
                      <Shield className="w-4 h-4 text-[var(--waftmail-accent)] shrink-0 mt-0.5" />
                      <div className="flex-1 space-y-1">
                        <div>{uiText(selectedPreset.authHint)}</div>
                        {selectedPreset.id === "qq" && (
                          <div>{uiText("如需同步历史邮件和自定义文件夹，请在网页版打开「设置 → 账号与安全 → 安全设置」，在「收取选项」中选择「全部邮件」，并勾选「收取我的文件夹」。")}</div>
                        )}
                        {PROVIDER_HELP_URLS[selectedPreset.id] && (
                          <button
                            type="button"
                            onClick={() =>
                              void api.openExternalUrl(
                                PROVIDER_HELP_URLS[selectedPreset.id]!
                              )
                            }
                            className="inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--waftmail-accent-text)] hover:underline cursor-default"
                          >
                            <span>{selectedPreset.id === "zoho" ? uiText("查看 Zoho 官方服务器配置") : uiText("查看官方授权码获取入口")}</span>
                            <ExternalLink className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                    </div>

                    {isOutlook ? (
                      <div className="space-y-3">
                        {!selectedPreset.oauthConfigured && (
                          <p className="text-[12px] leading-relaxed text-[var(--waftmail-ink-2)]">
                            {uiText("当前版本未启用 Microsoft 登录。")}
                          </p>
                        )}
                        <SyncRangeField />
                        <div className="flex flex-wrap items-center justify-end gap-2">
                          <PressButton
                            variant="primary"
                            size="md"
                            disabled={submitting || !selectedPreset.oauthConfigured}
                            onClick={() => void handleOAuth()}
                            className="rounded-full px-5"
                          >
                            {submitting && (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            )}
                            <span>
                              {submitting
                                ? uiText("等待浏览器完成授权…")
                                : uiText("继续使用 Microsoft 登录")}
                            </span>
                          </PressButton>
                        </div>
                      </div>
                    ) : (
                      <div className="min-w-0 space-y-3">
                        {selectedPreset.id === "zoho" && (
                          <div>
                            <label htmlFor="waft-zoho-server" className="block text-[11.5px] text-[var(--waftmail-ink-2)] mb-1">
                              {uiText("Zoho 服务器配置")}
                            </label>
                            <select
                              id="waft-zoho-server"
                              className="w-full h-9 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2"
                              value={zohoServer}
                              onChange={(event) => chooseZohoServer(event.target.value)}
                            >
                              <option value="standard">{uiText("标准 .com 服务器")}</option>
                              <option value="organization">{uiText("付费组织 .com 服务器")}</option>
                              <option value="custom">{uiText("其他数据中心 · 手动填写")}</option>
                            </select>
                          </div>
                        )}
                        <div>
                          <label htmlFor="waft-account-email" className="block text-[11.5px] text-[var(--waftmail-ink-2)] mb-1">
                            {uiText("邮箱地址")}
                          </label>
                          <div className="flex gap-1.5">
                            <div className="flex-1 min-w-0 flex h-9 items-center rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] transition-colors duration-150 focus-within:border-[var(--waftmail-accent)]">
                            <input
                              ref={emailInput}
                              id="waft-account-email"
                              type="email" aria-invalid={emailError} aria-describedby={emailError ? "waft-email-error" : undefined}
                              autoCapitalize="off"
                              autoCorrect="off"
                              spellCheck={false}
                              value={domainFixed ? localPart : email}
                              onChange={(e) => typeAddress(e.target.value)}
                              onBlur={() => {
                                setEmailTouched(true);
                                settleAddress();
                                if (
                                  isCustom &&
                                  email.includes("@") &&
                                  !incomingHost
                                ) {
                                  void handleAutoconfig();
                                }
                              }}
                              placeholder={domainFixed ? uiText("用户名") : "name@example.com"}
                              className="min-w-0 flex-1 h-full rounded-lg bg-transparent px-3 outline-none"
                            />
                            {domainFixed && ownDomains && (
                              <DropdownMenu.Root>
                                <DropdownMenu.Trigger asChild>
                                  <button
                                    type="button"
                                    data-address-domain
                                    aria-label={uiText("邮箱后缀：{0}", "@" + fixedDomain)}
                                    className="group/domain mr-1 inline-flex h-7 max-w-[55%] shrink-0 items-center gap-0.5 rounded-md pl-1.5 pr-1 text-[var(--waftmail-ink-2)] transition-colors duration-150 hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)] data-[state=open]:bg-[var(--waftmail-wash)] data-[state=open]:text-[var(--waftmail-ink)] cursor-default"
                                  >
                                    <span className="truncate">@{fixedDomain}</span>
                                    <ChevronDown className="h-3 w-3 shrink-0 text-[var(--waftmail-ink-3)] transition-transform duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] group-data-[state=open]/domain:rotate-180" />
                                  </button>
                                </DropdownMenu.Trigger>
                                <DropdownMenu.Portal>
                                  <DropdownMenu.Content
                                    align="end"
                                    sideOffset={6}
                                    data-address-domain-menu
                                    onCloseAutoFocus={(event) => {
                                      event.preventDefault();
                                      emailInput.current?.focus();
                                    }}
                                    className="waftmail-dropdown-menu z-[240] min-w-[188px] rounded-[14px] p-1.5 text-[13px] text-[var(--waftmail-ink)] outline-none select-none"
                                  >
                                    {ownDomains.map((domain) => (
                                      <DropdownMenu.Item key={domain} onSelect={() => chooseDomain(domain)} className={DOMAIN_ITEM}>
                                        <Check aria-hidden className={cn("h-3.5 w-3.5 shrink-0", domain === fixedDomain ? "opacity-100" : "opacity-0")} />
                                        <span className="flex-1">@{domain}</span>
                                      </DropdownMenu.Item>
                                    ))}
                                    <DropdownMenu.Separator className="mx-1 my-1 h-px bg-[var(--waftmail-border-subtle)]" />
                                    <DropdownMenu.Item onSelect={writeOwnDomain} className={DOMAIN_ITEM}>
                                      <span aria-hidden className="h-3.5 w-3.5 shrink-0" />
                                      <span className="flex-1">{uiText("其他域名…")}</span>
                                    </DropdownMenu.Item>
                                  </DropdownMenu.Content>
                                </DropdownMenu.Portal>
                              </DropdownMenu.Root>
                            )}
                            </div>
                            {selectedPreset.id === "customImap" && (
                              <PressButton
                                variant="subtle"
                                size="md"
                                disabled={detecting || !validEmail || !mailDomain(email)}
                                onClick={() => void handleAutoconfig()}
                              >
                                {detecting ? (
                                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                                ) : (
                                  <Sparkles className="w-3.5 h-3.5" />
                                )}
                                <span>{detecting ? uiText("探测中…") : uiText("探测")}</span>
                              </PressButton>
                            )}
                          </div>
                          {emailError && <p id="waft-email-error" role="status" className="mt-1 text-xs text-[var(--waftmail-red)]">{uiText("请输入完整的邮箱地址。")}</p>}
                          {selectedPreset.id === "customImap" && detectionNotice && (
                            <p
                              role="status"
                              className={cn(
                                "mt-1.5 flex items-start gap-1.5 text-[11.5px] leading-[1.45]",
                                detectionNotice.tone === "success" && "text-[var(--waftmail-green)]",
                                detectionNotice.tone === "warning" && "text-[var(--waftmail-amber)]",
                                detectionNotice.tone === "neutral" && "text-[var(--waftmail-ink-3)]",
                              )}
                            >
                              {detectionNotice.tone === "success" ? (
                                <CheckCircle2 className="w-3.5 h-3.5 mt-px shrink-0" />
                              ) : (
                                <AlertCircle className="w-3.5 h-3.5 mt-px shrink-0" />
                              )}
                              <span className="min-w-0 break-words">{detectionNotice.text}</span>
                            </p>
                          )}
                          {isCustom && !isPop3 && detected?.pop3Only && detected.pop3Host && detected.pop3Port && (
                            <button
                              type="button"
                              className="mt-1.5 text-[11.5px] font-medium text-[var(--waftmail-accent)] hover:underline"
                              onClick={() => {
                                setIncomingProtocol("pop3");
                                setShowAdvanced(true);
                                setTestResult(null);
                              }}
                            >
                              {uiText("使用 POP3 继续")}
                            </button>
                          )}
                          {selectedPreset.id === "customImap" && detectedPreset && (
                            <div className="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-[11.5px] leading-[1.45] text-[var(--waftmail-ink-2)]">
                              <span>
                                {detectedPreset.id === "outlook"
                                  ? uiText("{0} 的邮箱由 Microsoft 365 托管，通常需要用浏览器登录。", mailDomain(detection?.email) ?? "")
                                  : uiText("{0} 的邮箱由 Google 托管，可以尝试使用 Gmail 应用专用密码。", mailDomain(detection?.email) ?? "")}
                              </span>
                              <button
                                type="button"
                                onClick={() => choosePreset(detectedPreset)}
                                className="inline-flex items-center gap-1 font-medium text-[var(--waftmail-accent-text)] hover:underline cursor-default"
                              >
                                <ProviderIcon provider={detectedPreset.id} size={13} />
                                <span>{uiText("改用 {0} 登录", uiText(detectedPreset.name))}</span>
                              </button>
                            </div>
                          )}
                        </div>

                        <div>
                          <label htmlFor="waft-account-password" className="block text-[11.5px] text-[var(--waftmail-ink-2)] mb-1">
                            {isGmail ? uiText("应用专用密码") : uiText("密码 / 授权码 / App 专用密码")}
                          </label>
                          <div className="relative">
                            <input {...MACHINE_TEXT}
                              id="waft-account-password"
                              type={showPassword ? "text" : "password"}
                              value={password}
                              onChange={(e) => setPassword(e.target.value)}
                              onKeyDown={(e) => {
                                if (e.key === "Enter" && canAddPassword) {
                                  void handleAddPassword();
                                }
                              }}
                              placeholder="•••• •••• •••• ••••"
                              autoComplete="off"
                              spellCheck={false}
                              className="w-full h-9 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] pl-3 pr-10 outline-none focus:border-[var(--waftmail-accent)]"
                            />
                            {/* Every mailbox gets the eye: a mistyped password or authorization
                                code is easier to spot than to guess at from a failed login. */}
                            <button
                              type="button"
                              aria-label={showPassword ? uiText("隐藏密码") : uiText("显示密码")}
                              aria-pressed={showPassword}
                              onClick={() => setShowPassword((visible) => !visible)}
                              className="absolute inset-y-0 right-0 grid w-9 place-items-center rounded-r-lg text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] cursor-default"
                            >
                              {showPassword ? <EyeOff aria-hidden="true" className="size-4" /> : <Eye aria-hidden="true" className="size-4" />}
                            </button>
                          </div>
                          <p className="mt-1.5 text-[11px] text-[var(--waftmail-ink-3)]">
                            {isPop3
                              ? uiText("POP3 收件保留服务器副本，已读、归档和删除只在本机生效。")
                              : uiText("连接并同步后会自动从邮箱读取您的发件人显示名称，也可随时在设置中修改")}
                          </p>
                        </div>

                        <label className="flex items-center gap-2 text-[12px] text-[var(--waftmail-ink-2)]">
                          <input
                            id="waft-receive-only"
                            type="checkbox"
                            checked={receiveOnly}
                            disabled={testing || submitting}
                            onChange={(e) => { setReceiveOnly(e.target.checked); setTestResult(null); }}
                            className="accent-[var(--waftmail-accent)]"
                          />
                          {uiText("仅收信，不配置 SMTP")}
                        </label>

                        <div className={cn("pt-1", isGmail && "hidden")}>
                          <button
                            type="button"
                            aria-expanded={showAdvanced}
                            onClick={() => setShowAdvanced((v) => !v)}
                            className="inline-flex items-center gap-1 text-left text-[11.5px] font-medium text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] cursor-default"
                          >
                            <ChevronDown
                              className={cn(
                                "w-3.5 h-3.5 transition-transform",
                                !showAdvanced && "-rotate-90"
                              )}
                            />
                            <span>
                              {receiveOnly ? uiText(
                                "服务器高级设置（{0} {1}:{2}）", isPop3 ? "POP3" : "IMAP", incomingHost || uiText("未填"), incomingPort,
                              ) : uiText(
                                isPop3 ? "服务器高级设置（POP3 {0}:{1} · SMTP {2}:{3}）" : "服务器高级设置（IMAP {0}:{1} · SMTP {2}:{3}）",
                                incomingHost || uiText("未填"), incomingPort, smtpHost || uiText("未填"), smtpPort,
                              )}
                            </span>
                          </button>

                          {!showAdvanced && !portsValid && <p role="status" className="mt-1 text-xs text-[var(--waftmail-red)]">{uiText("请展开服务器设置并检查端口。")}</p>}
                          <AnimatePresence initial={false}>
                            {showAdvanced && (
                              <motion.div
                                initial={{ opacity: 0, height: 0 }}
                                animate={{ opacity: 1, height: "auto" }}
                                exit={{ opacity: 0, height: 0 }}
                                transition={{ duration: 0.16, ease: EASE_APPLE }}
                                className="overflow-hidden"
                              >
                                {isCustom && (
                                  <label className="flex items-center gap-2 pt-2.5 text-[10.5px] text-[var(--waftmail-ink-3)]">
                                    {uiText("收信协议")}
                                    <select
                                      id="waft-incoming-protocol"
                                      value={incomingProtocol}
                                      onChange={(e) => {
                                        setIncomingProtocol(e.target.value === "pop3" ? "pop3" : "imap");
                                        setTestResult(null);
                                      }}
                                      className="h-7 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2 text-[12px]"
                                    >
                                      <option value="imap">IMAP</option>
                                      <option value="pop3">POP3</option>
                                    </select>
                                  </label>
                                )}
                                <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 pt-2.5">
                                  <div>
                                    <label htmlFor="waft-incoming-host" className="block text-[10.5px] text-[var(--waftmail-ink-3)] mb-1">
                                      {uiText(isPop3 ? "POP3 主机" : "IMAP 主机")}
                                    </label>
                                    <input {...MACHINE_TEXT}
                                      id="waft-incoming-host"
                                      value={incomingHost}
                                      onChange={(e) => isPop3 ? setPop3Host(e.target.value) : setImapHost(e.target.value)}
                                      className="w-full h-8 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2.5 text-[12px] outline-none"
                                    />
                                  </div>
                                  <PortField id={isPop3 ? "waft-pop3-port" : "waft-imap-port"} label={uiText(isPop3 ? "POP3 端口" : "IMAP 端口")} value={incomingPort} onChange={isPop3 ? setPop3Port : setImapPort} />
                                  <div>
                                    <label htmlFor="waft-incoming-security" className="block text-[10.5px] text-[var(--waftmail-ink-3)] mb-1">
                                      {uiText(isPop3 ? "POP3 加密" : "IMAP 加密")}
                                    </label>
                                    <select
                                      id="waft-incoming-security"
                                      value={isPop3 ? pop3Security : imapTls ? "tls" : "starttls"}
                                      onChange={(e) => {
                                        const security = e.target.value === "tls" ? "tls" : "starttls";
                                        if (isPop3) {
                                          setPop3Security(security);
                                          if (pop3Port === "995" || pop3Port === "110") setPop3Port(security === "tls" ? "995" : "110");
                                        } else {
                                          setImapTls(security === "tls");
                                        }
                                      }}
                                      className="w-full h-8 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2 text-[12px] outline-none"
                                    >
                                      <option value="tls">SSL / TLS</option>
                                      <option value="starttls">{isPop3 ? "STLS" : "STARTTLS"}</option>
                                    </select>
                                  </div>
                                </div>
                                {!receiveOnly && <div className="grid grid-cols-2 sm:grid-cols-3 gap-2 pt-2.5">
                                  <div>
                                    <label className="block text-[10.5px] text-[var(--waftmail-ink-3)] mb-1">
                                      {uiText("SMTP 主机")}
                                    </label>
                                    <input {...MACHINE_TEXT}
                                      value={smtpHost}
                                      onChange={(e) => setSmtpHost(e.target.value)}
                                      className="w-full h-8 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2.5 text-[12px] outline-none"
                                    />
                                  </div>
                                  <PortField id="waft-smtp-port" label={uiText("SMTP 端口")} value={smtpPort} onChange={setSmtpPort} />
                                  <div>
                                    <label className="block text-[10.5px] text-[var(--waftmail-ink-3)] mb-1">
                                      {uiText("SMTP 加密")}
                                    </label>
                                    <select
                                      value={smtpTls}
                                      onChange={(e) => setSmtpTls(e.target.value)}
                                      className="w-full h-8 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-surface)] px-2 text-[12px] outline-none"
                                    >
                                      <option value="tls">SSL / TLS</option>
                                      <option value="starttls">STARTTLS</option>
                                    </select>
                                  </div>
                                </div>}
                              </motion.div>
                            )}
                          </AnimatePresence>
                        </div>

                        <AnimatePresence initial={false}>
                          {testResult && (
                            <motion.div
                              key="test-res"
                              initial={{ opacity: 0, height: 0 }}
                              animate={{ opacity: 1, height: "auto" }}
                              exit={{ opacity: 0, height: 0 }}
                              transition={{ duration: 0.16, ease: EASE_APPLE }}
                              className="overflow-hidden"
                            >
                              <div
                                className={cn(
                                  "rounded-xl px-3 py-2 text-[12px] flex items-center gap-2",
                                  testResult.ok
                                    ? "bg-[rgba(22,163,74,0.1)] text-[var(--waftmail-green)]"
                                    : "bg-[rgba(229,72,77,0.1)] text-[var(--waftmail-red)]"
                                )}
                              >
                                {testResult.ok ? (
                                  <CheckCircle2 className="w-4 h-4 shrink-0" />
                                ) : (
                                  <AlertCircle className="w-4 h-4 shrink-0" />
                                )}
                                <span>{uiDiagnostic(testResult.message)}</span>
                              </div>
                            </motion.div>
                          )}
                        </AnimatePresence>

                        <SyncRangeField />

                        <div className="flex items-center justify-end gap-2 pt-2">
                          <PressButton
                            variant="subtle"
                            size="md"
                            disabled={!canAddPassword}
                            onClick={() => void handleTest()}
                            className="rounded-full"
                          >
                            {testing && (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            )}
                            <span>
                              {receiveOnly ? uiText(testing ? "正在检测收信连接…" : "测试收信连接")
                                : testing ? uiText("正在检测收发连接…") : uiText(isPop3 ? "测试收发连接 (POP3 + SMTP)" : "测试收发连接 (IMAP + SMTP)")}
                            </span>
                          </PressButton>
                          <PressButton
                            variant="primary"
                            size="md"
                            disabled={!canAddPassword}
                            onClick={() => void handleAddPassword()}
                            className="rounded-full px-5"
                          >
                            {submitting && (
                              <Loader2 className="w-3.5 h-3.5 animate-spin" />
                            )}
                            <span>
                              {submitting ? uiText("正在验证并保存…") : isGmail ? uiText("连接") : uiText("添加邮箱")}
                            </span>
                          </PressButton>
                        </div>
                      </div>
                    )}
                    {isGmail && <GmailAppPasswordGuide />}
                  </motion.div>
                )}
              </AnimatePresence>
            </div>
    </ModalDialog>
  );
}
