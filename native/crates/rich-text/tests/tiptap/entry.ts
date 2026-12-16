// Page side of the TipTap reference harness (see run.mjs). Runs the compose window's exact
// editor configuration (src/components/ComposeWindow.tsx) in a real browser engine and
// reports what TipTap produces, so the native editor can be compared with it.
//
// Every entry point is synchronous and returns a JSON string, because the engine drivers
// evaluate expressions without awaiting promises.

import { Editor, getHTMLFromFragment } from "@tiptap/react";
import StarterKit from "@tiptap/starter-kit";
import Underline from "@tiptap/extension-underline";
import Link from "@tiptap/extension-link";
import Placeholder from "@tiptap/extension-placeholder";
import TextAlign from "@tiptap/extension-text-align";
import { TextStyle } from "@tiptap/extension-text-style";
import Color from "@tiptap/extension-color";
import { AllSelection, NodeSelection, Selection, TextSelection, type EditorState } from "@tiptap/pm/state";
import { DOMParser as PMDOMParser, type Node as PMNode } from "@tiptap/pm/model";
import { quoteToInlineEditorHtml } from "@/lib/reply";
import type { QuotedReply } from "@/types/mail";

// The placeholder as the compose window shows it on macOS in Chinese. It only affects
// decorations, never the document.
const PLACEHOLDER = "输入正文内容…（支持 ⌘↩ 发送）";

// A controllable clock: transactions take their time from Date.now(), and the undo history
// groups changes closer than 500 ms. Every operation happens at the same instant unless a
// scenario advances the clock with a "tick".
const realDateNow = Date.now.bind(Date);
let fakeNow = 1_800_000_000_000;
Date.now = () => fakeNow;

function makeEditor(content: string, pastedImages?: string[]): Editor {
  const element = document.createElement("div");
  document.body.appendChild(element);
  return new Editor({
    element,
    extensions: [
      StarterKit.configure({ link: false, underline: false }),
      Underline,
      Link.configure({ openOnClick: false }),
      TextStyle,
      Color,
      TextAlign.configure({ types: ["heading", "paragraph"] }),
      Placeholder.configure({ placeholder: PLACEHOLDER }),
    ],
    editorProps: {
      // Same decision as the compose window: image files go to the host, never into the text.
      handlePaste: (_view, event) => {
        const clipboard = event.clipboardData;
        if (!clipboard) return false;
        const images = Array.from(clipboard.files).filter((file) => file.type.startsWith("image/"));
        if (images.length === 0) return false;
        pastedImages?.push(...images.map((file) => file.name));
        return !clipboard.types.includes("text/plain") && !clipboard.types.includes("text/html");
      },
    },
    content,
  });
}

function destroy(editor: Editor) {
  const element = editor.view.dom.parentElement;
  editor.destroy();
  element?.remove();
}

function html(editor: Editor, doc: PMNode = editor.state.doc): string {
  return getHTMLFromFragment(doc.content, editor.schema);
}

function attrsOf(spec: Record<string, any> | undefined) {
  const out: Record<string, unknown> = {};
  for (const [name, attr] of Object.entries(spec ?? {})) {
    const value = (attr as any)?.default;
    out[name] = typeof value === "function" ? "<function>" : value === undefined ? "<required>" : value;
  }
  return out;
}

