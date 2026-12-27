import { ACCOUNTS, PEOPLE, type Account, type Two } from "./data";
import { icon } from "./icons";
import { avatar, el, esc, paragraphs, pause, tool, type Kit } from "./kit";

// The writing window. Everything typed here stays in this tab: “send” only moves the text
// into the demo's own Sent folder.

export interface Person {
  name: string;
  email: string;
}

export interface Letter {
  from: Account;
  to: Person[];
  subject: string;
  /** HTML, reduced to plain formatting. */
  body: string;
  files: string[];
}

export interface ComposeStart extends Partial<Letter> {
  title: string;
  /** What the “AI draft” button writes, where there is something prepared. */
  prepared?: string;
  /** A note above the text: who a reply reaches, or what a forward carries. */
  note?: string;
}

interface ComposeOptions {
  kit: Kit;
  start: ComposeStart;
  onSend(letter: Letter): void;
  onSave(letter: Letter): void;
  onDiscard(letter: Letter): void;
  onClose(): void;
}

export interface Compose {
  /** Leaves without sending: a letter with something in it is kept as a draft. */
  close(): void;
  discard(): void;
  /** Writes text into the letter the way a person or a model would. */
  write(text: string, alive: () => boolean, speed?: number): Promise<void>;
  point(target: "send" | "note", on: boolean): void;
  /** A line above the text, in the place where the letter is checked before it goes. */
  tell(text: string): void;
  focus(): void;
}

const KEEP = new Set(["B", "STRONG", "I", "EM", "U", "UL", "OL", "LI", "P", "DIV", "BR"]);

/** Keeps the formatting the toolbar can make and nothing else. */
function clean(source: HTMLElement) {
  const copy = source.cloneNode(true) as HTMLElement;
  for (const node of Array.from(copy.querySelectorAll("*"))) {
    if (!KEEP.has(node.tagName)) node.replaceWith(...Array.from(node.childNodes));
    else for (const a of Array.from(node.attributes)) node.removeAttribute(a.name);
  }
  return copy.innerHTML;
}

const SAMPLES: Two[] = [
  ["访谈结论.pdf", "Interview findings.pdf"],
  ["春季刊封面.png", "Spring cover.png"],
  ["Q1 发布计划.xlsx", "Q1 launch plan.xlsx"],
];

