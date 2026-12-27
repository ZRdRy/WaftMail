// The made-up mailbox behind the desktop demo. Every name, company and address is fictional.

/** Chinese first, English second. */
export type Two = readonly [string, string];

export type Box = "inbox" | "snoozed" | "sent" | "drafts" | "archive" | "junk" | "trash";
export type View = Box | "starred" | "todos" | `label:${string}`;
export type Account = "me" | "work";

export interface Attachment {
  name: Two;
  size: string;
  kind: "pdf" | "sheet" | "photo";
  /** Which drawn landscape stands in for the photo. */
  scene?: number;
}

export interface Part {
  from: Two;
  to: Two;
  /** Days ago and the time of day. */
  at: string;
  /** HTML, written here and nowhere else. */
  body: Two;
  translated?: Two;
  files?: Attachment[];
}

export interface Todo {
  text: Two;
  done?: boolean;
}

export interface Mail {
  id: string;
  acct: Account;
  box: Box;
  from: Two;
  email: string;
  subject: Two;
  subjectT?: Two;
  preview: Two;
  /** Oldest first; the last one is what the list shows. */
  parts: Part[];
  unread?: boolean;
  star?: boolean;
  needsReply?: boolean;
  label?: string;
  todos?: Todo[];
  risk?: "high" | "mid";
  finds?: [Two, Two][];
  trackers?: number;
  /** The language it was written in, if not the visitor's. */
  foreign?: Two;
  reply?: Two;
  wake?: Two;
}

/** The demo's clock stands still at 22 December 2026, 09:41. */
export const NOW = new Date(2026, 11, 22, 9, 41);

export function when(at: string) {
  const [days, time] = at.split(" ");
  const [h, m] = time.split(":").map(Number);
  const d = new Date(NOW);
  d.setDate(d.getDate() - Number(days));
  d.setHours(h, m, 0, 0);
  return d;
}

export const ACCOUNTS: Record<Account, { name: Two; email: string; who: Two; tint: string }> = {
  me: { name: ["个人", "Personal"], email: "yuan@example.com", who: ["予安", "Yu’an"], tint: "#2563eb" },
  work: { name: ["工作", "Work"], email: "yuan@studio.example", who: ["沈予安", "Shen Yu’an"], tint: "#16a34a" },
};

export const LABELS: Record<string, { name: Two; tint: string }> = {
  product: { name: ["产品", "Product"], tint: "#0088ff" },
  travel: { name: ["旅行", "Travel"], tint: "#0d9488" },
  finance: { name: ["财务", "Finance"], tint: "#f59e0b" },
};

export const PEOPLE: { name: Two; email: string }[] = [
  { name: ["陈禾", "Chen He"], email: "chenhe@qichuan.example" },
  { name: ["林晓雯", "Lin Xiaowen"], email: "xiaowen@studio.example" },
  { name: ["Lars Eriksson", "Lars Eriksson"], email: "lars@nordlys-press.example" },
  { name: ["苏黎", "Su Li"], email: "suli@studio.example" },
  { name: ["周宁", "Zhou Ning"], email: "zhouning@studio.example" },
  { name: ["Jordan Lee", "Jordan Lee"], email: "jordan@tidepool.example" },
];

const p = (...lines: string[]) => lines.map((l) => `<p>${l}</p>`).join("");
const rows = (list: [string, string][]) => `<table class="em-kv">${list.map(([k, v]) => `<tr><td>${k}</td><td>${v}</td></tr>`).join("")}</table>`;
const ME: Two = ["予安", "Yu’an"];

export const CODE = { digits: "482913", from: ["流明账号", "Lumen Account"] as Two };