function describeSchema(editor: Editor) {
  const schema = editor.schema;
  const parser = PMDOMParser.fromSchema(schema);
  const nodeSpecs: Record<string, unknown> = {};
  for (const [name, type] of Object.entries(schema.nodes)) {
    const spec = type.spec;
    nodeSpecs[name] = {
      content: spec.content ?? null,
      group: spec.group ?? null,
      marks: spec.marks ?? null,
      defining: spec.defining ?? null,
      isolating: spec.isolating ?? null,
      code: spec.code ?? null,
      whitespace: type.whitespace,
      inline: type.isInline,
      atom: type.isAtom,
      selectable: spec.selectable ?? null,
      draggable: spec.draggable ?? null,
      attrs: attrsOf(spec.attrs),
    };
  }
  const markSpecs: Record<string, unknown> = {};
  for (const [name, type] of Object.entries(schema.marks)) {
    const spec = type.spec;
    markSpecs[name] = {
      inclusive: spec.inclusive ?? null,
      excludes: spec.excludes ?? null,
      spanning: spec.spanning ?? null,
      code: spec.code ?? null,
      rank: type.rank,
      attrs: attrsOf(spec.attrs),
    };
  }
  const parseRules = parser.rules.map((rule: any) => ({
    tag: rule.tag ?? null,
    style: rule.style ?? null,
    priority: rule.priority ?? null,
    node: rule.node ?? null,
    mark: rule.mark ?? null,
    context: rule.context ?? null,
    consuming: rule.consuming ?? null,
    ignore: rule.ignore ?? null,
    skip: rule.skip ?? null,
    closeParent: rule.closeParent ?? null,
    preserveWhitespace: rule.preserveWhitespace ?? null,
    contentElement: typeof rule.contentElement === "string" ? rule.contentElement : rule.contentElement ? "<function>" : null,
    hasGetAttrs: typeof rule.getAttrs === "function",
    hasGetContent: typeof rule.getContent === "function",
    hasClearMark: typeof rule.clearMark === "function",
  }));
  return {
    nodes: Object.keys(schema.nodes),
    marks: Object.keys(schema.marks),
    topNode: schema.topNodeType.name,
    normalizeLists: (parser as any).normalizeLists,
    matchedStyles: (parser as any).matchedStyles,
    parseRules,
    nodeSpecs,
    markSpecs,
  };
}

function environment() {
  return { userAgent: navigator.userAgent, platform: navigator.platform };
}

type ImportCase = { name: string; html: string };

function importOne(input: string) {
  const editor = makeEditor(input);
  try {
    const result: Record<string, unknown> = {
      html: editor.getHTML(),
      text: editor.getText(),
      json: editor.getJSON(),
      isEmpty: editor.isEmpty,
    };
    // A selection-only transaction, as focusing the editor dispatches one (TipTap's focus
    // events): the trailing-node plugin appends its paragraph on the first transaction.
    editor.view.dispatch(editor.state.tr.setSelection(TextSelection.atStart(editor.state.doc)));
    result.html_after_noop = editor.getHTML();
    result.text_after_noop = editor.getText();
    return result;
  } finally {
    destroy(editor);
  }
}

function runImport(casesJson: string): string {
  const cases: ImportCase[] = JSON.parse(casesJson);
  const probe = makeEditor("");
  const schema = describeSchema(probe);
  destroy(probe);
  const out = cases.map((c) => {
    try {
      return { name: c.name, input: c.html, ...importOne(c.html) };
    } catch (error) {
      return { name: c.name, input: c.html, error: String((error as Error)?.stack || error) };
    }
  });
  return JSON.stringify({ environment: environment(), schema, cases: out });
}

type QuoteCase = { name: string; current?: string; quote: QuotedReply };

/** The inline quote HTML that the compose window's "quote inline" button puts into the editor. */
function runQuotes(casesJson: string): string {
  const cases: QuoteCase[] = JSON.parse(casesJson);
  const out: Array<Record<string, unknown>> = [];
  for (const c of cases) {
    const inline = quoteToInlineEditorHtml(c.quote);
    out.push({ name: `quote/${c.name}/inline`, input: inline, ...importOne(inline) });
    const combined = `${c.current ?? "<p>好的，收到。</p>"}${inline}`;
    out.push({ name: `quote/${c.name}/with-current`, input: combined, ...importOne(combined) });
  }
  return JSON.stringify(out);
}

// ---------------------------------------------------------------------------------------
// Editing scenarios

const CARET = "‸";
const ANCHOR = "⟦";
const HEAD = "⟧";

