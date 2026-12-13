// Runs inside a real browser engine (tests/browser/engines.mjs). Calls the application's own
// reply, quote, recipient and send-check helpers (src/lib/reply.ts, replyQuote.ts,
// recipientAddresses.ts, sendChecks.ts) on a fixed set of inputs and returns every input with
// its result, for the Rust port in native/apps/waftmail/src/compose/reply.rs. Nothing here
// changes application code; it only calls it.

import { applyUiLanguage } from "@/i18n";
import {
  buildQuotedReply,
  escapeText,
  extractComposeQuotedReply,
  quoteToInlineEditorHtml,
  replyFields,
  sanitizeQuoteHtml,
  signatureHtml,
  type ReplyMode,
} from "@/lib/reply";
import {
  appendQuotedHtml,
  appendQuotedText,
  formatQuotedPlainText,
  formatQuotedSender,
  plainTextToQuoteHtml,
} from "@/lib/replyQuote";
import { incompleteAddress, withPendingAddresses } from "@/lib/recipientAddresses";
import { concernsRecipients, sendWarnings, type SendCheckInput } from "@/lib/sendChecks";
import type { MessageDetail, Participant, QuotedReply } from "@/types/mail";
import { buildCorpus } from "../../tests/browser/corpus";

type Case = { fn: string; args: unknown[]; result: unknown; lang?: string; local?: number[] };

const LANGUAGES = ["zh-CN", "en", "ja", "zh-Hant", "fr", "es"];

/** Small inputs that exercise the sanitizer's allowlists, link checks and text extraction. */
const SNIPPETS: string[] = [
  "<p>Hello <b>team</b>,</p><p>See you <i>soon</i>.</p>",
  "  <p>Leading spaces</p>",
  "\n\t<div>Tabs and newlines first</div>",
  "plain text without tags & \"quotes\"",
  "<p>a&nbsp;b &amp; c &lt;d&gt;</p>",
  '<p><a href="https://example.test/x?a=1&b=2">link</a> <a href="javascript:alert(1)">js</a> <a href=" mailto:a@example.test ">mail</a> <a href="data:text/html,hi">data</a> <a href="/relative">rel</a> <a href="ftp://x.test/">ftp</a> <a href="tel:123">tel</a></p>',
  '<p><a href="JAVASCRIPT:void(0)">upper</a><a href="java&#x09;script:x">tabbed</a><a href="vbscript:x">vb</a><a>no href</a></p>',
  '<div data-x="1" data-waftmail-reply-quote="1" aria-label="  label  " class="c" id="i" style="color:red" title="t">attrs</div>',
  "<table><thead><tr><th>H1</th><th>H2</th></tr></thead><tbody><tr><td>a</td><td>b</td></tr><tr><td colspan=\"2\" rowspan=\" 1 \">c</td></tr></tbody><tfoot><tr><td>f</td></tr></tfoot></table>",
  "<table><tr><td>no tbody</td><td>two</td></tr></table>",
  "<ul><li>one</li><li>two<ol><li>nested</li></ol></li></ul>",
  "<pre>\nline one\n  indented\n</pre><pre>no leading newline</pre>",
  "<blockquote><p>quoted</p><blockquote>deeper</blockquote></blockquote>",
  "<!-- a comment --><p>after comment</p><?pi data?>",
  "<script>alert(1)</script><style>p{color:red}</style><p>visible</p><noscript><p>ns</p></noscript>",
  "<svg><text>svg text</text></svg><math><mi>x</mi></math><p>after</p>",
  "<img src=\"https://img.test/a.png\" alt=\"pic\"><p><img src=\"cid:x\"></p>",
  "<img src=\"https://img.test/only.png\">",
  "<form><input name=\"x\"><p>in form</p></form><p>out</p>",
  "<form><input name=\"nodeName\"><p>clobbered</p></form><p>out</p>",
  "<h1>Title</h1><h5>Small</h5><h6>Smaller</h6><hr><p>Body</p>",
  "<font color=\"red\">font</font> <center>center</center> <span>span</span><u>u</u><s>s</s><del>del</del><code>code</code>",
  "<p>line<br>break<br/>twice</p><div><br></div>",
  "<p>   </p><p> </p>",
  "<p>trailing spaces   \n  </p><p>x</p>\n\n\n<p>y</p>",
  "<div><div><div>nested divs</div></div></div><div>sibling</div>",
  "<table><tr><td>a</td><td>b</td><td>c</td></tr><tr><th>x</th><td>y</td></tr></table>",
  "<template><p>template</p></template><p>after template</p>",
  "<title>t</title><p>body</p>",
  "<html><head><title>x</title></head><body class=\"b\"><p>in body</p></body></html>",
  "<p title=\"--&gt;\" data-a=\"&lt;/style&gt;\">attr breakout</p>",
  "<a href=\"https://exa mple.test\">bad url</a> <a href=\"http://[::1\">bad ipv6</a>",
  "<p>Emoji 😀 and 中文 and العربية</p>",
  "<xmp><p>xmp</p></xmp><textarea><p>ta</p></textarea><p>end</p>",
  "<iframe src=\"https://x.test\"></iframe><video><p>v</p></video><p>tail</p>",
  "<custom-element>custom</custom-element><x-y data-z=\"1\">xy</x-y>",
  "<p><strong>strong</strong> <em>em</em> <b>b</b> <i>i</i></p>",
  "<div>a<p>b</p>c</div>",
  "<tr><td>stray cell</td></tr>",
  "",
  "   ",
  "<p></p>",
];

