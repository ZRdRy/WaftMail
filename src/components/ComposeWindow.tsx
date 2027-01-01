import { uiDiagnostic, uiText, useUiLanguage } from "@/i18n";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, MotionConfig, motion } from "motion/react";
import * as Popover from "@radix-ui/react-popover";
import * as Tooltip from "@radix-ui/react-tooltip";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEditor, useEditorState, EditorContent } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import Underline from "@tiptap/extension-underline";
import Link from "@tiptap/extension-link";
import Placeholder from "@tiptap/extension-placeholder";
import TextAlign from "@tiptap/extension-text-align";
import { TextStyle } from "@tiptap/extension-text-style";
import Color from "@tiptap/extension-color";
import {
  Send,
  Bold,
  Italic,
  Underline as UnderlineIcon,
  List,
  ListOrdered,
  Paperclip,
  Sparkles,
  Wand2,
  Check,
  RotateCcw,
  ChevronDown,
  Save,
  MoreHorizontal,
  Square,
  Trash2,
} from "lucide-react";
import { Toaster, toast } from "sonner";
import { useWaftmailSelect, useWaftmailStore } from "@/store/useWaftmailStore";
import { PressButton } from "@/components/motion/PressButton";
import { SEND_SHORTCUT } from "@/components/KeyCap";
import { AccountIcon } from "@/components/ProviderIcon";
import { RecipientField } from "@/components/RecipientField";
import { incompleteAddress, withPendingAddresses } from "@/lib/recipientAddresses";
import { MailConfirmation } from "@/components/MailConfirmation";
import { EASE_APPLE, TRANSITION_FAST } from "@/lib/motion";
import { confirmMailAction } from "@/lib/mailConfirmation";
import { composeWindowTitle, reportComposeFinished, requestSettings } from "@/lib/composeWindow";
import { extractComposeQuotedReply, quoteToInlineEditorHtml } from "@/lib/reply";
import { appendQuotedHtml, appendQuotedText } from "@/lib/replyQuote";
import { concernsRecipients, sendWarnings } from "@/lib/sendChecks";
import { modelFlagsMissingAttachment } from "@/lib/triage";
import { api } from "@/lib/tauri";
import { aiReady } from "@/lib/aiPresets";
import { asAiFailure, type AiFailure } from "@/lib/aiStream";
import { cleanRevisedHtml, partialHtmlText } from "@/lib/aiDraft";
import { AiFailureNotice } from "@/components/AiFailureNotice";
import { AiQuickSetup } from "@/components/AiQuickSetup";
import { AiDraftBar, AiDraftWriting, useAiDraftRedo } from "@/components/AiDraftBar";
import type {
  AiPolishResponse,
  ComposeAttachment,
  ComposeDraft,
  ComposeRequest,
  QuotedReply,
} from "@/types/mail";
import { cn } from "@/lib/cn";

const AI_POLISH_ACTIONS = [
  { id: "polish", label: "润色优化" },
  { id: "organize", label: "整理结构" },
  { id: "shorter", label: "更简洁" },
  { id: "longer", label: "更详尽" },
  { id: "formal", label: "更专业" },
  { id: "friendly", label: "更友好" },
  { id: "grammar", label: "纠错排版" },
  { id: "translate_en", label: "译英文" },
  { id: "translate_zh", label: "译中文" },
] as const;

function readAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => {
      const result = String(reader.result || "");
      resolve(result.includes(",") ? result.split(",")[1] : "");
    };
    reader.readAsDataURL(file);
  });
}

function draftFingerprint(req: ComposeRequest): string {
  return JSON.stringify([
    req.accountId,
    req.to,
    req.cc,
    req.bcc,
    req.subject,
    req.htmlBody,
    req.attachments.map((a) => [
      a.filename,
      a.stagedId ?? a.dataBase64.length,
    ]),
  ]);
}

const IS_MAC = typeof navigator !== "undefined" && /Mac/.test(navigator.platform);

/** The page of a compose window: loads the draft it was opened for, then shows the window. */
export function ComposeWindowRoot() {
  useUiLanguage();
  const [draft, setDraft] = useState<ComposeDraft | null>();

  // AI set up in the main window, or from another compose window, applies here at once.
  useEffect(() => {
    const changed = api.onAiConfigChanged((cfg) => useWaftmailStore.getState().setAiConfig(cfg));
    return () => void changed.then((off) => off()).catch(() => {});
  }, []);

  useEffect(() => {
    let cancelled = false;
    void Promise.all([
      api.composeWindowDraft(),
      useWaftmailStore.getState().loadComposeContext().catch(() => {
        toast.error(uiText("无法读取设置，请稍后重试"));
      }),
    ])
      .then(([opened]) => !cancelled && setDraft(opened))
      .catch(() => !cancelled && setDraft(null));
    return () => { cancelled = true; };
  }, []);

  useEffect(() => {
    if (draft === undefined) return;
    const win = getCurrentWindow();
    // A window with nothing to edit has no purpose; one with a draft appears once drawn.
    if (draft === null) void win.destroy();
    else void win.show().then(() => win.setFocus()).catch(() => {});
  }, [draft]);

  return (
    <MotionConfig reducedMotion="user">
      <Tooltip.Provider>
        {draft && <ComposeWindow draft={draft} />}
        <MailConfirmation />
        <Toaster
          position="bottom-right"
          richColors
          closeButton
          toastOptions={{ style: { borderRadius: "12px", fontSize: "12.5px" } }}
        />
      </Tooltip.Provider>
    </MotionConfig>
  );
}