function placeSelection(editor: Editor) {
  const doc = editor.state.doc;
  const found: Array<{ ch: string; pos: number }> = [];
  doc.descendants((node, pos) => {
    if (!node.isText) return true;
    const text = node.text!;
    for (let i = 0; i < text.length; i++) {
      const ch = text[i];
      if (ch === CARET || ch === ANCHOR || ch === HEAD) found.push({ ch, pos: pos + i });
    }
    return false;
  });
  if (found.length === 0) return;
  const tr = editor.state.tr;
  for (const marker of [...found].sort((a, b) => b.pos - a.pos)) tr.delete(marker.pos, marker.pos + 1);
  const finalPos = (marker: { pos: number }) => marker.pos - found.filter((m) => m.pos < marker.pos).length;
  const caret = found.find((m) => m.ch === CARET);
  const anchor = found.find((m) => m.ch === ANCHOR);
  const head = found.find((m) => m.ch === HEAD);
  if (caret) tr.setSelection(TextSelection.create(tr.doc, finalPos(caret)));
  else if (anchor && head) tr.setSelection(TextSelection.create(tr.doc, finalPos(anchor), finalPos(head)));
  tr.setMeta("addToHistory", false);
  editor.view.dispatch(tr);
}

function describeSelection(state: EditorState) {
  const sel = state.selection;
  const type = sel instanceof AllSelection ? "all" : sel instanceof NodeSelection ? "node" : sel instanceof TextSelection ? "text" : sel.constructor.name;
  return {
    type,
    anchor: sel.anchor,
    head: sel.head,
    from: sel.from,
    to: sel.to,
    storedMarks: state.storedMarks ? state.storedMarks.map((m) => ({ type: m.type.name, attrs: m.attrs })) : null,
    marksAtCaret: sel.empty ? sel.$from.marks().map((m) => m.type.name) : null,
  };
}

/**
 * The document with the selection written into it as marker characters: a caret as ‸, a
 * range as ⟦ at the anchor and ⟧ at the head. The markers are plain text nodes without
 * marks, so a marker inside bold text splits the <strong>. Only text selections inside
 * textblocks get markers.
 */
function htmlWithMarkers(editor: Editor): string | null {
  const state = editor.state;
  const sel = state.selection;
  if (!(sel instanceof TextSelection) || !sel.$anchor.parent.inlineContent || !sel.$head.parent.inlineContent) return null;
  const tr = state.tr;
  const insert = (pos: number, ch: string) => tr.insert(pos, state.schema.text(ch));
  if (sel.empty) insert(sel.head, CARET);
  else if (sel.head > sel.anchor) {
    insert(sel.head, HEAD);
    insert(sel.anchor, ANCHOR);
  } else {
    insert(sel.anchor, ANCHOR);
    insert(sel.head, HEAD);
  }
  return html(editor, tr.doc);
}

const SHIFTED_DIGITS: Record<string, string> = { "1": "!", "2": "@", "3": "#", "4": "$", "5": "%", "6": "^", "7": "&", "8": "*", "9": "(", "0": ")" };
// What macOS (US layout) reports as `key` with Option held.
const OPTION_CHARS: Record<string, string> = {
  "0": "º", "1": "¡", "2": "™", "3": "£", "4": "¢", "5": "∞", "6": "§", "7": "¶", "8": "•", "9": "ª",
  a: "å", b: "∫", c: "ç", d: "∂", e: "Dead", f: "ƒ", z: "Ω", h: "˙", k: "˚", l: "¬", r: "®", s: "ß", j: "∆",
};
const NAMED_KEYS: Record<string, [string, number]> = {
  Enter: ["Enter", 13], Backspace: ["Backspace", 8], Delete: ["Delete", 46], Tab: ["Tab", 9], Escape: ["Escape", 27],
  ArrowLeft: ["ArrowLeft", 37], ArrowUp: ["ArrowUp", 38], ArrowRight: ["ArrowRight", 39], ArrowDown: ["ArrowDown", 40],
  Home: ["Home", 36], End: ["End", 35], Space: ["Space", 32],
};

