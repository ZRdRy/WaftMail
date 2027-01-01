// Exports the lucide icons the current interface uses (lucide-react, ISC licence) as SVG files
// for the GPUI client, plus a Rust table that embeds them. GPUI draws an SVG as a one-colour
// mask, so stroke-width variants and filled variants are separate files.
// Usage: node native/scripts/export-icons.mjs
import { readFileSync, writeFileSync, mkdirSync, realpathSync } from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "../..");
const lucide = realpathSync(path.join(repo, "node_modules/lucide-react"));
const out = path.join(here, "../apps/waftmail/assets/icons");
mkdirSync(out, { recursive: true });

// docs/native-rewrite/02-design-tokens.md §7.1
const NAMES = `AlertCircle AlertOctagon AlertTriangle Archive ArrowDown ArrowDownToLine ArrowLeft ArrowUp Ban BellOff Bold Calendar
CalendarDays Check CheckCheck CheckCircle2 ChevronDown ChevronLeft ChevronRight ChevronsUpDown Clock Cloud Compass Copy
Download ExternalLink Eye EyeOff FileCode2 FileDown FileText FolderInput Forward GripVertical ImageOff Inbox Info Italic KeyRound
Keyboard Languages Laptop Layers LayoutList List ListOrdered ListTodo Loader2 LoaderCircle Lock Mail MailOpen Monitor Moon
MoreHorizontal MoveHorizontal PanelLeft Paperclip PenLine Pencil Plus Printer RefreshCw Reply ReplyAll RotateCcw
RotateCw Rows3 Save Search Send Server Settings Settings2 Shield ShieldAlert ShieldCheck Sliders Smartphone Sparkles Square SquarePen
Star Sun SunMoon Sunset Tablet Tag Tags Terminal Trash2 Underline User Users Wand2 X`.split(/\s+/);
const VARIANTS = [["Check", 2.5], ["Check", 3], ["Check", 2.4], ["Plus", 2.5], ["Mail", 1.75]];
const FILLED = ["Star", "Square"];

const index = readFileSync(path.join(lucide, "dist/esm/lucide-react.mjs"), "utf8");
const fileFor = (name) => {
  const m = index.match(new RegExp(`export \\{[^}]*\\bdefault as ${name}\\b[^}]*\\} from '\\./icons/([a-z0-9-]+)\\.mjs'`));
  if (!m) throw new Error("no lucide icon " + name);
  return m[1];
};
const kebab = (name) => name.replace(/([a-z0-9])([A-Z])/g, "$1-$2").replace(/([A-Z])([A-Z][a-z])/g, "$1-$2").toLowerCase();

function svg(node, stroke, fill) {
  const attrs = (o) => Object.entries(o).filter(([k]) => k !== "key").map(([k, v]) => `${k}="${v}"`).join(" ");
  const body = node.map(([tag, a]) => `<${tag} ${attrs(a)}/>`).join("");
  return `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="${fill ? "black" : "none"}" stroke="black" stroke-width="${stroke}" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
}

const files = [];
for (const name of NAMES) {
  const { __iconData } = await import(pathToFileURL(path.join(lucide, `dist/esm/icons/${fileFor(name)}.mjs`)).href);
  const base = kebab(name);
  writeFileSync(path.join(out, base + ".svg"), svg(__iconData.node, 2, false));
  files.push(base);
  for (const [v, w] of VARIANTS.filter(([v]) => v === name)) {
    writeFileSync(path.join(out, `${base}-w${String(w).replace(".", "_")}.svg`), svg(__iconData.node, w, false));
    files.push(`${base}-w${String(w).replace(".", "_")}`);
  }
  if (FILLED.includes(name)) {
    writeFileSync(path.join(out, `${base}-fill.svg`), svg(__iconData.node, 2, true));
    files.push(`${base}-fill`);
  }
}
// The icons of the app's toasts (sonner, MIT): filled 20px glyphs and a 12px close cross.
const sonner = readFileSync(realpathSync(path.join(repo, "node_modules/sonner/dist/index.mjs")), "utf8");
for (const [name, file] of [["SuccessIcon", "toast-success"], ["ErrorIcon", "toast-error"], ["InfoIcon", "toast-info"], ["WarningIcon", "toast-warning"]]) {
  const block = sonner.slice(sonner.indexOf(`const ${name} =`));
  const viewBox = block.match(/viewBox: "([^"]+)"/)[1];
  const d = block.match(/\bd: "([^"]+)"/)[1];
  writeFileSync(path.join(out, file + ".svg"), `<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="${viewBox}" fill="black"><path fill-rule="evenodd" clip-rule="evenodd" d="${d}"/></svg>\n`);
  files.push(file);
}
writeFileSync(path.join(out, "toast-close.svg"), `<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>\n`);
files.push("toast-close");
// The reader's translate button (TranslateToggleIcon.tsx): one 24-unit icon as React draws it.
// At rest it is lucide's `Languages` (languages.svg) or, translated, the same strokes with the
// glyphs' groups moved as motion leaves them (CJK x +8, "A" x -10). During the 420ms swap each
// glyph is a layer of its own, in the same 24-unit box so it lands on the same pixels.
const languages = readFileSync(path.join(out, "languages.svg"), "utf8");
const paths = [...languages.matchAll(/<path d="([^"]+)"\/>/g)].map((m) => m[1]);
const strokes = (d) => d.map((p) => `<path d="${p}"/>`).join("");
const icon = (body) => `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${body}</svg>\n`;
for (const [file, body] of [
  ["languages-han", strokes(paths.slice(0, 4))],
  ["languages-latin", strokes(paths.slice(4))],
  ["languages-translated", `<g transform="translate(8 0)">${strokes(paths.slice(0, 4))}</g><g transform="translate(-10 0)">${strokes(paths.slice(4))}</g>`],
]) {
  writeFileSync(path.join(out, file + ".svg"), icon(body));
  files.push(file);
}

const rust = `// Generated by native/scripts/export-icons.mjs from lucide-react (ISC) and sonner (MIT). Do not edit.\n`
  + `pub const ICONS: &[(&str, &[u8])] = &[\n`
  + files.map((f) => `    ("icons/${f}.svg", include_bytes!("../assets/icons/${f}.svg")),`).join("\n") + `\n];\n`;
writeFileSync(path.join(here, "../apps/waftmail/src/icons_gen.rs"), rust);
console.log(files.length, "icons");
