import { useEffect, useRef, useState } from "react";
import { AlertCircle, ChevronDown, ChevronsUpDown, Loader2 } from "lucide-react";
import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { api } from "@/lib/tauri";
import { AI_PRESETS, aiPreset, keyless, onThisComputer } from "@/lib/aiPresets";
import { cn } from "@/lib/cn";
import { useWaftmailSelect } from "@/store/useWaftmailStore";
import { KeyPageLink } from "@/components/KeyPageLink";
import { PressButton } from "@/components/motion/PressButton";
import type { AiConfig, AiProviderConfig, AiTestResult, SaveAiConfigRequest } from "@/types/mail";
import { MACHINE_TEXT } from "@/lib/machineText";

const FIELD =
  "w-full h-7 rounded-[7px] border border-[var(--waftmail-border)] bg-[var(--waftmail-paper)] px-2 text-[12px] text-[var(--waftmail-ink)] outline-none focus:border-[var(--waftmail-accent)] placeholder:text-[var(--waftmail-ink-3)]";

/**
 * Sets AI up where it was asked for: pick a service, paste its key. The key is tested as
 * it is pasted and, once it works, saved with AI turned on; `onReady` then continues
 * whatever the reader was doing.
 */
export function AiQuickSetup({
  onReady,
  intro,
}: {
  onReady: (cfg: AiConfig) => void;
  /** Why setup is shown; defaults to a first-time invitation. */
  intro?: string;
}) {
  useUiLanguage();
  const { aiConfig, setAiConfig } = useWaftmailSelect("aiConfig", "setAiConfig");
  const [presetId, setPresetId] = useState(() => aiConfig?.providerPreset || "deepseek");
  const [baseUrl, setBaseUrl] = useState(() => aiConfig?.baseUrl || aiPreset("deepseek")!.baseUrl);
  const [model, setModel] = useState(() => aiConfig?.model || aiPreset("deepseek")!.model);
  const providers = useRef<Record<string, AiProviderConfig>>({ ...aiConfig?.providerConfigs });
  const [extraBody, setExtraBody] = useState(aiConfig?.extraBody ?? null);
  const [thinkingEnabled, setThinkingEnabled] = useState(aiConfig?.thinkingEnabled ?? false);
  const [key, setKey] = useState("");
  const [more, setMore] = useState(presetId === "custom");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<AiTestResult | null>(null);
  const keyField = useRef<HTMLInputElement>(null);
  const lastTried = useRef("");

  useEffect(() => {
    const frame = window.requestAnimationFrame(() => keyField.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, []);

  // The key already saved for this service and address can be used again without retyping.
  const savedKey =
    !!aiConfig?.hasApiKey && aiConfig.providerPreset === presetId && aiConfig.baseUrl === baseUrl.trim();
  const needsKey = !savedKey && !keyless(presetId) && !onThisComputer(baseUrl);
  const canConnect = !busy && !!baseUrl.trim() && !!model.trim() && (!needsKey || !!key.trim());

  const choose = (id: string) => {
    providers.current[presetId] = { baseUrl, model, extraBody, thinkingEnabled };
    const preset = aiPreset(id);
    const remembered = providers.current[id];
    setPresetId(id);
    setBaseUrl(remembered?.baseUrl ?? preset?.baseUrl ?? "");
    setModel(remembered?.model ?? preset?.model ?? "");
    setExtraBody(remembered?.extraBody ?? null);
    setThinkingEnabled(remembered?.thinkingEnabled ?? false);
    setKey("");
    lastTried.current = "";
    if (id === "custom") setMore(true);
    setResult(null);
    window.requestAnimationFrame(() => keyField.current?.focus());
  };

  const connect = async (typed = key.trim()) => {
    if (busy) return;
    lastTried.current = typed;
    const request: SaveAiConfigRequest = {
      enabled: true,
      providerPreset: presetId,
      baseUrl: baseUrl.trim(),
      model: model.trim(),
      autoAnalyzePhishing: aiConfig?.autoAnalyzePhishing ?? false,
      // Empty would delete a saved key; null keeps it.
      apiKey: typed || null,
      extraBody,
      thinkingEnabled,
    };
    setBusy(true);
    setResult(null);
    try {
      const tested = await api.testAiConnection(request);
      if (!tested.ok) {
        setResult(tested);
        return;
      }
      const saved = await api.saveAiConfig(request);
      setAiConfig(saved);
      setKey("");
      onReady(saved);
    } catch (e) {
      setResult({ ok: false, message: String(e), latencyMs: 0 });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div data-ai-quick-setup className="rounded-xl bg-[var(--waftmail-wash)] p-3 space-y-2.5 text-[12px] text-[var(--waftmail-ink-2)]">
      <p className="leading-relaxed">
        {intro ?? uiText("选一个 AI 服务，粘贴它的密钥就能用。密钥只保存在这台电脑上。")}
      </p>

      <div className="relative">
        <select
          aria-label={uiText("AI 服务")}
          disabled={busy}
          value={presetId}
          onChange={(e) => choose(e.target.value)}
          className="h-7 w-full appearance-none rounded-[7px] bg-[var(--waftmail-settings-control)] hover:bg-[var(--waftmail-settings-control-hover)] pl-2.5 pr-7 text-[12px] text-[var(--waftmail-ink)] cursor-default focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--waftmail-accent)]"
        >
          {AI_PRESETS.map((preset) => (
            <option key={preset.id} value={preset.id}>
              {uiText(preset.label)}
            </option>
          ))}
        </select>
        <ChevronsUpDown className="w-3.5 h-3.5 text-[var(--waftmail-ink-3)] pointer-events-none absolute right-2 top-1/2 -translate-y-1/2" />
      </div>

      <form
        className="flex items-center gap-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          if (canConnect) void connect();
        }}
      >
        <input
          ref={keyField}
          type="password"
          aria-label={uiText("API 密钥")}
          value={key}
          disabled={busy}
          onChange={(e) => setKey(e.target.value)}
          onPaste={(e) => {
            const pasted = e.clipboardData.getData("text").trim();
            if (!pasted) return;
            e.preventDefault();
            setKey(pasted);
            if (baseUrl.trim() && model.trim()) void connect(pasted);
          }}
          onBlur={() => {
            const typed = key.trim();
            if (typed && typed !== lastTried.current && canConnect) void connect(typed);
          }}
          placeholder={
            savedKey
              ? uiText("••••••••（已保存）")
              : keyless(presetId)
                ? uiText("本地 Ollama 可留空")
                : uiText("粘贴 API 密钥")
          }
          className={cn(FIELD, "flex-1 min-w-0")}
        />
        <PressButton type="submit" variant="primary" size="sm" disabled={!canConnect} className="shrink-0 rounded-[7px]">
          {busy ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : null}
          {busy ? uiText("连接中…") : uiText("连接")}
        </PressButton>
      </form>

      {result && !result.ok && (
        <div
          role="alert"
          title={result.detail || undefined}
          className="flex items-start gap-1.5 rounded-[8px] bg-[rgba(220,38,38,0.1)] px-2.5 py-1.5 text-[11.5px] leading-snug text-[var(--waftmail-red)]"
        >
          <AlertCircle className="w-3.5 h-3.5 shrink-0 mt-px" />
          <span className="min-w-0 break-words">{uiDiagnostic(result.message)}</span>
        </div>
      )}

      <div className="flex items-center justify-between gap-2">
        <KeyPageLink service={presetId} />
        <button
          type="button"
          aria-expanded={more}
          onClick={() => setMore((open) => !open)}
          className="ml-auto inline-flex items-center gap-0.5 text-[11px] text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] cursor-default"
        >
          {uiText("地址与模型")}
          <ChevronDown className={cn("w-3 h-3 transition-transform", more && "rotate-180")} />
        </button>
      </div>

      {more && (
        <div className="space-y-1.5">
          <input {...MACHINE_TEXT}
            aria-label={uiText("API 基础地址")}
            value={baseUrl}
            disabled={busy}
            onChange={(e) => {
              setBaseUrl(e.target.value);
              setResult(null);
            }}
            placeholder="https://api.example.com/v1"
            className={FIELD}
          />
          <input {...MACHINE_TEXT}
            aria-label={uiText("模型名称")}
            value={model}
            disabled={busy}
            onChange={(e) => {
              setModel(e.target.value);
              setResult(null);
            }}
            placeholder={aiPreset(presetId)?.model || "model-name"}
            className={FIELD}
          />
        </div>
      )}
    </div>
  );
}