function keyboardEvent(spec: string): KeyboardEvent {
  const parts = spec.split("-");
  let base = parts.pop()!;
  if (base === "" && parts[parts.length - 1] === "") base = "-";
  const mods = new Set(parts.map((p) => p.toLowerCase()));
  const metaKey = mods.has("mod") || mods.has("meta") || mods.has("cmd");
  const ctrlKey = mods.has("ctrl");
  const altKey = mods.has("alt");
  const shiftKey = mods.has("shift");
  let key: string, code: string, keyCode: number;
  if (NAMED_KEYS[base]) {
    [code, keyCode] = NAMED_KEYS[base];
    key = base === "Space" ? " " : base;
  } else if (/^[a-zA-Z]$/.test(base)) {
    const lower = base.toLowerCase();
    code = "Key" + lower.toUpperCase();
    keyCode = lower.toUpperCase().charCodeAt(0);
    key = altKey ? OPTION_CHARS[lower] ?? lower : shiftKey ? lower.toUpperCase() : lower;
  } else if (/^[0-9]$/.test(base)) {
    code = "Digit" + base;
    keyCode = base.charCodeAt(0);
    key = altKey ? OPTION_CHARS[base] ?? base : shiftKey ? SHIFTED_DIGITS[base] : base;
  } else {
    throw new Error("unknown key " + spec);
  }
  return new KeyboardEvent("keydown", { key, code, keyCode, which: keyCode, metaKey, ctrlKey, altKey, shiftKey, bubbles: true, cancelable: true } as KeyboardEventInit);
}

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });
const words = new Intl.Segmenter(undefined, { granularity: "word" });

/** What the browser itself does with a key the editor leaves alone, as a transaction. */
function emulateNative(editor: Editor, spec: string): string | null {
  const state = editor.state;
  const sel = state.selection;
  const parts = spec.split("-");
  const base = parts[parts.length - 1];
  const mods = new Set(parts.slice(0, -1).map((p) => p.toLowerCase()));
  if (base !== "Backspace" && base !== "Delete") return null;
  if (!sel.empty) {
    editor.view.dispatch(state.tr.deleteSelection().scrollIntoView());
    return "deleteSelection";
  }
  const $pos = sel.$from;
  if (!$pos.parent.inlineContent) return "nothing";
  const start = $pos.start();
  const offset = $pos.parentOffset;
  const text = $pos.parent.textBetween(0, $pos.parent.content.size, undefined, "￼");
  let from = $pos.pos, to = $pos.pos, kind: string;
  if (base === "Backspace") {
    if (offset === 0) return "nothing";
    if (mods.has("mod") || mods.has("meta")) {
      from = start;
      kind = "deleteToLineStart";
    } else if (mods.has("alt")) {
      let wordStart = 0;
      for (const seg of words.segment(text.slice(0, offset))) if (seg.isWordLike) wordStart = seg.index;
      from = start + wordStart;
      kind = "deleteWordBackward";
    } else {
      let last = 0;
      for (const seg of graphemes.segment(text.slice(0, offset))) last = seg.index;
      from = start + last;
      kind = "deleteGraphemeBackward";
    }
  } else {
    if (offset === $pos.parent.content.size) return "nothing";
    if (mods.has("alt")) {
      const rest = text.slice(offset);
      let end = rest.length;
      for (const seg of words.segment(rest)) if (seg.isWordLike) { end = seg.index + seg.segment.length; break; }
      to = $pos.pos + end;
      kind = "deleteWordForward";
    } else {
      const first = graphemes.segment(text.slice(offset))[Symbol.iterator]().next().value;
      to = $pos.pos + (first ? first.segment.length : 1);
      kind = "deleteGraphemeForward";
    }
  }
  editor.view.dispatch(state.tr.delete(from, to).scrollIntoView());
  return kind;
}