function ComposeWindow({ draft: compose }: { draft: ComposeDraft }) {
  const { accounts, aiConfig, settings } = useWaftmailSelect("accounts", "aiConfig", "settings");

  const [accountId, setAccountId] = useState(compose.accountId);
  const activeAccount = accounts.find((a) => a.id === accountId);
  const receiveOnly = activeAccount?.serverConfig?.receiveOnly;
  const [fromPickerOpen, setFromPickerOpen] = useState(false);
  const [toList, setToList] = useState<string[]>(compose.to);
  const [toInput, setToInput] = useState("");
  const [ccList, setCcList] = useState<string[]>(compose.cc);
  const [ccInput, setCcInput] = useState("");
  const [showCc, setShowCc] = useState(compose.cc.length > 0);
  const [bccList, setBccList] = useState<string[]>(compose.bcc);
  const [bccInput, setBccInput] = useState("");
  const [showBcc, setShowBcc] = useState(compose.bcc.length > 0);
  const [subject, setSubject] = useState(compose.subject);
  const [attachments, setAttachments] = useState<ComposeAttachment[]>(
    compose.attachments
  );
  const [aiOpen, setAiOpen] = useState(false);
  const [aiPrompt, setAiPrompt] = useState("");
  const [aiBusy, setAiBusy] = useState(false);
  const [aiPreview, setAiPreview] = useState<AiPolishResponse | null>(null);
  // The revised draft as the model writes it, before the preview.
  const [aiWritten, setAiWritten] = useState("");
  const [aiFailure, setAiFailure] = useState<AiFailure | null>(null);
  const [aiFixing, setAiFixing] = useState(false);
  const aiLast = useRef<{ action: string; instruction: string } | null>(null);
  // The request on screen; pieces and results of any other are ignored.
  const aiRunning = useRef<{ stop?: () => void } | null>(null);
  const aiWrittenBox = useRef<HTMLDivElement>(null);
  const aiUsable = aiReady(aiConfig);
  const [savingDraft, setSavingDraft] = useState(false);
  const [revision, setRevision] = useState(0);
  const [readingFiles, setReadingFiles] = useState(0);
  const attachmentQueue = useRef(Promise.resolve());
  const initialContent = useMemo(() => extractComposeQuotedReply(compose), [compose]);
  const [quote, setQuote] = useState<QuotedReply | null>(initialContent.quotedReply);
  const [quoteExpanded, setQuoteExpanded] = useState(false);
  const attachmentInput = useRef<HTMLInputElement>(null);
  // A second click on Send while the decision model is being asked does nothing.
  const checkingDraft = useRef(false);

  const editor = useEditor({
    extensions: [
      StarterKit.configure({ link: false, underline: false }),
      Underline,
      Link.configure({ openOnClick: false }),
      TextStyle,
      Color,
      TextAlign.configure({ types: ["heading", "paragraph"] }),
      Placeholder.configure({ placeholder: uiText("输入正文内容…（支持 {0} 发送）", SEND_SHORTCUT) }),
    ],
    content: initialContent.editorHtml || "",
    onUpdate: () => setRevision((n) => n + 1),
  });
  // The toolbar lights up the formats that apply at the caret. They are read after every
  // editor transaction, and the window is drawn again only when one of them changes.
  const activeFormats = useEditorState({
    editor,
    selector: ({ editor: current }) => ({
      bold: current?.isActive("bold") ?? false,
      italic: current?.isActive("italic") ?? false,
      underline: current?.isActive("underline") ?? false,
      bulletList: current?.isActive("bulletList") ?? false,
      orderedList: current?.isActive("orderedList") ?? false,
    }),
  });

  // With recipients already filled in (a reply), the caret starts at the top of the body;
  // otherwise the recipient field has focus. A new document's selection already sits at the
  // start, so focusing the view is enough: it changes nothing while the editor settles in.
  useEffect(() => {
    if (!editor || (compose.to.length === 0 && !compose.startAtEnd)) return;
    const frame = window.requestAnimationFrame(() => {
      if (editor.isDestroyed) return;
      if (compose.startAtEnd) {
        editor.commands.setTextSelection(editor.state.doc.content.size);
      }
      editor.view.focus();
    });
    return () => window.cancelAnimationFrame(frame);
  }, [editor, compose.to.length, compose.startAtEnd]);

  const buildRequest = useCallback((): ComposeRequest => ({
    accountId,
    to: withPendingAddresses(toList, toInput),
    cc: withPendingAddresses(ccList, ccInput),
    bcc: withPendingAddresses(bccList, bccInput),
    subject,
    htmlBody: appendQuotedHtml(editor?.getHTML() ?? initialContent.editorHtml, quote),
    textBody: appendQuotedText(editor?.getText() ?? "", quote),
    inReplyTo: compose.inReplyTo,
    references: compose.references,
    threadId: compose.threadId,
    draftId: compose.draftId,
    attachments,
  }), [
    accountId,
    toList,
    toInput,
    ccList,
    ccInput,
    bccList,
    bccInput,
    subject,
    attachments,
    editor,
    initialContent.editorHtml,
    quote,
    compose.inReplyTo,
    compose.references,
    compose.threadId,
    compose.draftId,
  ]);
  const latestBuildRequest = useRef(buildRequest);
  latestBuildRequest.current = buildRequest;
  // What the draft looked like when the window opened. Comparing content (not object
  // identity) means opening and closing without typing never leaves a stray draft behind.
  const initial = useRef<string | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const saves = useRef<Promise<unknown>>(Promise.resolve());
  const submitting = useRef(false);
  const dirty = useRef(false);
  const persist = (notify: boolean) => {
    const value = latestBuildRequest.current();
    saves.current = saves.current
      .catch(() => undefined)
      .then(() => api.saveDraft(value, notify, !notify));
    return saves.current;
  };

  useEffect(() => {
    if (!editor) return;
    if (initial.current === null) {
      initial.current = draftFingerprint(buildRequest());
      return;
    }
    if (submitting.current) return;
    if (!dirty.current && revision === 0) {
      if (draftFingerprint(buildRequest()) === initial.current) return;
    }
    dirty.current = true;
    // Each save ships the attachments along; give large ones a longer quiet period.
    const attachmentChars = attachments.reduce(
      (sum, a) => sum + a.dataBase64.length,
      0
    );
    timer.current = window.setTimeout(
      () => void persist(false).catch((e) => toast.error(uiDiagnostic(e))),
      attachmentChars > 1_000_000 ? 1500 : 350
    );
    return () => window.clearTimeout(timer.current);
  }, [
    editor,
    revision,
    accountId,
    toList,
    toInput,
    ccList,
    ccInput,
    bccList,
    bccInput,
    subject,
    attachments,
    buildRequest,
  ]);

  const filesInProgress = useRef(0);
  filesInProgress.current = readingFiles;
  const changed = () =>
    dirty.current ||
    (initial.current !== null && draftFingerprint(latestBuildRequest.current()) !== initial.current);

  // Closing the window (its close button, ⌘W, or an update restart) keeps what was written.
  useEffect(() => {
    const win = getCurrentWindow();
    let stopped = false;
    let unlisten: (() => void) | undefined;
    void win
      .onCloseRequested(async (event) => {
        if (filesInProgress.current) {
          event.preventDefault();
          toast.info(uiText("附件正在读取，请稍后关闭窗口"));
          return;
        }
        if (submitting.current) {
          event.preventDefault();
          return;
        }
        if (!changed()) return;
        event.preventDefault();
        submitting.current = true;
        try {
          window.clearTimeout(timer.current);
          await persist(true);
          await win.destroy();
        } catch (e) {
          toast.error(uiDiagnostic(e));
        } finally {
          submitting.current = false;
        }
      })
      .then((off) => {
        if (stopped) off();
        else unlisten = off;
      })
      .catch(() => {});
    return () => {
      stopped = true;
      unlisten?.();
    };
  }, []);

  // Name the window after the message, as it reads in the Window menu and when switching windows.
  useEffect(() => {
    const title = subject.trim() || composeWindowTitle(compose.mode);
    const timer = window.setTimeout(() => void getCurrentWindow().setTitle(title).catch(() => {}), 250);
    return () => window.clearTimeout(timer);
  }, [subject, compose.mode]);

  const runAiPolish = async (action: string, customInstruction = aiPrompt) => {
    const draftText = editor?.getText().trim() || "";
    if (!draftText && !customInstruction.trim()) {
      toast.info(uiText("请先输入几句想法，或直接在下方输入 AI 协作指令"));
      return;
    }
    aiLast.current = { action, instruction: customInstruction };
    setAiFailure(null);
    setAiPreview(null);
    setAiWritten("");
    setAiBusy(true);
    const job: { stop?: () => void } = {};
    aiRunning.current = job;
    const run = api.aiPolishDraft(
      {
        subject,
        draftHtml: draftText ? editor?.getHTML() ?? "" : "",
        draftText,
        action,
        customInstruction: customInstruction.trim(),
        tone: "professional",
      },
      (piece) => {
        if (aiRunning.current === job) setAiWritten((html) => html + piece);
      }
    );
    job.stop = run.stop;
    try {
      const res = await run.result;
      if (aiRunning.current !== job) return;
      setAiPreview({ ...res, revisedHtml: cleanRevisedHtml(res.revisedHtml) });
    } catch (e) {
      if (aiRunning.current !== job) return;
      const failed = asAiFailure(e);
      if (failed.kind !== "cancelled") setAiFailure(failed);
    } finally {
      if (aiRunning.current === job) {
        aiRunning.current = null;
        setAiBusy(false);
        setAiWritten("");
      }
    }
  };

  const stopAiPolish = () => {
    aiRunning.current?.stop?.();
    aiRunning.current = null;
    setAiBusy(false);
    setAiWritten("");
  };

  const retryAiPolish = (differently = false) => {
    const last = aiLast.current;
    if (!last) return;
    const instruction = differently && !last.instruction.trim() ? uiText("再换个说法润色") : last.instruction;
    void runAiPolish(last.action, instruction);
  };

  // The newest words stay in view while the draft is rewritten.
  useEffect(() => {
    const box = aiWrittenBox.current;
    if (box) box.scrollTop = box.scrollHeight;
  }, [aiWritten]);

  const applyAiPreview = (mode: "replace" | "append") => {
    if (!aiPreview || !editor) return;
    if (aiPreview.revisedSubject && mode === "replace") {
      setSubject(aiPreview.revisedSubject);
    }
    if (mode === "replace") {
      editor.commands.setContent(aiPreview.revisedHtml);
    } else {
      const current = editor.getHTML();
      editor.commands.setContent(`${current}${aiPreview.revisedHtml}`);
    }
    setAiPreview(null);
    setAiPrompt("");
    toast.success(mode === "replace" ? uiText("已应用 AI 优化结果") : uiText("已追加到正文末尾"));
  };

  function handleAttachFiles(files: ArrayLike<File> | null) {
    if (!files) return;
    for (const file of Array.from(files)) {
      const filename = file.name || (file.type.startsWith("image/")
        ? "image." + (file.type.match(/^image\/([a-z0-9]+)$/i)?.[1] ?? "png") : "attachment");
      if (file.size > 20 * 1024 * 1024) {
        toast.error(uiText("附件 {0} 超过 20 MB 限制", filename));
        continue;
      }
      setReadingFiles((n) => n + 1);
      // Keep only one FileReader/base64/IPC payload alive, including across drops.
      attachmentQueue.current = attachmentQueue.current
        .then(() => readAsBase64(file))
        .then(async (b64) => {
          const base = {
            filename,
            mimeType: file.type || "application/octet-stream",
          };
          try {
            // Hand the bytes over once. From here on the draft only carries a token, so
            // autosave no longer ships the whole file on every pause in typing.
            const staged = await api.stageAttachment(b64);
            setAttachments((prev) => [
              ...prev,
              { ...base, dataBase64: "", stagedId: staged.stagedId, size: staged.size },
            ]);
          } catch {
            // Staging is an optimisation; the attachment still travels inline without it.
            setAttachments((prev) => [...prev, { ...base, dataBase64: b64 }]);
          }
        })
        .catch(() => { toast.error(uiText("附件读取失败，请重新选择")); })
        .finally(() => setReadingFiles((n) => n - 1));
    }
  }

  const handleSend = async () => {
    if (submitting.current || checkingDraft.current || readingFiles) return;
    if (receiveOnly) {
      toast.error(uiText("此账号仅收信，请选择其他发件账号"));
      return;
    }
    const request = buildRequest();
    const incomplete = [...request.to, ...request.cc, ...request.bcc].find(incompleteAddress);
    if (incomplete) {
      toast.error(uiText("请核对收件地址「{0}」", incomplete));
      return;
    }
    if (request.to.length + request.cc.length + request.bcc.length === 0) {
      toast.error(uiText("请至少填写一位收件人"));
      return;
    }

    const { htmlBody, textBody } = request;
    const authoredText = editor?.getText() ?? "";

    // One confirmation at most, and only when something is worth a second look; a plain
    // reply goes straight into the undo-send window.
    const accountEmail = (id: string) => accounts.find((a) => a.id === id)?.email ?? id;
    const warnings = sendWarnings({
      opened: {
        accountId: compose.accountId,
        to: compose.to,
        cc: compose.cc,
        bcc: compose.bcc,
        replyNotice: compose.replyNotice,
        isReply: compose.mode === "reply" || compose.mode === "replyAll" || compose.inReplyTo != null,
      },
      sending: {
        accountId: request.accountId,
        to: request.to,
        cc: request.cc,
        bcc: request.bcc,
        subject,
        text: authoredText,
        attachmentCount: attachments.length,
      },
      accountEmail,
    });

    // The keyword check only knows a few words for "attached". With a decision model
    // turned on, it is asked whether the draft speaks of an attachment at all. It answers
    // within moments or not at all, and no answer never holds the message back.
    const alreadyWarned = warnings.some((w) => w.kind === "missingAttachment");
    if (attachments.length === 0 && !alreadyWarned && authoredText.trim()) {
      const requestSnapshot = draftFingerprint(request);
      checkingDraft.current = true;
      const probability = await api.decisionCheckDraft(subject, authoredText).catch(() => null);
      checkingDraft.current = false;
      if (submitting.current) return;
      if (draftFingerprint(latestBuildRequest.current()) !== requestSnapshot) {
        toast.info(uiText("草稿已更改，请核对后重新发送。"));
        return;
      }
      if (modelFlagsMissingAttachment(probability, attachments.length, alreadyWarned)) {
        warnings.push({ kind: "missingAttachment" });
      }
    }

    if (warnings.length) {
      const recipients = concernsRecipients(warnings);
      const rows = [
        { label: uiText("发件账号"), value: accountEmail(request.accountId) },
        { label: uiText("收件人"), value: request.to.join("\n") },
        { label: uiText("抄送"), value: request.cc.join("\n") },
        { label: uiText("密送"), value: request.bcc.join("\n") },
      ].filter((row) => row.value);
      const reason = warnings
        .map((w) =>
          w.kind === "replyNotice"
            ? w.text
            : w.kind === "accountChanged"
            ? uiText("发件账号从 {0} 改成了 {1}。", w.from, w.to)
            : w.kind === "lookalike"
            ? uiText("{0} 和这封邮件里的 {1} 很像，请确认没有输错。", w.address, w.similarTo)
            : w.kind === "missingAttachment"
            ? uiText("正文提到了附件，但还没有添加文件。")
            : uiText("邮件主题是空的。")
        )
        .join("\n");
      const accepted = await confirmMailAction({
        title: recipients ? uiText("确认回复收件人") : uiText("确认发送这封邮件？"),
        reason,
        rows,
        cancel: uiText("返回编辑"),
        accept: uiText("确认发送"),
      });
      if (!accepted) return;
    }
    submitting.current = true;
    setSavingDraft(true);
    window.clearTimeout(timer.current);
    try {
      await saves.current.catch(() => undefined);
      const delaySeconds = settings.sendDelaySeconds;
      const receipt = await api.queueDelivery(
        { ...request, subject: subject.trim() || uiText("(无主题)"), htmlBody, textBody },
        delaySeconds
      );
      // The main window offers the undo and archives the conversation if asked to.
      await reportComposeFinished({
        kind: "queued",
        ...receipt,
        isReply: compose.mode === "reply" || compose.mode === "replyAll",
        threadId: request.threadId ?? null,
      }).catch(() => {});
      await getCurrentWindow().destroy();
    } catch (e) {
      toast.error(uiDiagnostic(e));
      submitting.current = false;
      setSavingDraft(false);
    }
  };

  // Closing keeps what was written; this is the way to throw it away. The main window
  // deletes the draft (the mail it answers stays) and offers the undo.
  const handleDiscard = async () => {
    if (submitting.current || readingFiles) return;
    submitting.current = true;
    setSavingDraft(true);
    window.clearTimeout(timer.current);
    try {
      await saves.current.catch(() => undefined);
      if (compose.draftId) {
        await reportComposeFinished({ kind: "discarded", draftId: compose.draftId }).catch(() => {});
      }
      await getCurrentWindow().destroy();
    } catch (e) {
      toast.error(uiDiagnostic(e));
      submitting.current = false;
      setSavingDraft(false);
    }
  };

  const handleSaveDraft = async () => {
    if (submitting.current || readingFiles) return;
    submitting.current = true;
    setSavingDraft(true);
    window.clearTimeout(timer.current);
    try {
      await persist(true);
      await reportComposeFinished({ kind: "saved" }).catch(() => {});
      await getCurrentWindow().destroy();
    } catch (e) {
      toast.error(uiDiagnostic(e));
      submitting.current = false;
      setSavingDraft(false);
    }
  };

  const handleInlineQuote = () => {
    if (!quote || !editor) return;
    const current = editor.getHTML();
    editor.commands.setContent(`${current}${quoteToInlineEditorHtml(quote)}`);
    setQuote(null);
    setQuoteExpanded(false);
    window.requestAnimationFrame(() => {
      if (!editor.isDestroyed) editor.view.focus();
    });
  };

  const handleRemoveQuote = () => {
    setQuote(null);
    setQuoteExpanded(false);
  };

  // A reply written by AI can be written again from here: another version, shorter, longer.
  const [aiDraftShown, setAiDraftShown] = useState(Boolean(compose.aiReply));
  const draftRedo = useAiDraftRedo(
    editor,
    compose.aiReply,
    accounts.find((a) => a.id === compose.accountId)?.signature ?? ""
  );
  const showDraftBar = aiDraftShown && Boolean(compose.aiReply);

  return (
    <div
      onDragOverCapture={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        e.stopPropagation();
        e.dataTransfer.dropEffect = "copy";
      }}
      onDropCapture={(e) => {
        if (!e.dataTransfer.files.length) return;
        e.preventDefault();
        e.stopPropagation();
        handleAttachFiles(e.dataTransfer.files);
      }}
      onKeyDown={(e) => {
        if (!e.nativeEvent.isComposing && e.nativeEvent.keyCode !== 229 && (e.metaKey || e.ctrlKey) && e.key === "Enter") {
          e.preventDefault();
          void handleSend();
        }
      }}
      className="h-screen w-screen flex flex-col overflow-hidden bg-[var(--waftmail-surface-elevated)] text-[var(--waftmail-ink)]"
    >
      {/* Title bar: drag to move the window; the system close / minimise / zoom buttons sit on the left on Mac */}
      <div
        data-tauri-drag-region
        className={cn(
          "h-[52px] shrink-0 pr-4 flex items-center border-b border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-list-bg)]",
          IS_MAC ? "pl-[84px]" : "pl-4"
        )}
      >
        <span className="pointer-events-none truncate text-[13px] font-semibold text-[var(--waftmail-ink)]">
          {composeWindowTitle(compose.mode)}
        </span>
      </div>

      {compose.replyNotice && <p className="px-4 pt-2 text-xs text-[var(--waftmail-amber)]">{compose.replyNotice}</p>}
      {/* Addressing Rows */}
      <div className="max-h-[48vh] shrink-0 overflow-y-auto waftmail-scroll px-4 py-1.5 divide-y divide-[var(--waftmail-border-subtle)] border-b border-[var(--waftmail-border-subtle)] text-[12.5px]">
        <div className="flex items-center gap-2 py-1.5">
          <span className="w-12 text-[var(--waftmail-ink-3)]">{uiText("发件人")}</span>
          <Popover.Root open={fromPickerOpen} onOpenChange={setFromPickerOpen}>
            <Popover.Trigger asChild>
              <button
                type="button"
                className="flex-1 flex items-center justify-between gap-2 rounded-md px-1.5 py-0.5 -ml-1.5 text-left hover:bg-[var(--waftmail-wash)] transition-colors cursor-default"
              >
                <span className="flex items-center gap-2 min-w-0">
                  {activeAccount && (
                    <AccountIcon account={activeAccount} size={14} />
                  )}
                  <span className="truncate text-[var(--waftmail-ink)]">
                    {activeAccount
                      ? `${activeAccount.displayName} <${activeAccount.email}>`
                      : uiText("选择发件账号")}
                  </span>
                  {receiveOnly && <span className="shrink-0 text-[var(--waftmail-amber)]">{uiText("仅收信")}</span>}
                </span>
                <ChevronDown className="w-3.5 h-3.5 text-[var(--waftmail-ink-3)] shrink-0" />
              </button>
            </Popover.Trigger>
            <Popover.Portal>
              <Popover.Content
                align="start"
                sideOffset={4}
                className="waftmail-popover-content z-[250] w-72 rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-surface-elevated)] p-1 shadow-[var(--waftmail-modal-shadow)]"
              >
                {accounts.map((a) => (
                  <button
                    key={a.id}
                    type="button"
                    disabled={a.serverConfig?.receiveOnly}
                    onClick={() => {
                      setAccountId(a.id);
                      setFromPickerOpen(false);
                    }}
                    className="w-full flex items-center gap-2 rounded-lg px-2.5 py-1.5 text-left hover:bg-[var(--waftmail-wash)] cursor-default"
                  >
                    <AccountIcon account={a} size={15} />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[12px] font-medium text-[var(--waftmail-ink)]">
                        {a.displayName}{a.serverConfig?.receiveOnly && " · " + uiText("仅收信")}
                      </div>
                      <div className="truncate text-[11px] text-[var(--waftmail-ink-3)]">
                        {a.email}
                      </div>
                    </div>
                    {a.id === accountId && (
                      <Check className="w-3.5 h-3.5 text-[var(--waftmail-accent)]" />
                    )}
                  </button>
                ))}
              </Popover.Content>
            </Popover.Portal>
          </Popover.Root>
        </div>

        <RecipientField label={uiText("收件人")} addresses={toList} input={toInput}
          setAddresses={setToList} setInput={setToInput} autoFocus={compose.to.length === 0}>
          <div className="flex items-center gap-2 shrink-0">
            {!showCc && (
              <button
                type="button"
                onClick={() => setShowCc(true)}
                className="text-[11.5px] text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)]"
              >
                {uiText("抄送")}
              </button>
            )}
            {!showBcc && (
              <button
                type="button"
                onClick={() => setShowBcc(true)}
                className="text-[11.5px] text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)]"
              >
                {uiText("密送")}
              </button>
            )}
          </div>
        </RecipientField>
        {showCc && <RecipientField label={uiText("抄送")} addresses={ccList} input={ccInput}
          setAddresses={setCcList} setInput={setCcInput} autoFocus={compose.cc.length === 0} />}
        {showBcc && <RecipientField label={uiText("密送")} addresses={bccList} input={bccInput}
          setAddresses={setBccList} setInput={setBccInput} autoFocus={compose.bcc.length === 0} />}

        <div className="flex items-center gap-2 py-1.5">
          <span className="w-12 text-[var(--waftmail-ink-3)]">{uiText("主题")}</span>
          <input
            value={subject}
            onChange={(e) => setSubject(e.target.value)}
            placeholder={uiText("邮件主题")}
            className="flex-1 bg-transparent text-[13px] font-medium text-[var(--waftmail-ink)] outline-none"
          />
        </div>
      </div>

      {/* Body */}
      <div className="relative flex-1 min-h-0 flex flex-col">
      <div
        data-has-reply-quote={quote ? "true" : undefined}
        onPasteCapture={(e) => {
          const { files, types } = e.clipboardData;
          if (!files.length) return;
          handleAttachFiles(files);
          // Preserve rich text with embedded images. File copies can also carry local paths.
          if (Array.from(files).every((file) => file.type.startsWith("image/")) &&
              (types.includes("text/plain") || types.includes("text/html"))) return;
          e.preventDefault();
          e.stopPropagation();
        }}
        className={cn(
          "flex-1 overflow-y-auto waftmail-scroll px-4 py-3 bg-[var(--waftmail-paper)]",
          showDraftBar && "pb-14"
        )}
      >
        <div className="relative">
          <motion.div
            animate={{ opacity: draftRedo.busy ? 0 : 1 }}
            transition={{ duration: 0.16, ease: EASE_APPLE }}
            aria-hidden={draftRedo.busy ? true : undefined}
          >
            <EditorContent editor={editor} />
          </motion.div>
          <AnimatePresence>
            {draftRedo.busy && <AiDraftWriting key="writing" text={draftRedo.written} />}
          </AnimatePresence>
        </div>

        {quote && (
          <div data-reply-quote className="mt-3 pt-2.5 border-t border-[var(--waftmail-border-subtle)]">
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                aria-expanded={quoteExpanded}
                onClick={() => setQuoteExpanded((open) => !open)}
                className="inline-flex items-center gap-1.5 rounded-full border border-[var(--waftmail-border)] bg-[var(--waftmail-wash)] hover:bg-[var(--waftmail-wash-strong)] px-2.5 py-0.5 text-[11.5px] font-medium text-[var(--waftmail-ink-2)] transition-colors cursor-default"
              >
                <MoreHorizontal className="w-3.5 h-3.5 text-[var(--waftmail-ink-3)]" />
                <span>{quoteExpanded ? uiText("收起引用原文") : uiText("展开引用原文")}</span>
              </button>

              <div className="ml-auto flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={handleInlineQuote}
                  className="rounded-md px-2 py-0.5 text-[11px] text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)] transition-colors cursor-default"
                >
                  {uiText("移入正文编辑")}
                </button>
                <button
                  type="button"
                  aria-label={uiText("移除引用")}
                  onClick={handleRemoveQuote}
                  className="inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] text-[var(--waftmail-ink-3)] hover:bg-[var(--waftmail-wash)] hover:text-[var(--waftmail-ink)] transition-colors cursor-default"
                >
                  <Trash2 className="w-3 h-3" />
                  <span>{uiText("移除引用")}</span>
                </button>
              </div>
            </div>

            {quoteExpanded && (
              <div
                data-reply-quote-body
                onClick={(event) => {
                  if ((event.target as HTMLElement | null)?.closest("a")) {
                    event.preventDefault();
                  }
                }}
                className="mt-2.5 rounded-xl border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-surface)] px-3 py-2.5 text-[12.5px] leading-relaxed text-[var(--waftmail-ink-2)] waftmail-selectable"
              >
                {quote.attribution && (
                  <div className="mb-1.5 text-[11.5px] text-[var(--waftmail-ink-3)]">
                    {quote.attribution}
                  </div>
                )}
                <blockquote
                  className="waftmail-reply-quote-preview border-l-2 border-[var(--waftmail-border-strong)] pl-3 overflow-x-auto"
                  dangerouslySetInnerHTML={{ __html: quote.html }}
                />
              </div>
            )}
          </div>
        )}
      </div>
      <div className="pointer-events-none absolute inset-x-0 bottom-3 flex justify-center">
        <AnimatePresence>
          {showDraftBar && (
            <AiDraftBar
              key="ai-draft-bar"
              redo={draftRedo}
              onSetup={() => {
                draftRedo.clearFailure();
                setAiOpen(true);
                setAiFixing(true);
              }}
              onDismiss={() => setAiDraftShown(false)}
            />
          )}
        </AnimatePresence>
      </div>
      </div>

      {/* Attachments Strip */}
      <AnimatePresence initial={false}>
        {attachments.length > 0 && (
          <motion.div
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ duration: 0.15, ease: EASE_APPLE }}
            className="overflow-hidden border-t border-[var(--waftmail-border-subtle)]"
          >
            <div className="max-h-[25vh] overflow-y-auto waftmail-scroll px-4 py-1.5 flex flex-wrap gap-1.5">
              {attachments.map((att, idx) => (
                <span
                  key={`${att.filename}-${idx}`}
                  className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-[var(--waftmail-border)] bg-[var(--waftmail-wash)] px-2 py-1 text-[11.5px]"
                >
                  <Paperclip className="w-3 h-3 shrink-0" />
                  <span className="truncate" title={att.filename}>{att.filename}</span>
                  <button
                    type="button"
                    onClick={() =>
                      setAttachments((prev) =>
                        prev.filter((_, i) => i !== idx)
                      )
                    }
                  >
                    ×
                  </button>
                </span>
              ))}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Collapsible AI Co-Writing & Polishing Drawer */}
      <AnimatePresence initial={false}>
        {aiOpen && (
          <motion.div
            key="compose-ai-drawer"
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ duration: 0.16, ease: EASE_APPLE }}
            className="overflow-hidden border-t border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-list-bg)]"
          >
            <div className="px-3.5 py-2.5 space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-[var(--waftmail-ink)]">
                  <Sparkles className="w-3.5 h-3.5 text-[var(--waftmail-accent)]" />
                  <span>{uiText("AI 协同整理与润色")}</span>
                </div>
                <button
                  type="button"
                  onClick={() => void requestSettings("ai")}
                  className="text-[11px] font-medium text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] cursor-default"
                >
                  {aiUsable ? aiConfig?.model : uiText("未配置")}
                </button>
              </div>

              {(!aiUsable || aiFixing) ? (
                <AiQuickSetup
                  intro={
                    aiFixing && aiFailure
                      ? uiDiagnostic(aiFailure.message)
                      : uiText("选一个 AI 服务，粘贴它的密钥，就能一起整理和润色这封信。")
                  }
                  onReady={() => {
                    setAiFixing(false);
                    if (aiFailure) retryAiPolish();
                  }}
                />
              ) : (
              <>
              {/* Quick Polish Chips */}
              <div className="flex flex-wrap gap-1">
                {AI_POLISH_ACTIONS.map((act) => (
                  <button
                    key={act.id}
                    type="button"
                    disabled={aiBusy}
                    onClick={() => void runAiPolish(act.id)}
                    className="rounded-full border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-surface)] hover:bg-[var(--waftmail-wash-strong)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)] transition-colors press-scale cursor-default disabled:opacity-50"
                  >
                    {uiText(act.label)}
                  </button>
                ))}
              </div>

              {/* Custom Collaborative Instruction */}
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void runAiPolish("custom", aiPrompt);
                }}
                className="flex items-center gap-1.5 rounded-xl border border-[var(--waftmail-border)] bg-[var(--waftmail-paper)] px-2.5 py-1"
              >
                <Wand2 className="w-3.5 h-3.5 text-[var(--waftmail-ink-3)] shrink-0" />
                <input
                  value={aiPrompt}
                  onChange={(e) => setAiPrompt(e.target.value)}
                  disabled={aiBusy}
                  placeholder={uiText("告诉 AI 怎么一起改写，例如：语气更委婉，加上周五前给答复…")}
                  className="flex-1 bg-transparent text-[12px] text-[var(--waftmail-ink)] outline-none placeholder:text-[var(--waftmail-ink-3)]"
                />
                <PressButton
                  type="submit"
                  variant="primary"
                  size="sm"
                  disabled={aiBusy || !aiPrompt.trim()}
                  className="h-6 rounded-lg px-2.5 text-[11px]"
                >
                  {aiBusy ? uiText("生成中…") : uiText("执行")}
                </PressButton>
              </form>

              {aiFailure && !aiBusy && (
                <AiFailureNotice
                  failure={aiFailure}
                  onRetry={() => retryAiPolish()}
                  onSetup={() => setAiFixing(true)}
                />
              )}

              {aiBusy && (
                <div className="space-y-1.5">
                  <div
                    ref={aiWrittenBox}
                    data-ai-writing
                    aria-live="polite"
                    className="max-h-36 overflow-y-auto waftmail-scroll rounded-xl border border-[var(--waftmail-border-subtle)] bg-[var(--waftmail-paper)] px-3 py-2 text-[12.5px] leading-relaxed text-[var(--waftmail-ink)] whitespace-pre-wrap break-words"
                  >
                    {partialHtmlText(aiWritten) || (
                      <span className="text-[11px] text-[var(--waftmail-accent-text)] animate-pulse">
                        {uiText("AI 正在改写…")}
                      </span>
                    )}
                  </div>
                  <div className="flex justify-end">
                    <PressButton size="sm" variant="subtle" onClick={stopAiPolish} className="rounded-lg">
                      <Square className="w-3 h-3 fill-current" />
                      {uiText("停止")}
                    </PressButton>
                  </div>
                </div>
              )}

              {/* AI Preview Diff/Suggestion Sheet */}
              <AnimatePresence initial={false}>
                {aiPreview && (
                  <motion.div
                    key="ai-preview"
                    initial={{ opacity: 0, y: 4 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: 2 }}
                    transition={TRANSITION_FAST}
                    className="rounded-xl border border-[var(--waftmail-border-strong)] bg-[var(--waftmail-paper)] p-3 space-y-2 shadow-[var(--waftmail-shadow-sm)]"
                  >
                    <div className="flex items-center justify-between gap-2 text-[11px]">
                      <span className="font-medium text-[var(--waftmail-accent-text)]">
                        {aiPreview.changeSummary}
                      </span>
                      <button
                        type="button"
                        onClick={() => setAiPreview(null)}
                        className="text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)] cursor-default"
                      >
                        {uiText("关闭预览")}
                      </button>
                    </div>

                    {aiPreview.revisedSubject && (
                      <div className="text-[11.5px] font-medium text-[var(--waftmail-ink)] bg-[var(--waftmail-wash)] rounded-md px-2 py-1">
                        {uiText("建议主题：{0}", aiPreview.revisedSubject)}
                      </div>
                    )}

                    {/* The draft as it will read, links and formatting included; nothing in it opens. */}
                    <div
                      data-ai-preview
                      onClickCapture={(e) => e.preventDefault()}
                      className="waftmail-ai-preview max-h-36 overflow-y-auto waftmail-scroll text-[12.5px] leading-relaxed text-[var(--waftmail-ink)] waftmail-selectable"
                      dangerouslySetInnerHTML={{ __html: aiPreview.revisedHtml }}
                    />

                    <div className="flex items-center justify-end gap-1.5 pt-1">
                      <PressButton
                        size="sm"
                        onClick={() => retryAiPolish(true)}
                        disabled={aiBusy}
                      >
                        <RotateCcw className="w-3 h-3" />
                        <span>{uiText("换一版")}</span>
                      </PressButton>
                      <PressButton
                        size="sm"
                        variant="subtle"
                        onClick={() => applyAiPreview("append")}
                      >
                        {uiText("追加到正文")}
                      </PressButton>
                      <PressButton
                        size="sm"
                        variant="primary"
                        onClick={() => applyAiPreview("replace")}
                      >
                        <Check className="w-3 h-3" />
                        <span>{uiText("采用替换")}</span>
                      </PressButton>
                    </div>
                  </motion.div>
                )}
              </AnimatePresence>
              </>
              )}
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Formatting & Send Toolbar */}
      <div className="px-3 py-2 border-t border-[var(--waftmail-border-subtle)] flex flex-wrap items-center gap-2 bg-[var(--waftmail-list-bg)]">
        <div className="flex items-center gap-0.5 whitespace-nowrap">
          <PressButton
            size="icon"
            tooltip={uiText("粗体")}
            aria-pressed={activeFormats?.bold ?? false}
            onClick={() => editor?.chain().focus().toggleBold().run()}
            className="aria-pressed:bg-[var(--waftmail-wash-strong)]"
          >
            <Bold className="w-3.5 h-3.5" />
          </PressButton>
          <PressButton
            size="icon"
            tooltip={uiText("斜体")}
            aria-pressed={activeFormats?.italic ?? false}
            onClick={() => editor?.chain().focus().toggleItalic().run()}
            className="aria-pressed:bg-[var(--waftmail-wash-strong)]"
          >
            <Italic className="w-3.5 h-3.5" />
          </PressButton>
          <PressButton
            size="icon"
            tooltip={uiText("下划线")}
            aria-pressed={activeFormats?.underline ?? false}
            onClick={() => editor?.chain().focus().toggleUnderline().run()}
            className="aria-pressed:bg-[var(--waftmail-wash-strong)]"
          >
            <UnderlineIcon className="w-3.5 h-3.5" />
          </PressButton>
          <PressButton
            size="icon"
            tooltip={uiText("项目符号列表")}
            aria-pressed={activeFormats?.bulletList ?? false}
            onClick={() => editor?.chain().focus().toggleBulletList().run()}
            className="aria-pressed:bg-[var(--waftmail-wash-strong)]"
          >
            <List className="w-3.5 h-3.5" />
          </PressButton>
          <PressButton
            size="icon"
            tooltip={uiText("编号列表")}
            aria-pressed={activeFormats?.orderedList ?? false}
            onClick={() =>
              editor?.chain().focus().toggleOrderedList().run()
            }
            className="aria-pressed:bg-[var(--waftmail-wash-strong)]"
          >
            <ListOrdered className="w-3.5 h-3.5" />
          </PressButton>

          <PressButton size="icon" tooltip={uiText("添加附件")} onClick={() => attachmentInput.current?.click()}>
            <Paperclip className="w-3.5 h-3.5" />
          </PressButton>
          <input
            ref={attachmentInput}
            type="file"
            multiple
            hidden
            onChange={(event) => {
              handleAttachFiles(event.currentTarget.files);
              event.currentTarget.value = "";
            }}
          />

          <div className="mx-1 h-3.5 w-px bg-[var(--waftmail-border)]" />

          <PressButton
            size="sm"
            onClick={() => setAiOpen((v) => !v)}
            className={cn(
              "rounded-full px-2.5 text-[11.5px]",
              aiOpen
                ? "bg-[var(--waftmail-accent-soft)] text-[var(--waftmail-accent-text)]"
                : "text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-ink)]"
            )}
          >
            <Sparkles className="w-3.5 h-3.5" />
            <span>{uiText("AI 润色整理")}</span>
          </PressButton>
        </div>

        <div className="ml-auto flex items-center gap-1.5 whitespace-nowrap">
          <PressButton
            variant="ghost"
            size="sm"
            tooltip={uiText("舍弃草稿")}
            data-discard-draft
            disabled={savingDraft || readingFiles > 0}
            onClick={() => void handleDiscard()}
            className="rounded-full text-[var(--waftmail-ink-2)] hover:text-[var(--waftmail-red)]"
          >
            <Trash2 className="w-3.5 h-3.5" />
            <span>{uiText("舍弃")}</span>
          </PressButton>

          <PressButton
            variant="ghost"
            size="sm"
            tooltip={uiText("保存草稿")}
            disabled={savingDraft || readingFiles > 0}
            onClick={() => void handleSaveDraft()}
            className="rounded-full text-[var(--waftmail-ink-2)]"
          >
            <Save className="w-3.5 h-3.5" />
            <span>{savingDraft ? uiText("保存中…") : uiText("存草稿")}</span>
          </PressButton>

          <PressButton
            variant="primary"
            size="md"
            disabled={receiveOnly || readingFiles > 0}
            onClick={() => void handleSend()}
            className="rounded-full px-4"
          >
            <Send className="w-3.5 h-3.5" />
            <span>{uiText("发送 ({0})", SEND_SHORTCUT)}</span>
          </PressButton>
        </div>
      </div>
    </div>
  );
}