export function mailbox(): Mail[] {
  return [
    {
      id: "review",
      acct: "work",
      box: "inbox",
      from: ["陈禾", "Chen He"],
      email: "chenhe@qichuan.example",
      subject: ["周五评审的材料", "Materials for Friday’s review"],
      preview: ["附件是更新后的方案，第三页的时间线改过了，麻烦周四前看一眼。", "Here is the updated plan. The timeline on page three has changed, could you take a look before Thursday?"],
      unread: true,
      needsReply: true,
      todos: [
        { text: ["周四前看完评审方案第三页", "Read page three of the plan before Thursday"] },
        { text: ["准备周五评审的两分钟开场", "Prepare a two-minute opening for Friday"] },
      ],
      reply: [
        "陈禾：\n\n方案收到了，第三页的时间线我周三看完，有问题当天告诉你。\n\n周五的开场我来准备，两分钟，讲访谈里最意外的三个发现。\n\n予安",
        "Hi Chen He,\n\nGot the plan, thank you. I will go through the timeline on page three by Wednesday and flag anything the same day.\n\nHappy to open on Friday: two minutes on the three findings that surprised us most.\n\nYu’an",
      ],
      parts: [
        {
          from: ["陈禾", "Chen He"],
          to: ["予安、林晓雯", "Yu’an, Lin Xiaowen"],
          at: "0 09:12",
          body: [
            p("予安：", "附件是更新后的方案，第三页的时间线改过了，麻烦周四前看一眼。", "评审定在周五下午三点，三楼会议室。开场想请你用两分钟讲讲用户访谈的结论。", "陈禾"),
            p("Hi Yu’an,", "Here is the updated plan. The timeline on page three has changed, could you take a look before Thursday?", "The review is on Friday at 3 pm in the third-floor meeting room. Would you open with two minutes on what the user interviews told us?", "Chen He"),
          ],
          files: [{ name: ["评审方案_v3.pdf", "Review plan v3.pdf"], size: "1.4 MB", kind: "pdf" }],
        },
      ],
    },
    {
      id: "lars",
      acct: "me",
      box: "inbox",
      from: ["Lars Eriksson", "Lars Eriksson"],
      email: "lars@nordlys-press.example",
      subject: ["Re: Notes on the spring issue", "Re: Tankar om vårnumret"],
      subjectT: ["Re: 关于春季刊的几点想法", "Re: Notes on the spring issue"],
      preview: ["Thanks for the draft. I read it on the train this morning and the opening works well.", "Tack för utkastet. Jag läste det på tåget i morse och inledningen fungerar fint."],
      unread: true,
      needsReply: true,
      foreign: ["英文", "Swedish"],
      todos: [{ text: ["节前定下春季刊封面", "Settle the spring cover before the holidays"] }],
      reply: [
        "Hi Lars,\n\nGlad the opening works. Moving the interview to the second spread is fine with me, I will rearrange the pages today.\n\nTwo cover options will be with you by Wednesday, so we can lock one before the holidays.\n\nYu’an",
        "Hej Lars,\n\nRoligt att inledningen fungerar. Intervjun får gärna flytta till andra uppslaget, jag möblerar om sidorna i dag.\n\nDu får två omslagsförslag senast på onsdag, så hinner vi låsa ett före helgerna.\n\nYu’an",
      ],
      parts: [
        {
          from: ["Lars Eriksson", "Lars Eriksson"],
          to: ME,
          at: "0 08:36",
          body: [
            p("Hi Yu’an,", "Thanks for the draft. I read it on the train this morning and the opening works well. Could we move the interview to the second spread? I will send my notes by Thursday.", "One more thing: the printer closes on 2 January, so we should lock the cover before the holidays.", "Lars"),
            p("Hej Yu’an,", "Tack för utkastet. Jag läste det på tåget i morse och inledningen fungerar fint. Kan vi flytta intervjun till andra uppslaget? Jag skickar mina anteckningar senast på torsdag.", "En sak till: tryckeriet stänger den 2 januari, så vi bör låsa omslaget före helgerna.", "Lars"),
          ],
          translated: [
            p("予安，你好：", "谢谢你发来的初稿。我今天早上在火车上读完了，开头写得很好。能不能把访谈挪到第二个跨页？我周四前把批注发给你。", "还有一件事：印厂 1 月 2 日开始放假，所以封面最好在节前定下来。", "Lars"),
            p("Hi Yu’an,", "Thanks for the draft. I read it on the train this morning and the opening works well. Could we move the interview to the second spread? I will send my notes by Thursday.", "One more thing: the printer closes on 2 January, so we should lock the cover before the holidays.", "Lars"),
          ],
        },
      ],
    },
    {
      id: "ship",
      acct: "me",
      box: "inbox",
      from: ["飞鸟物流", "Swift Parcel"],
      email: "notice@feiniao.example",
      subject: ["包裹今天 14:00 前送达", "Your parcel arrives before 14:00 today"],
      preview: ["快递员陈师傅正在派送，运单尾号 4458。", "Out for delivery. Tracking number ending in 4458."],
      unread: true,
      parts: [
        {
          from: ["飞鸟物流", "Swift Parcel"],
          to: ME,
          at: "0 08:05",
          body: [
            `<div class="em-hero" style="--a:#ff8a3c;--b:#f4511e"><small>飞鸟物流</small><h3>今天 14:00 前送达</h3><p>陈师傅正在派送</p></div><ol class="em-steps"><li class="on"><b>派送中</b><span>今天 07:42 · 西溪营业部</span></li><li><b>到达本市</b><span>今天 03:18 · 杭州转运中心</span></li><li><b>已发货</b><span>12月20日 16:40 · 大理</span></li></ol>${rows([["运单号", "FN 7736 0912 4458"], ["件数", "1 件 · 1.2 kg"]])}`,
            `<div class="em-hero" style="--a:#ff8a3c;--b:#f4511e"><small>Swift Parcel</small><h3>Arriving before 14:00 today</h3><p>Out for delivery</p></div><ol class="em-steps"><li class="on"><b>Out for delivery</b><span>Today 07:42 · Xixi depot</span></li><li><b>Reached your city</b><span>Today 03:18 · Hangzhou hub</span></li><li><b>Shipped</b><span>20 Dec 16:40 · Dali</span></li></ol>${rows([["Tracking", "FN 7736 0912 4458"], ["Parcels", "1 · 1.2 kg"]])}`,
          ],
        },
      ],
    },
    {
      id: "phish",
      acct: "me",
      box: "inbox",
      from: ["账户安全中心", "Account Security"],
      email: "notice@acct-verify.example",
      subject: ["您的账户将在 24 小时后停用", "Your account will be closed in 24 hours"],
      preview: ["请立即点击下方链接完成身份验证，否则账户将被永久停用。", "Verify your identity right away or the account will be closed for good."],
      unread: true,
      risk: "high",
      trackers: 2,
      finds: [
        [["发件人的域名没通过验证", "The sender’s domain failed its checks"], ["显示为“账户安全中心”，实际来自 acct-verify.example", "Shown as “Account Security”, sent from acct-verify.example"]],
        [["链接写的和去的不是一个地方", "The link does not go where it says"], ["“点击此处”指向 203.0.113.24", "“Click here” leads to 203.0.113.24"]],
        [["它在催你", "It is rushing you"], ["“24 小时内”“永久停用”，都是常见的话术", "“Within 24 hours”, “for good”: a familiar trick"]],
        [["它要密码和验证码", "It asks for a password and a code"], ["正规的服务不会在邮件里这样要", "A real service would not do that by email"]],
      ],
      parts: [
        {
          from: ["账户安全中心", "Account Security"],
          to: ME,
          at: "0 07:48",
          body: [
            `<h3>账户异常登录通知</h3>${p("尊敬的用户：", "我们检测到您的账户存在异常登录。请在 <b>24 小时内</b><a class='bad'>点击此处</a>完成身份验证，并填写登录密码和短信验证码，否则账户将被<b>永久停用</b>。")}<a class="em-btn bad" style="--b:#c81e1e">立即验证身份</a>`,
            `<h3>Unusual sign-in detected</h3>${p("Dear customer,", "We noticed an unusual sign-in to your account. Please <a class='bad'>click here</a> <b>within 24 hours</b> to verify your identity, entering your password and the code sent to your phone, or the account will be <b>closed for good</b>.")}<a class="em-btn bad" style="--b:#c81e1e">Verify now</a>`,
          ],
        },
      ],
    },
    {
      id: "dispatch",
      acct: "me",
      box: "inbox",
      from: ["The Lumen Dispatch", "The Lumen Dispatch"],
      email: "dispatch@lumen.example",
      subject: ["冷启动 40 毫秒、边缘缓存指南，和冬天的聚会", "40 ms cold starts, a field guide to caches, and a winter meetup"],
      preview: ["给隔离环境做快照只解决了一半问题，另一半是让调度器提前一步。", "Snapshots solved half of it. The other half was teaching the scheduler to be early."],
      unread: true,
      trackers: 1,
      parts: [
        {
          from: ["The Lumen Dispatch", "The Lumen Dispatch"],
          to: ME,
          at: "0 07:00",
          body: [
            `<div class="em-mast"><b>The Lumen Dispatch</b><span>第 47 期</span></div>${chart("全部地区 p99 冷启动")}<h3>我们怎样把冷启动压到 40 毫秒以内</h3>${p("给隔离环境做快照只解决了一半问题。另一半，是让调度器学会提前一步，把它们摆到离用户最近的地方。", "这一期还有：七种缓存过期策略和它们各自适合的天气，以及一月在杭州的线下聚会。")}`,
            `<div class="em-mast"><b>The Lumen Dispatch</b><span>Issue 47</span></div>${chart("p99 cold start, all regions")}<h3>How we got cold starts under 40 ms</h3>${p("Snapshotting isolates solved half of it. The other half was teaching the scheduler to be early, and to put them close to whoever is about to ask.", "Also in this issue: seven ways to expire a cache and the weather each one suits, and a meetup in January.")}`,
          ],
        },
      ],
    },
    {
      id: "plan",
      acct: "work",
      box: "inbox",
      from: ["林晓雯", "Lin Xiaowen"],
      email: "xiaowen@studio.example",
      subject: ["Re: Q1 发布计划和评审时间", "Re: Q1 launch plan and review date"],
      preview: ["那就定 1 月 12 日上午十点，你这边方便的话我就发日程了。", "Let’s say 12 January at 10 am. If that works for you I will send the invite."],
      unread: true,
      needsReply: true,
      label: "product",
      todos: [{ text: ["回复林晓雯：1 月 12 日上午十点是否可以", "Tell Lin Xiaowen whether 12 January, 10 am works"] }],
      reply: [
        "晓雯：\n\n1 月 12 日上午十点可以，麻烦发日程吧。\n\n四批的节奏我觉得合适，第三批之前我们再对一次数据。\n\n予安",
        "Hi Xiaowen,\n\n12 January at 10 am works for me, please send the invite.\n\nFour stages feels right. Let’s look at the numbers once more before the third one goes out.\n\nYu’an",
      ],
      parts: [
        {
          from: ["林晓雯", "Lin Xiaowen"],
          to: ["予安、周宁", "Yu’an, Zhou Ning"],
          at: "4 10:02",
          body: [p("两位好：", "Q1 的发布计划我列了一个初稿，想约个时间一起过一遍。你们一月第二周哪天方便？"), p("Hi both,", "I have a first draft of the Q1 launch plan and would like to go through it together. Which day suits you in the second week of January?")],
          files: [{ name: ["Q1 发布计划.xlsx", "Q1 launch plan.xlsx"], size: "38 KB", kind: "sheet" }],
        },
        {
          from: ["周宁", "Zhou Ning"],
          to: ["林晓雯、予安", "Lin Xiaowen, Yu’an"],
          at: "4 11:30",
          body: [p("周一或周三上午都可以，周四全天在外面。"), p("Monday or Wednesday morning is fine. I am out all day Thursday.")],
        },
        {
          from: ["我", "Me"],
          to: ["林晓雯、周宁", "Lin Xiaowen, Zhou Ning"],
          at: "1 09:15",
          body: [p("我周一可以。计划里的灰度节奏能不能再放慢一档？上次第二批放得有点急。"), p("Monday works for me. Could the rollout go a notch slower? The second stage felt rushed last time.")],
        },
        {
          from: ["林晓雯", "Lin Xiaowen"],
          to: ["予安、周宁", "Yu’an, Zhou Ning"],
          at: "1 18:24",
          body: [
            p("可以，灰度我改成四批了，第二批和第三批之间留了三天。", "那就定 1 月 12 日上午十点，你这边方便的话我就发日程了。"),
            p("Done. The rollout now has four stages, with three days between the second and the third.", "Let’s say 12 January at 10 am. If that works for you I will send the invite."),
          ],
        },
      ],
    },
    {
      id: "photos",
      acct: "me",
      box: "inbox",
      from: ["Jordan Lee", "Jordan Lee"],
      email: "jordan@tidepool.example",
      subject: ["上周末的照片", "Photos from last weekend"],
      preview: ["终于整理好了。灯塔那张是清晨拍的，那会儿风很大。", "Finally sorted. The lighthouse one is from early morning, it was very windy."],
      star: true,
      label: "travel",
      reply: [
        "Jordan：\n\n都很好看，灯塔那张最喜欢，麻烦把原图发我一份。\n\n下次还去的话叫上我，我负责扶三脚架。\n\n予安",
        "Hi Jordan,\n\nThese are lovely. The lighthouse one is my favourite, could you send me the original?\n\nCount me in next time. I will hold the tripod.\n\nYu’an",
      ],
      parts: [
        {
          from: ["Jordan Lee", "Jordan Lee"],
          to: ["予安、林见川", "Yu’an, Lin Jianchuan"],
          at: "1 21:10",
          body: [p("予安：", "终于整理好了。灯塔那张是清晨拍的，那会儿风很大，三脚架差点被吹走。", "喜欢哪张告诉我，我把原图发你。", "Jordan"), p("Hi Yu’an,", "Finally sorted. The lighthouse one is from early morning. It was so windy that the tripod nearly took off.", "Tell me which ones you like and I will send the originals.", "Jordan")],
          files: [
            { name: ["清晨的港口.jpg", "Harbour at dawn.jpg"], size: "3.1 MB", kind: "photo", scene: 0 },
            { name: ["旧灯塔.jpg", "Old lighthouse.jpg"], size: "2.8 MB", kind: "photo", scene: 2 },
            { name: ["码头的日落.jpg", "Sunset at the pier.jpg"], size: "3.4 MB", kind: "photo", scene: 4 },
          ],
        },
      ],
    },
    {
      id: "weekly",
      acct: "work",
      box: "inbox",
      from: ["小林", "Kobayashi"],
      email: "kobayashi@studio.example",
      subject: ["第 51 周周报", "Week 51 report"],
      preview: ["登录页改版已上线，搜索延迟降到 120 ms，下周开始测试新版同步。", "The new sign-in page is live, search is down to 120 ms, and sync testing starts next week."],
      label: "product",
      parts: [
        {
          from: ["小林", "Kobayashi"],
          to: ["产品组", "Product team"],
          at: "1 17:40",
          body: [
            `${p("大家好，本周的进展：")}<ul><li>登录页改版已上线</li><li>搜索延迟降到 120 ms</li><li>下周开始测试新版同步</li></ul>${p("上周提的问题都解决了，还有遗漏的直接回复我。", "小林")}`,
            `${p("Hi all, this week:")}<ul><li>The new sign-in page is live</li><li>Search latency is down to 120 ms</li><li>Testing of the new sync starts next week</li></ul>${p("Everything raised last week is fixed. If I missed something, just reply.", "Kobayashi")}`,
          ],
        },
      ],
    },
    {
      id: "bill",
      acct: "me",
      box: "inbox",
      from: ["北风银行信用卡", "Northwind Bank"],
      email: "card@beifeng-bank.example",
      subject: ["12 月账单：本期应还 ¥3,286.40", "December statement: ¥3,286.40 due"],
      preview: ["最后还款日 12月28日，请按时还款。", "Payment is due by 28 December."],
      todos: [{ text: ["12月28日前还信用卡 ¥3,286.40", "Pay the card, ¥3,286.40, by 28 December"] }],
      parts: [
        {
          from: ["北风银行信用卡", "Northwind Bank"],
          to: ME,
          at: "1 10:00",
          body: [
            `<div class="em-card"><small>北风白金信用卡 · 尾号 0937</small><span>本期应还</span><b>¥3,286.40</b><i>最后还款日 12月28日 周一</i></div>${rows([["账单周期", "11月19日 – 12月18日"], ["最低还款额", "¥328.64"], ["可用额度", "¥46,713.60"]])}`,
            `<div class="em-card"><small>Northwind Platinum · ending 0937</small><span>Amount due</span><b>¥3,286.40</b><i>Due Monday 28 December</i></div>${rows([["Statement period", "19 Nov – 18 Dec"], ["Minimum payment", "¥328.64"], ["Credit left", "¥46,713.60"]])}`,
          ],
        },
      ],
    },
    {
      id: "invoice",
      acct: "work",
      box: "inbox",
      from: ["电子发票服务", "E-invoice Service"],
      email: "invoice@lumen.example",
      subject: ["你的发票已开好 · ¥1,280.00", "Your invoice is ready · ¥1,280.00"],
      preview: ["流明云计算（示例）有限公司已为你开具数电发票。", "Lumen Cloud (Example) Ltd. has issued your invoice."],
      label: "finance",
      parts: [
        {
          from: ["电子发票服务", "E-invoice Service"],
          to: ME,
          at: "1 09:30",
          body: [
            `<h3>你的发票已开好</h3>${p("流明云计算（示例）有限公司已为你开具数电发票，PDF 在附件里。")}${rows([["价税合计", "<b>¥1,280.00</b>"], ["购买方", "远山工作室"], ["开票日期", "2026年12月21日"]])}`,
            `<h3>Your invoice is ready</h3>${p("Lumen Cloud (Example) Ltd. has issued your invoice. The PDF is attached.")}${rows([["Total", "<b>¥1,280.00</b>"], ["Billed to", "Far Hills Studio"], ["Date", "21 December 2026"]])}`,
          ],
          files: [{ name: ["发票_12345678.pdf", "Invoice 12345678.pdf"], size: "86 KB", kind: "pdf" }],
        },
      ],
    },
    {
      id: "hike",
      acct: "me",
      box: "inbox",
      from: ["林见川", "Lin Jianchuan"],
      email: "jianchuan@qingyu.example",
      subject: ["周末去爬山吗", "A hike this weekend?"],
      preview: ["天气预报说周六放晴，早上七点出发怎么样？", "They say it clears up on Saturday. Shall we leave at seven?"],
      parts: [
        {
          from: ["林见川", "Lin Jianchuan"],
          to: ME,
          at: "2 20:16",
          body: [p("天气预报说周六放晴，早上七点出发怎么样？我带水和面包。", "见川"), p("They say it clears up on Saturday. Shall we leave at seven? I will bring water and bread.", "Jianchuan")],
        },
      ],
      reply: ["好，七点老地方见。我带咖啡。\n\n予安", "Seven it is, usual place. I will bring coffee.\n\nYu’an"],
    },
    {
      id: "sale",
      acct: "me",
      box: "inbox",
      from: ["Kestrel", "Kestrel"],
      email: "hello@kestrel.example",
      subject: ["冬季特卖 6 折，最后一天", "Winter sale, 40% off, last day"],
      preview: ["暖和的衣服，冷静的价格。今晚 24:00 结束。", "Warm clothes, cool prices. Ends at midnight."],
      trackers: 3,
      parts: [
        {
          from: ["Kestrel", "Kestrel"],
          to: ME,
          at: "3 11:00",
          body: [
            `<div class="em-hero" style="--a:#1b3b5f;--b:#0d1f36"><small>KESTREL</small><h3>冬季特卖 6 折</h3><p>最后一天，今晚 24:00 结束</p></div>${p("余烬羊毛衫 <s>¥880</s> <b>¥528</b>，还有几件外套也在里面。")}`,
            `<div class="em-hero" style="--a:#1b3b5f;--b:#0d1f36"><small>KESTREL</small><h3>Winter sale, 40% off</h3><p>Last day, ends at midnight</p></div>${p("The Ember sweater <s>¥880</s> <b>¥528</b>, and a few coats are in there too.")}`,
          ],
        },
      ],
    },
    {
      id: "maint",
      acct: "work",
      box: "inbox",
      from: ["流明云", "Lumen Cloud"],
      email: "status@lumen.example",
      subject: ["12 月 26 日凌晨升级存储层", "Storage upgrade in the early hours of 26 December"],
      preview: ["期间读取不受影响，写入最多可能延迟 90 秒。", "Reads are unaffected. Writes may be delayed by up to 90 seconds."],
      parts: [
        {
          from: ["流明云", "Lumen Cloud"],
          to: ME,
          at: "8 16:00",
          body: [p("我们将在 <b>12月26日 02:00–04:00</b> 升级华北 3 区的存储层。期间读取不受影响，写入最多可能延迟 90 秒，你不需要做任何操作。"), p("We will upgrade the storage layer on <b>26 December, 02:00–04:00</b>. Reads are unaffected, writes may be delayed by up to 90 seconds. There is nothing you need to do.")],
        },
      ],
    },
    {
      id: "rent",
      acct: "me",
      box: "snoozed",
      from: ["李阿姨", "Mrs. Li"],
      email: "li.house@example.org",
      subject: ["明年续租的事", "Renewing the lease"],
      preview: ["合同二月到期，想先问问你的打算，租金可以不变。", "The lease runs out in February. What are your plans? The rent can stay the same."],
      wake: ["今晚 20:00", "Tonight 20:00"],
      parts: [
        {
          from: ["李阿姨", "Mrs. Li"],
          to: ME,
          at: "3 19:22",
          body: [p("小沈：", "合同二月到期，想先问问你的打算。继续住的话租金可以不变，热水器我年前找人换新的。", "李阿姨"), p("Hello,", "The lease runs out in February, so I wanted to ask what your plans are. If you stay, the rent stays the same, and I will have the water heater replaced before the new year.", "Mrs. Li")],
        },
      ],
      reply: ["李阿姨：\n\n我打算继续住，合同还是一年一签就好。热水器的事麻烦您了。\n\n予安", "Dear Mrs. Li,\n\nI would like to stay, one year at a time as before. Thank you for seeing to the water heater.\n\nYu’an"],
    },
    {
      id: "draft",
      acct: "work",
      box: "drafts",
      from: ["苏黎", "Su Li"],
      email: "suli@studio.example",
      subject: ["访谈提纲", "Interview outline"],
      preview: ["三个问题先发你看看：第一次打开时最想做什么……", "Three questions to start with: what did you want to do first…"],
      parts: [
        {
          from: ["我", "Me"],
          to: ["苏黎", "Su Li"],
          at: "0 08:20",
          body: [p("苏黎：", "三个问题先发你看看："), p("Hi Su Li,", "Three questions to start with:")],
        },
      ],
      reply: [
        "苏黎：\n\n三个问题先发你看看：\n\n1. 第一次打开时最想做什么\n2. 哪一步停下来了\n3. 如果只留一个功能，会留哪个\n\n予安",
        "Hi Su Li,\n\nThree questions to start with:\n\n1. What did you want to do first when you opened it\n2. Where did you stop\n3. If you could keep one feature, which one\n\nYu’an",
      ],
    },
    {
      id: "sent1",
      acct: "me",
      box: "sent",
      from: ["Lars Eriksson", "Lars Eriksson"],
      email: "lars@nordlys-press.example",
      subject: ["春季刊初稿", "Spring issue, first draft"],
      preview: ["初稿发你了，访谈有点长，你觉得哪里可以删就告诉我。", "The first draft is attached. The interview runs a little long, tell me what you would cut."],
      parts: [
        {
          from: ["我", "Me"],
          to: ["Lars Eriksson", "Lars Eriksson"],
          at: "1 15:20",
          body: [p("Lars，你好：", "初稿发你了，访谈有点长，你觉得哪里可以删就告诉我。", "予安"), p("Hi Lars,", "The first draft is attached. The interview runs a little long, tell me what you would cut.", "Yu’an")],
        },
      ],
    },
    {
      id: "arch1",
      acct: "work",
      box: "archive",
      from: ["苏黎", "Su Li"],
      email: "suli@studio.example",
      subject: ["访谈录音整理好了", "Interview recordings are ready"],
      preview: ["五位用户，文字稿在共享文件夹里，重点我标黄了。", "Five people. Transcripts are in the shared folder, the key parts are highlighted."],
      parts: [
        {
          from: ["苏黎", "Su Li"],
          to: ME,
          at: "6 17:18",
          body: [p("五位用户，文字稿在共享文件夹里，重点我标黄了。", "第三位说的“找不到上次写到哪”很有意思，建议先听那一段。", "苏黎"), p("Five people. Transcripts are in the shared folder, the key parts are highlighted.", "The third one says “I could not find where I left off”, which is interesting. I would start there.", "Su Li")],
        },
      ],
    },
    {
      id: "junk1",
      acct: "me",
      box: "junk",
      from: ["幸运抽奖办", "Lucky Draw Office"],
      email: "win@lucky-draw.example",
      subject: ["恭喜您获得一台新手机", "Congratulations, you won a new phone"],
      preview: ["请在今日内填写收货地址与身份证号领取。", "Send your address and ID number today to claim it."],
      risk: "mid",
      finds: [
        [["发件人的域名没有验证记录", "The sender’s domain has no records to check"], ["没有查到 SPF 和 DMARC", "No SPF and no DMARC"]],
        [["它要你的身份证号", "It wants your ID number"], ["不要填写", "Do not send it"]],
      ],
      parts: [
        {
          from: ["幸运抽奖办", "Lucky Draw Office"],
          to: ME,
          at: "2 03:12",
          body: [p("恭喜您获得一台新手机！请在今日内填写收货地址与身份证号领取。"), p("Congratulations, you won a new phone! Send your address and ID number today to claim it.")],
        },
      ],
    },
    {
      id: "trash1",
      acct: "me",
      box: "trash",
      from: ["某健身房", "A certain gym"],
      email: "ad@gym.example",
      subject: ["年卡限时优惠", "Annual pass, limited offer"],
      preview: ["两人同行再减 300 元。", "Bring a friend and save ¥300 more."],
      parts: [{ from: ["某健身房", "A certain gym"], to: ME, at: "4 09:00", body: [p("两人同行再减 300 元。"), p("Bring a friend and save ¥300 more.")] }],
    },
  ];
}