const TEXTS = [
  "",
  "   \n ",
  "Hello <Team>\r\nLine 2\r\n\r\nSecond & last",
  "One\n\n\n\nTwo\nThree  \n",
  "Ends with nbsp  ",
  "Quote's \"double\" & <angle>",
  "\r\rmac\rlines",
  "单行中文",
  "Line\n\nPara\n \nNot para",
];

function participant(name: string, email: string): Participant {
  return { name, email };
}

function message(over: Partial<MessageDetail>): MessageDetail {
  return {
    id: "m1",
    threadId: "t1",
    accountId: "acct-1",
    rfcMessageId: "<orig@example.test>",
    subject: "Quarterly plan",
    snippet: "",
    from: participant("Lin Zhou", "lin@example.test"),
    replyTo: [participant("Lin Zhou", "lin@example.test")],
    to: [participant("Me", "me@example.test")],
    cc: [],
    bcc: [],
    date: Date.UTC(2026, 11, 9, 1, 5),
    isUnread: false,
    isStarred: false,
    isDraft: false,
    htmlBody: "<p>Hello,</p><p>Can we meet <b>Thursday</b>?</p>",
    textBody: "Hello,\n\nCan we meet Thursday?",
    trackerCount: 0,
    trackerVendors: [],
    attachments: [],
    ...over,
  };
}

