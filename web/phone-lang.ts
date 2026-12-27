import type { Plugin } from "vite";
import { en } from "./src/phone/en";

// The phone demo in src/phone is written once, with its words in Chinese. When a module is asked
// for with "?en", its words are exchanged for the English ones in src/phone/en.ts while it is
// being built. Each visitor loads one language, nothing is looked up at run time, and a word
// without a translation stops the build.
//
// Mails and dates differ by more than words: x.zh.js has a twin, x.en.js, that takes its place.

const CHINESE = /[\u3000-\u303f\u3400-\u9fff\uff00-\uffef]/;
/** Stands for an expression while a sentence is looked at as a whole. */
const HOLE = "\u0001";

type Look = (words: string) => string | undefined;
type Miss = (words: string) => void;

interface Node {
  type: string;
  start: number;
  end: number;
  [key: string]: unknown;
}

export function phoneLanguage(): Plugin {
  const missing = new Set<string>();
  let building = false;

  return {
    name: "phone-language",
    enforce: "pre",

    configResolved(config) {
      building = config.command === "build";
    },
    buildStart() {
      missing.clear();
    },

    resolveId(source, importer) {
      if (!importer || !source.startsWith("./")) return null;
      const folder = importer.split("?")[0].replace(/\/[^/]*$/, "/");
      if (!folder.endsWith("/src/phone/")) return null;
      if (source.endsWith("?en")) return folder + source.slice(2);
      if (!importer.endsWith("?en") || !source.endsWith(".js")) return null;
      return folder + source.slice(2).replace(/\.zh\.js$/, ".en.js") + "?en";
    },

    transform(code, id) {
      if (!id.endsWith("?en") || id.endsWith(".en.js?en")) return null;
      const file = id.split("?")[0].replace(/^.*\//, "");
      const lost: string[] = [];
      const out = translate(
        code,
        this.parse(code) as unknown as Node,
        (words) => en[`${file}:${words}`] ?? en[words],
        (words) => lost.push(`${file}: ${words}`),
      );
      lost.forEach((words) => missing.add(words));
      if (lost.length && !building) this.warn(`No English for:\n${lost.join("\n")}`);
      return { code: out, map: null };
    },

    buildEnd() {
      if (missing.size) this.error(`No English in src/phone/en.ts for:\n${[...missing].join("\n")}`);
    },
  };
}

/** Exchanges every Chinese sentence in a module's strings. Sentences end at HTML tags; expressions inside
    them are written as {}. */
export function translate(code: string, program: Node, look: Look, miss: Miss): string {
  /** The source from one place to another, with the strings in between exchanged. */
  function text(from: number, to: number, strings: Node[]): string {
    let out = "";
    let at = from;
    for (const node of strings) {
      out += code.slice(at, node.start) + string(node);
      at = node.end;
    }
    return out + code.slice(at, to);
  }

  function string(node: Node): string {
    if (node.type === "Literal") return JSON.stringify(sentences(node.value as string, [], look, miss, (s) => s));
    const quasis = node.quasis as { value: { raw: string } }[];
    const holes = (node.expressions as Node[]).map((e) => text(e.start, e.end, stringsIn(e)));
    const whole = quasis.map((q) => q.value.raw).join(HOLE);
    return "`" + sentences(whole, holes, look, miss, escape) + "`";
  }

  return text(0, code.length, stringsIn(program));
}

/** The outermost strings and templates that hold Chinese somewhere. */
function stringsIn(node: Node): Node[] {
  const found: Node[] = [];
  const visit = (value: unknown) => {
    if (Array.isArray(value)) return value.forEach(visit);
    if (!value || typeof (value as Node).type !== "string") return;
    const n = value as Node;
    if (
      n.type === "TemplateLiteral" ||
      (n.type === "Literal" && typeof n.value === "string" && CHINESE.test(n.value))
    ) {
      found.push(n);
      return;
    }
    for (const key in n) if (typeof n[key] === "object") visit(n[key]);
  };
  visit(node);
  return found.sort((a, b) => a.start - b.start);
}

const escape = (s: string) => s.replace(/[\\`]|\$(?=\{)/g, "\\$&");
const unescape = (s: string) => s.replace(/\\n/g, "\n").replace(/\\(.)/g, "$1");

/** `whole` is a string's text with HOLE for each expression; `holes` are the expressions' sources. */
function sentences(whole: string, holes: string[], look: Look, miss: Miss, quote: (s: string) => string): string {
  let out = "";
  let hole = 0;
  const put = (s: string) => {
    for (const part of s.split(/(\u0001)/)) out += part === HOLE ? "${" + holes[hole++] + "}" : part;
  };
  // Text between tags, and the values of attributes; everything else is markup.
  for (const part of whole.split(/(<\/?[a-z][^<>]*>|<[a-z][^<>]*$|^[^<>]*>)/i)) {
    if (/^<\/?[a-z]/i.test(part)) {
      for (const bit of part.split(/("[^"]*")/)) {
        if (bit.startsWith('"') && CHINESE.test(bit)) {
          out += '"';
          sentence(bit.slice(1, -1));
          out += '"';
        } else put(bit);
      }
    } else if (CHINESE.test(part)) sentence(part);
    else put(part);
  }
  return out;

  function sentence(s: string) {
    const place = hole;
    // Listed as a whole, or without the expressions at its ends, which are often icons.
    for (const words of [s.trim(), s.replace(/^[\s\u0001]+|[\s\u0001]+$/g, "")]) {
      const said = look(unescape(words.replaceAll(HOLE, "{}")));
      if (said === undefined) continue;
      const at = s.indexOf(words);
      put(s.slice(0, at));
      const own = holes.slice(hole, (hole += words.split(HOLE).length - 1));
      let next = 0;
      for (const bit of said.split(/(\{[^{}]*\})/)) {
        const [, index, one, many] = bit.match(/^\{(\d*)(?::([^|{}]*)\|([^|{}]*))?\}$/) ?? [];
        if (index === undefined) out += quote(bit);
        else {
          const value = own[index === "" ? next++ : Number(index)];
          out +=
            "${" +
            (many === undefined ? value : `(${value}) === 1 ? ${JSON.stringify(one)} : ${JSON.stringify(many)}`) +
            "}";
        }
      }
      return put(s.slice(at + words.length));
    }
    hole = place;
    miss(unescape(s.trim().replaceAll(HOLE, "{}")));
    put(s);
  }
}