export function openCompose({ kit, start, onSend, onSave, onDiscard, onClose }: ComposeOptions): Compose {
  const { w, two } = kit;
  let from: Account = start.from ?? "me";
  const to: Person[] = [...(start.to ?? [])];
  const files: string[] = [...(start.files ?? [])];
  let checked = false;

  const box = el(`
    <div class="d-over d-compose-over">
      <form class="d-compose" role="dialog" aria-label="${esc(start.title)}">
        <header><button type="button" class="d-dot-x" data-c="close" aria-label="${w("close")}">${icon("x", 16)}</button><b>${esc(start.title)}</b></header>
        <div class="d-field"><span>${w("from")}</span><button type="button" class="d-from" data-c="from"></button></div>
        <div class="d-field d-to"><span>${w("to")}</span><div class="d-people"></div><input type="text" aria-label="${w("to")}" placeholder="${w("address")}" autocomplete="off" spellcheck="false" /><div class="d-suggest" hidden></div></div>
        <div class="d-field"><span>${w("subject")}</span><input type="text" class="d-subject" aria-label="${w("subject")}" value="${esc(start.subject ?? "")}" autocomplete="off" /></div>
        <p class="d-check" hidden></p>
        <div class="d-editor" contenteditable="true" role="textbox" aria-multiline="true" aria-label="${w("writeHere")}" data-ph="${w("writeHere")}"></div>
        <div class="d-files"></div>
        <footer>
          ${tool("bold", "", w("bold"), 'data-c="bold"')}${tool("italic", "", w("italic"), 'data-c="italic"')}${tool("underline", "", w("underline"), 'data-c="underline"')}${tool("list", "", w("bullets"), 'data-c="insertUnorderedList"')}${tool("list-ordered", "", w("numbers"), 'data-c="insertOrderedList"')}${tool("paperclip", "", w("addFile"), 'data-c="file"')}
          <button type="button" class="d-quiet accent" data-c="ai">${icon("sparkles", 15)}<span>${w("polish")}</span></button>
          <i></i>
          <button type="button" class="d-quiet" data-c="discard">${icon("trash-2", 15)}<span>${w("discard")}</span></button>
          <button type="button" class="d-quiet" data-c="save">${icon("save", 15)}<span>${w("saveDraft")}</span></button>
          <button type="submit" class="d-send">${icon("send", 15)}<span>${w("send")}</span></button>
        </footer>
        <div class="d-pick" hidden></div>
      </form>
    </div>`);
  const form = box.querySelector("form")!;
  const people = box.querySelector<HTMLElement>(".d-people")!;
  const address = box.querySelector<HTMLInputElement>(".d-to > input")!;
  const suggest = box.querySelector<HTMLElement>(".d-suggest")!;
  const subject = box.querySelector<HTMLInputElement>(".d-subject")!;
  const editor = box.querySelector<HTMLElement>(".d-editor")!;
  const check = box.querySelector<HTMLElement>(".d-check")!;
  const fileRow = box.querySelector<HTMLElement>(".d-files")!;
  const pick = box.querySelector<HTMLElement>(".d-pick")!;
  editor.innerHTML = start.body ?? "";

  const letter = (): Letter => ({ from, to: [...to], subject: subject.value.trim(), body: clean(editor), files: [...files] });
  const empty = () => !editor.innerText.trim() && !files.length;

  function paintFrom() {
    const a = ACCOUNTS[from];
    box.querySelector(".d-from")!.innerHTML = `<i style="background:${a.tint}"></i>${esc(two(a.who))} &lt;${a.email}&gt;${icon("chevron-down", 14)}`;
  }
  function paintPeople() {
    people.innerHTML = to
      .map((who, i) => `<span class="d-person">${avatar(who.name)}${esc(who.name)}<button type="button" data-drop="${i}" aria-label="${w("deleteIt")} ${esc(who.name)}">${icon("x", 12)}</button></span>`)
      .join("");
    address.placeholder = to.length ? "" : w("address");
  }
  function paintFiles() {
    fileRow.innerHTML = files
      .map((name, i) => `<span class="d-file small">${icon("paperclip", 13)}${esc(name)}<button type="button" data-unfile="${i}" aria-label="${w("deleteIt")} ${esc(name)}">${icon("x", 12)}</button></span>`)
      .join("");
  }
  function say(html: string, tone: "plain" | "warn" = "plain") {
    check.innerHTML = html;
    check.className = `d-check ${tone}`;
    check.hidden = !html;
  }

  function add(who: Person) {
    if (!to.some((p) => p.email === who.email)) to.push(who);
    address.value = "";
    paintPeople();
    paintSuggest();
  }
  function paintSuggest() {
    const q = address.value.trim().toLowerCase();
    const list = q ? PEOPLE.filter((p) => (two(p.name) + p.name.join("") + p.email).toLowerCase().includes(q) && !to.some((t) => t.email === p.email)).slice(0, 4) : [];
    suggest.hidden = !list.length;
    suggest.innerHTML = list.map((p) => `<button type="button" data-add="${p.email}">${avatar(two(p.name))}<b>${esc(two(p.name))}</b><small>${p.email}</small></button>`).join("");
  }
  address.addEventListener("input", paintSuggest);
  address.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "Backspace" && !address.value && to.length) {
      to.pop();
      paintPeople();
    }
    if (e.key !== "Enter" && e.key !== ",") return;
    const first = suggest.querySelector<HTMLElement>("[data-add]");
    const typed = address.value.trim();
    if (!typed && e.key === "Enter") return;
    e.preventDefault();
    const known = first && PEOPLE.find((p) => p.email === first.dataset.add);
    if (known) add({ name: two(known.name), email: known.email });
    else if (typed) add({ name: typed, email: typed });
  });

  // Pasting brings words, not somebody else's page.
  editor.addEventListener("paste", (e) => {
    e.preventDefault();
    document.execCommand("insertText", false, e.clipboardData?.getData("text/plain") ?? "");
  });

  let gone = false;
  function leave(how: "sent" | "shut") {
    if (gone) return;
    gone = true;
    box.classList.add(how === "sent" ? "sent" : "out");
    window.setTimeout(() => box.remove(), kit.reduced ? 0 : how === "sent" ? 460 : 170);
    onClose();
  }

  /** The last look before it goes: nobody to send to, or a promised attachment that is not there. */
  function trySend() {
    if (!to.length) {
      say(`${icon("shield-alert", 15)}<span>${w("checkNobody")}</span>`, "warn");
      address.focus();
      return;
    }
    const mentions = /附件|附上|见附|attach/i.test(editor.innerText);
    if (mentions && !files.length && !checked) {
      checked = true;
      say(`${icon("paperclip", 15)}<span>${w("checkFile")}</span><button type="button" data-c="file">${w("addFile")}</button><button type="submit">${w("sendAnyway")}</button>`, "warn");
      return;
    }
    const out = letter();
    leave("sent");
    onSend(out);
  }

  async function write(text: string, alive: () => boolean, speed = 16) {
    checked = false;
    if (kit.reduced) {
      editor.innerHTML = paragraphs(text);
      return;
    }
    editor.innerHTML = "";
    editor.classList.add("writing");
    const step = text.length > 160 ? 3 : 2;
    for (let i = 0; i < text.length; i += step) {
      if (gone) return;
      if (!alive()) {
        // Interrupted by the reader: the rest is there at once, so nothing is left half said.
        editor.innerHTML = paragraphs(text);
        break;
      }
      editor.innerHTML = paragraphs(text.slice(0, i + step));
      editor.scrollTop = editor.scrollHeight;
      await pause(speed);
    }
    editor.classList.remove("writing");
  }

  form.addEventListener("submit", (e) => {
    e.preventDefault();
    trySend();
  });
  form.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      trySend();
    }
  });
  // The toolbar must not take the selection away from the words it is about to change.
  form.querySelector("footer")!.addEventListener("mousedown", (e) => e.preventDefault());
  form.addEventListener("click", (e) => {
    const target = e.target as Element;
    const drop = target.closest<HTMLElement>("[data-drop]");
    if (drop) {
      to.splice(Number(drop.dataset.drop), 1);
      paintPeople();
      return;
    }
    const unfile = target.closest<HTMLElement>("[data-unfile]");
    if (unfile) {
      files.splice(Number(unfile.dataset.unfile), 1);
      paintFiles();
      return;
    }
    const known = PEOPLE.find((p) => p.email === target.closest<HTMLElement>("[data-add]")?.dataset.add);
    if (known) {
      add({ name: two(known.name), email: known.email });
      address.focus();
      return;
    }
    const sample = target.closest<HTMLElement>("[data-sample]");
    if (sample) {
      files.push(two(SAMPLES[Number(sample.dataset.sample)]));
      pick.hidden = true;
      say("");
      paintFiles();
      return;
    }
    const act = target.closest<HTMLElement>("[data-c]")?.dataset.c;
    if (act !== "file") pick.hidden = true;
    switch (act) {
      case "from":
        from = from === "me" ? "work" : "me";
        paintFrom();
        break;
      case "file":
        pick.innerHTML = SAMPLES.map((s, i) => `<button type="button" data-sample="${i}">${icon("file-text", 15)}${esc(two(s))}</button>`).join("");
        pick.hidden = !pick.hidden;
        break;
      case "ai":
        if (start.prepared && (empty() || editor.innerText.replace(/\s/g, "") === start.prepared.replace(/\s/g, ""))) void write(start.prepared, kit.alive(), 14);
        else say(`${icon("sparkles", 15)}<span>${w("aiDemo")}</span>`);
        break;
      case "save":
        leave("shut");
        onSave(letter());
        break;
      case "discard":
        leave("shut");
        onDiscard(letter());
        break;
      case "close":
        close();
        break;
      case "bold":
      case "italic":
      case "underline":
      case "insertUnorderedList":
      case "insertOrderedList":
        editor.focus({ preventScroll: true });
        document.execCommand(act);
        break;
    }
  });

  function close() {
    if (gone) return;
    const kept = letter();
    const worthKeeping = !empty();
    leave("shut");
    if (worthKeeping) onSave(kept);
  }

  paintFrom();
  paintPeople();
  paintFiles();
  if (start.note) say(start.note);
  kit.layer.append(box);

  return {
    close,
    discard: () => leave("shut"),
    write,
    point(target, on) {
      (target === "send" ? box.querySelector(".d-send") : check)?.classList.toggle("pulse", on);
    },
    tell(text) {
      if (!gone) say(`${icon("sparkles", 15)}<span>${esc(text)}</span>`);
    },
    focus() {
      (to.length ? editor : address).focus({ preventScroll: true });
      if (!to.length) return;
      // The caret waits above whatever is quoted.
      const range = document.createRange();
      range.setStart(editor, 0);
      const selection = window.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
    },
  };
}