function typeText(editor: Editor, text: string) {
  const view = editor.view;
  for (const ch of Array.from(text)) {
    const { from, to } = view.state.selection;
    // As when ProseMirror reads typed text from the DOM: the caret ends up after the new
    // text, also when the selection was a whole-document or node selection.
    const deflt = () => {
      const tr = view.state.tr.insertText(ch, from, to);
      if (!(tr.selection instanceof TextSelection)) tr.setSelection(Selection.near(tr.doc.resolve(tr.mapping.map(to)), -1));
      return tr;
    };
    if (!view.someProp("handleTextInput", (f: any) => f(view, from, to, ch, deflt))) view.dispatch(deflt());
  }
}

type Op = [string, ...any[]];
type Scenario = { name: string; html: string; ops: Op[] };

function runScenario(sc: Scenario) {
  fakeNow = 1_800_000_000_000;
  const pastedImages: string[] = [];
  const editor = makeEditor(sc.html, pastedImages);
  try {
    placeSelection(editor);
    // Long after the setup, so the first edit never joins the marker removal.
    fakeNow += 10_000;
    const initial = htmlWithMarkers(editor);
    const keys: Array<Record<string, unknown>> = [];
    const clipboard: Array<Record<string, unknown>> = [];
    const commands: Array<Record<string, unknown>> = [];
    for (const op of sc.ops) {
      const [kind, ...args] = op;
      if (kind === "type") typeText(editor, args[0]);
      else if (kind === "key") {
        const event = keyboardEvent(args[0]);
        editor.view.dom.dispatchEvent(event);
        const handled = event.defaultPrevented;
        const emulated = handled ? null : emulateNative(editor, args[0]);
        keys.push({ key: args[0], handled, emulated });
      } else if (kind === "paste_html") {
        const ok = editor.view.pasteHTML(args[0]);
        commands.push({ op: "paste_html", result: ok });
      } else if (kind === "paste_text") {
        const ok = editor.view.pasteText(args[0]);
        commands.push({ op: "paste_text", result: ok });
      } else if (kind === "command") {
        const [name, ...rest] = args;
        const ok = (editor.chain().focus() as any)[name](...rest).run();
        commands.push({ op: name, args: rest, result: ok });
      } else if (kind === "copy") {
        const slice = editor.state.selection.content();
        const { dom, text } = editor.view.serializeForClipboard(slice);
        clipboard.push({
          html: dom.innerHTML,
          text,
          openStart: slice.openStart,
          openEnd: slice.openEnd,
          slice: slice.content.toJSON(),
          textBetween: editor.state.doc.textBetween(editor.state.selection.from, editor.state.selection.to, "\n\n"),
        });
      } else if (kind === "tick") fakeNow += Number(args[0]);
      else if (kind === "select") {
        // ["select", anchor, head] with ProseMirror positions, or ["select", "all"].
        const tr = editor.state.tr;
        if (args[0] === "all") tr.setSelection(new AllSelection(tr.doc));
        else tr.setSelection(TextSelection.create(tr.doc, args[0], args[1] ?? args[0]));
        editor.view.dispatch(tr);
      } else throw new Error("unknown op " + kind);
    }
    return {
      name: sc.name,
      html: sc.html,
      ops: sc.ops,
      initial,
      result: htmlWithMarkers(editor),
      html_plain: editor.getHTML(),
      text: editor.getText(),
      json: editor.getJSON(),
      selection: describeSelection(editor.state),
      clipboard,
      keys,
      commands,
      pastedImages,
      active: {
        bold: editor.isActive("bold"),
        italic: editor.isActive("italic"),
        underline: editor.isActive("underline"),
        bulletList: editor.isActive("bulletList"),
        orderedList: editor.isActive("orderedList"),
      },
    };
  } finally {
    destroy(editor);
  }
}

function runScenarios(json: string): string {
  const scenarios: Scenario[] = JSON.parse(json);
  const out = scenarios.map((sc) => {
    try {
      return runScenario(sc);
    } catch (error) {
      return { name: sc.name, html: sc.html, ops: sc.ops, error: String((error as Error)?.stack || error) };
    }
  });
  return JSON.stringify({ environment: environment(), cases: out });
}

export { environment, runImport, runQuotes, runScenarios, realDateNow };