const MESSAGES: Array<{ name: string; own: string; msg: MessageDetail }> = [
  { name: "simple", own: "me@example.test", msg: message({}) },
  { name: "reply-to null", own: "me@example.test", msg: message({ replyTo: null }) },
  {
    name: "redirected",
    own: "me@example.test",
    msg: message({ replyTo: [participant("Desk", "desk@example.test"), participant("", "help@example.test")] }),
  },
  { name: "reply-to same as from, other case", own: "me@example.test", msg: message({ replyTo: [participant("", "LIN@example.test")] }) },
  { name: "empty reply-to list", own: "me@example.test", msg: message({ replyTo: [] }) },
  {
    name: "from self",
    own: "ME@example.test",
    msg: message({
      from: participant("Me", " me@example.test "),
      to: [participant("A", "a@example.test"), participant("B", "b@example.test"), participant("A2", "A@example.test")],
      cc: [participant("C", "c@example.test")],
      replyTo: [participant("Me", "me@example.test")],
    }),
  },
  {
    name: "many recipients",
    own: "me@example.test",
    msg: message({
      to: [participant("Me", "Me@Example.test"), participant("A", " a@example.test"), participant("", "")],
      cc: [participant("Lin", "lin@example.test"), participant("C", "c@example.test"), participant("C again", "C@example.test"), participant("Me", "me@example.test")],
      subject: "RE: Already answered",
    }),
  },
  { name: "no own address", own: "", msg: message({ cc: [participant("C", "c@example.test")] }) },
  { name: "fwd subject", own: "me@example.test", msg: message({ subject: "fwd: earlier" }) },
  { name: "re subject", own: "me@example.test", msg: message({ subject: "Re:tight" }) },
  { name: "empty subject", own: "me@example.test", msg: message({ subject: "" }) },
  { name: "text only", own: "me@example.test", msg: message({ htmlBody: "", textBody: "Line one & <two>\n\nPara \"two\"" }) },
  { name: "text only plain", own: "me@example.test", msg: message({ htmlBody: "", textBody: "No markup here at all" }) },
  { name: "empty bodies", own: "me@example.test", msg: message({ htmlBody: "", textBody: "" }) },
  { name: "image only html", own: "me@example.test", msg: message({ htmlBody: '<img src="https://x.test/a.png">', textBody: "Fallback text" }) },
  { name: "image only no fallback", own: "me@example.test", msg: message({ htmlBody: '<img src="https://x.test/a.png">', textBody: "" }) },
  { name: "no date", own: "me@example.test", msg: message({ date: 0 }) },
  { name: "no date no name", own: "me@example.test", msg: message({ date: 0, from: participant("", "") }) },
  { name: "name equals email", own: "me@example.test", msg: message({ from: participant("lin@example.test", "lin@example.test") }) },
  { name: "afternoon", own: "me@example.test", msg: message({ date: Date.UTC(2026, 0, 2, 9, 45) }) },
  { name: "evening", own: "me@example.test", msg: message({ date: Date.UTC(2025, 6, 31, 14, 3) }) },
  {
    name: "rich html",
    own: "me@example.test",
    msg: message({
      htmlBody: '<div style="font-family:Arial"><p>Hi <a href="https://example.test" target="_blank">there</a></p><table><tr><td>Total</td><td>$5</td></tr></table><blockquote>old</blockquote><img src="x.png"><h2>Head</h2><pre>code</pre><span>span</span></div>',
    }),
  },
];

function local(ms: number): number[] {
  const d = new Date(ms);
  return [d.getFullYear(), d.getMonth() + 1, d.getDate(), d.getHours(), d.getMinutes()];
}