/** What a press on “refresh” brings in. */
export const ARRIVAL: Mail = {
  id: "fresh",
  acct: "work",
  box: "inbox",
  from: ["苏黎", "Su Li"],
  email: "suli@studio.example",
  subject: ["访谈改到周三下午", "Interviews moved to Wednesday afternoon"],
  preview: ["第四位用户临时有事，我把三场都挪到了周三下午两点以后。", "The fourth person had to reschedule, so all three are now on Wednesday after two."],
  unread: true,
  reply: ["苏黎：\n\n周三下午可以，我两点前到。提纲我今天再改一版发你。\n\n予安", "Hi Su Li,\n\nWednesday afternoon is fine, I will be there before two. I will send you a new version of the outline today.\n\nYu’an"],
  parts: [
    {
      from: ["苏黎", "Su Li"],
      to: ME,
      at: "0 09:41",
      body: [p("予安：", "第四位用户临时有事，我把三场都挪到了周三下午两点以后，会议室没变。", "苏黎"), p("Hi Yu’an,", "The fourth person had to reschedule, so all three interviews are now on Wednesday after two. Same room.", "Su Li")],
    },
  ],
};

function chart(caption: string) {
  return `<svg class="em-chart" viewBox="0 0 340 132" role="img" aria-label="${caption}"><rect width="340" height="132" rx="8" fill="#0f2350"/><path d="M24 104H316M24 76H316M24 48H316" stroke="#2c4a8f"/><path d="M24 34C64 38 84 52 118 60s66 34 102 43 60 7 94 8" fill="none" stroke="#5fd0ff" stroke-width="3.5" stroke-linecap="round"/><circle cx="314" cy="111" r="5" fill="#fff"/><text x="24" y="24" fill="#fff" font-size="17" font-weight="700">40 ms</text><text x="80" y="23" fill="#9db8ee" font-size="10">${caption}</text></svg>`;
}

