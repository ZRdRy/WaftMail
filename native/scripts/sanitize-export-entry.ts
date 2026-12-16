// Runs inside a real browser engine (tests/browser/engines.mjs). Calls the application's own
// `sanitizeEmailHtml` (DOMPurify 3 plus WaftMail's image, link and quote passes) and returns its
// result together with a dump of the DOM it produced, so the Rust port in
// native/crates/mail-html/src/sanitize.rs can be compared node by node and not only by its
// serialization. Nothing here changes application code; it only calls it.

import { sanitizeEmailHtml } from "@/lib/emailSanitizer";
import { buildCorpus } from "../../tests/browser/corpus";

// `sanitizeEmailHtml` returns `body.innerHTML` of the document it parsed. The parse goes
// through DOMParser (in the sanitizer, or in DOMPurify on its fallback path), so the last
// document parsed during a call is the one whose body holds the sanitized DOM.
let lastParsed: Document | null = null;
const realParseFromString = DOMParser.prototype.parseFromString;
DOMParser.prototype.parseFromString = function (this: DOMParser, source: string, type: DOMParserSupportedType) {
  const parsed = realParseFromString.call(this, source, type);
  lastParsed = parsed;
  return parsed;
};

const NS: Record<string, string> = {
  "http://www.w3.org/1999/xhtml": "html",
  "http://www.w3.org/2000/svg": "svg",
  "http://www.w3.org/1998/Math/MathML": "math",
  "http://www.w3.org/1999/xlink": "xlink",
  "http://www.w3.org/XML/1998/namespace": "xml",
  "http://www.w3.org/2000/xmlns/": "xmlns",
};
const ns = (uri: string | null) => (uri === null ? "" : NS[uri] ?? uri);

/**
 * The DOM under `parent` as a flat list in tree order (mails nest deeper than JSON readers
 * recurse): `[depth, "e", ns, localName, prefix, [[attrNs, qualifiedName, value]...]]`,
 * `[depth, "t", data]`, `[depth, "c", data]`, `[depth, "p", target, data]`. A template's
 * content follows its children as `[depth + 1, "content"]` with the content nodes below it.
 * Same format as `sanitize::dom::Dom::dump` in Rust.
 */
function dump(parent: Node, depth = 0, out: unknown[] = []): unknown[] {
  for (const node of Array.from(parent.childNodes)) {
    switch (node.nodeType) {
      case Node.ELEMENT_NODE: {
        const el = node as Element;
        const attrs = Array.from(el.attributes, (a) => [ns(a.namespaceURI), a.name, a.value]);
        out.push([depth, "e", ns(el.namespaceURI), el.localName, el.prefix ?? "", attrs]);
        dump(el, depth + 1, out);
        if (el instanceof HTMLTemplateElement) {
          out.push([depth + 1, "content"]);
          dump(el.content, depth + 2, out);
        }
        break;
      }
      case Node.TEXT_NODE:
        out.push([depth, "t", (node as Text).data]);
        break;
      case Node.COMMENT_NODE:
        out.push([depth, "c", (node as Comment).data]);
        break;
      case Node.PROCESSING_INSTRUCTION_NODE:
        out.push([depth, "p", (node as ProcessingInstruction).target, (node as ProcessingInstruction).data]);
        break;
      default:
        out.push([depth, "?" + node.nodeType]);
    }
  }
  return out;
}

export function corpus(): string {
  return JSON.stringify(buildCorpus().map((m) => ({ name: m.name, html: m.html, text: m.text, attachments: m.attachments })));
}

interface Case {
  html: string;
  allowRemoteImages: boolean;
  blockTrackers: boolean;
  attachments: unknown[];
}

export function run(json: string): string {
  const input = JSON.parse(json) as Case;
  lastParsed = null;
  try {
    const result = sanitizeEmailHtml(input.html, {
      allowRemoteImages: input.allowRemoteImages,
      blockTrackers: input.blockTrackers,
      attachments: input.attachments as never,
    });
    const body = lastParsed?.body;
    return JSON.stringify({
      ok: true,
      html: result.html,
      tree: body ? dump(body) : null,
      quirks: lastParsed?.compatMode === "BackCompat",
      blockedImageCount: result.blockedImageCount,
      blockedTrackerCount: result.blockedTrackerCount,
      blockedTrackerVendors: result.blockedTrackerVendors,
      hasQuotes: result.hasQuotes,
      declaresDarkScheme: result.declaresDarkScheme,
    });
  } catch (error) {
    return JSON.stringify({ ok: false, error: String((error as Error)?.message ?? error) });
  }
}

/**
 * Property names DOMPurify's DOM-clobbering check (`value in document || value in form`)
 * treats as taken, read from the inert document DOMPurify uses. The Rust port carries a copy
 * of this list; the equivalence test checks the copy against the engine.
 */
export function clobberNames(): string {
  const doc = document.createElement("template").content.ownerDocument;
  const names = (start: object | null) => {
    const found = new Set<string>();
    for (let o = start; o; o = Object.getPrototypeOf(o)) for (const n of Object.getOwnPropertyNames(o)) found.add(n);
    return [...found].sort();
  };
  return JSON.stringify({ document: names(doc), form: names(doc.createElement("form")) });
}