/** Every case, run with the interface language already applied. */
export function run(fixtureMails: Array<{ name: string; html: string }>): string {
  const cases: Case[] = [];
  const push = (fn: string, args: unknown[], result: unknown, extra: Partial<Case> = {}) =>
    cases.push({ fn, args, result, ...extra });

  applyUiLanguage("zh-CN");
  const corpus = buildCorpus().map((m) => ({ name: m.name, html: m.html || "", text: m.text || "" }));
  const htmlInputs: Array<{ html: string; text: string }> = [
    ...SNIPPETS.map((html) => ({ html, text: "" })),
    ...SNIPPETS.slice(0, 12).map((html) => ({ html, text: "Fallback\n\ntext " })),
    ...fixtureMails.map((m) => ({ html: m.html, text: "" })),
    ...corpus.map((m) => ({ html: m.html, text: m.text })),
  ];
  const quotes: QuotedReply[] = [];
  const downstream = SNIPPETS.length + 12 + fixtureMails.length;
  htmlInputs.forEach(({ html, text }, i) => {
    const clean = sanitizeQuoteHtml(html, text);
    push("sanitizeQuoteHtml", [html, text], clean);
    // The large synthetic corpus only checks the sanitizer; the rest uses the smaller inputs.
    if (clean && i < downstream) quotes.push({ attribution: "在 2026年12月9日 09:05，Lin <lin@example.test> 写道：", ...clean });
  });
  quotes.push({ attribution: "", html: "", text: "Only text\n\nTwo" });
  quotes.push({ attribution: "A & <B> \"c\"", html: "   ", text: "x < y" });
  for (const quote of quotes) {
    push("quoteToInlineEditorHtml", [quote], quoteToInlineEditorHtml(quote));
    push("appendQuotedHtml", ["<p>Reply</p>", quote], appendQuotedHtml("<p>Reply</p>", quote));
    push("appendQuotedText", ["Reply\n  ", quote], appendQuotedText("Reply\n  ", quote));
    push("formatQuotedPlainText", [quote], formatQuotedPlainText(quote));
    // A saved reply draft opened again: the quote comes back out of the body.
    for (const editor of ["<p>Reply</p>", "", "<p>a</p><p></p>"]) {
      const htmlBody = appendQuotedHtml(editor, quote);
      push("extractComposeQuotedReply", [{ htmlBody, quotedReply: null }], extractComposeQuotedReply({ htmlBody, quotedReply: null }));
    }
  }
  for (const htmlBody of [
    "",
    "<p>No quote</p>",
    '<p>x</p><div data-waftmail-reply-quote="1"><div data-waftmail-quote-attr="1"> Attr </div><blockquote data-waftmail-quote-body="1"><p>q</p></blockquote></div><p>after</p>',
    '<div data-waftmail-reply-quote="1"><blockquote data-waftmail-quote-body="1"><img src="a.png"></blockquote></div>',
    '<p>x</p><div data-waftmail-reply-quote="1"></div>',
    '<p>x</p><div data-waftmail-reply-quote="1"><div data-waftmail-quote-attr="1">A</div><blockquote data-waftmail-quote-body="1"><p>one</p><script>x</script><p><a href="javascript:x">two</a></p></blockquote></div>',
    'data-waftmail-reply-quote="1" in text',
  ]) {
    push("extractComposeQuotedReply", [{ htmlBody, quotedReply: null }], extractComposeQuotedReply({ htmlBody, quotedReply: null }));
  }

  for (const text of TEXTS) {
    push("plainTextToQuoteHtml", [text], plainTextToQuoteHtml(text));
    push("escapeText", [text], escapeText(text));
    push("appendQuotedText", [text, null], appendQuotedText(text, null));
  }
  for (const sig of ["", "Alex Chen", "Alex <alex@example.test>\nLumen & Co.\n\"Ship it\"", "  spaced  "]) {
    push("signatureHtml", [sig], signatureHtml(sig));
  }
  for (const from of [
    { name: "Lin Zhou", email: "lin@example.test" },
    { name: "lin@example.test", email: "LIN@example.test" },
    { name: "", email: "lin@example.test" },
    { name: "Lin Zhou", email: "" },
    { name: "  ", email: "  " },
  ]) {
    push("formatQuotedSender", [from], formatQuotedSender(from));
  }

  // The attribution's date in every language: each month, and each hour of a day.
  for (const language of LANGUAGES) {
    const format = new Intl.DateTimeFormat(language, { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
    const dates: number[][] = [];
    for (let month = 1; month <= 12; month++) dates.push([2026, month, 9, 9, 5]);
    for (let hour = 0; hour < 24; hour++) dates.push([2025, 3, 21, hour, hour * 2 + 1]);
    dates.push([1999, 11, 30, 12, 0], [2030, 2, 28, 0, 0]);
    for (const [y, mo, d, h, mi] of dates) {
      push("formatQuoteDate", [language, y, mo, d, h, mi], format.format(new Date(y, mo - 1, d, h, mi)));
    }
  }

  for (const language of LANGUAGES) {
    applyUiLanguage(language);
    for (const { name, own, msg } of MESSAGES) {
      for (const mode of ["reply", "replyAll", "forward"] as ReplyMode[]) {
        push("replyFields", [name, msg, mode, own], replyFields(msg, mode, own), { lang: language, local: local(msg.date) });
      }
      push("buildQuotedReply", [name, msg], buildQuotedReply(msg), { lang: language, local: local(msg.date) });
    }
  }
  applyUiLanguage("zh-CN");
  // Forwarding every fixture mail: the forwarded copy keeps only the forward allowlist.
  for (const m of [...fixtureMails, ...corpus.slice(0, 20)]) {
    const msg = message({ htmlBody: m.html, textBody: "" });
    push("replyFields", [m.name, msg, "forward", "me@example.test"], replyFields(msg, "forward", "me@example.test"), {
      lang: "zh-CN",
      local: local(msg.date),
    });
  }
  for (const html of SNIPPETS) {
    const msg = message({ htmlBody: html, textBody: "text & <fallback>" });
    push("replyFields", ["snippet", msg, "forward", "me@example.test"], replyFields(msg, "forward", "me@example.test"), {
      lang: "zh-CN",
      local: local(msg.date),
    });
  }

  for (const [list, input] of [
    [[], ""],
    [[], "a@example.test"],
    [["a@example.test"], "A@EXAMPLE.TEST, b@example.test;c@example.test，d@example.test；e@example.test f@example.test"],
    [["x@example.test"], "  \n "],
    [[], "a@example.test,,;;  b"],
    [["Dup@example.test"], "dup@example.test dup@example.test new@example.test NEW@example.test"],
  ] as Array<[string[], string]>) {
    push("withPendingAddresses", [list, input], withPendingAddresses(list, input));
  }
  for (const address of [
    "a@example.test", "a@", "@example.test", "plain", "", "Name <a@example.test>", "Name <a@>", "a@b@c",
    "<a@example.test>", "x <y> <z@example.test>", "lin@example.test ", "@", "a@b", "名字@例子.测试",
  ]) {
    push("incompleteAddress", [address], incompleteAddress(address));
  }

  const checks: SendCheckInput[] = [];
  const base = {
    opened: { accountId: "acct-1", to: ["lin@example.test"], cc: ["team@lumen.example"], bcc: [], isReply: true },
    sending: { accountId: "acct-1", to: ["lin@example.test"], cc: ["team@lumen.example"], bcc: [], subject: "Re: plan", text: "Sounds good", attachmentCount: 0 },
  };
  const variants: Array<[Partial<SendCheckInput["opened"]>, Partial<SendCheckInput["sending"]>]> = [
    [{}, {}],
    [{ replyNotice: "原发件人是 a。" }, {}],
    [{}, { accountId: "acct-2" }],
    [{ accountId: "" }, { accountId: "acct-2" }],
    [{}, { to: ["lin@exampel.test"] }],
    [{}, { to: ["LIN@example.test"] }],
    [{}, { cc: ["team@lumen.exmaple", "lin@other.test", "li@other.test"] }],
    [{}, { bcc: ["boss@example.test"] }],
    [{}, { text: "附件是更新后的时间表" }],
    [{}, { text: "Please see the ATTACHED file", attachmentCount: 1 }],
    [{}, { subject: "Attachment inside", text: "" }],
    [{}, { subject: "   " }],
    [{ isReply: false }, { subject: "", to: ["lin@exampel.test"], accountId: "acct-2", text: "附上" }],
    [{ replyNotice: "notice" }, { subject: "", accountId: "acct-9", to: ["lin@exmaple.test"], text: "attachment" }],
    [{ to: ["ab@x.test"] }, { to: ["ab@y.test"] }],
    [{ to: ["abc@x.test"] }, { to: ["abc@unrelated.example"] }],
    [{ to: ["Name <lin@example.test>"] }, { to: ["lin@example.tset"] }],
  ];
  for (const [opened, sending] of variants) {
    checks.push({
      opened: { ...base.opened, ...opened },
      sending: { ...base.sending, ...sending },
      accountEmail: (id) => (id === "acct-1" ? "me@example.test" : id === "acct-2" ? "work@lumen.example" : id),
    });
  }
  for (const input of checks) {
    const warnings = sendWarnings(input);
    push("sendWarnings", [{ opened: input.opened, sending: input.sending }], { warnings, concernsRecipients: concernsRecipients(warnings) });
  }

  return JSON.stringify(cases);
}