/** Drawn landscapes stand in for photographs. */
export function landscape(n: number) {
  const sky = [["#ffd9b0", "#f7a072", "#7d6b91"], ["#bfe3ff", "#7fb8e8", "#3a6ea5"], ["#fde2c8", "#e8a28c", "#5b5f8d"], ["#d7f0ee", "#8fc9c7", "#2f6f77"], ["#1f2a55", "#4a4f8c", "#d98b6a"]][n % 5];
  const ridge = ["0,150 60,96 110,128 170,70 240,124 300,92 400,140", "0,140 80,110 150,60 210,112 290,84 400,120", "0,126 70,140 140,98 220,128 310,76 400,130", "0,150 90,118 160,132 250,86 330,120 400,104", "0,132 60,112 150,130 230,96 320,122 400,110"][n % 5];
  const [x, y, r] = [[290, 74, 20], [96, 60, 18], [210, 70, 24], [320, 56, 15], [130, 96, 22]][n % 5];
  return `<svg viewBox="0 0 400 300" preserveAspectRatio="xMidYMid slice" aria-hidden="true"><defs><linearGradient id="dk${n}" x2="0" y2="1"><stop stop-color="${sky[0]}"/><stop offset=".62" stop-color="${sky[1]}"/></linearGradient><linearGradient id="dw${n}" x2="0" y2="1"><stop stop-color="${sky[1]}"/><stop offset="1" stop-color="${sky[2]}"/></linearGradient></defs><path fill="url(#dk${n})" d="M0 0h400v300H0z"/><circle cx="${x}" cy="${y}" r="${r}" fill="#fff" opacity=".82"/><path fill="${sky[2]}" opacity=".55" d="M${ridge} 400,190 0,190z"/><path fill="${sky[2]}" opacity=".9" d="M0 178 90 140 180 172 260 146 400 180v20H0z"/><path fill="url(#dw${n})" d="M0 190h400v110H0z"/><path stroke="#fff" stroke-opacity=".36" stroke-width="2" stroke-linecap="round" d="M${x - 30} 214h60M${x - 18} 230h36M${x - 40} 248h80"/></svg>`;
}
