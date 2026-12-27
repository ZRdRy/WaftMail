// What the AI model and the translation service "answer" in the Chinese demo. Nothing is asked over the network.

/** Reply drafts by mail and intent: the first try, another version, a short one and a longer one. */
export const Drafts = {
  review: {
    confirm: [
      "陈禾：\n\n收到。第三页我今晚看完，周四上午把意见发你。周五三点准时到，开场两分钟由我来讲访谈结论。",
      "陈禾：\n\n方案收到了，时间线的改动我会重点看。最晚周四中午给你反馈，周五的开场也没问题。",
      "收到，周四上午给你意见。周五开场我来讲。",
      "陈禾：\n\n方案收到，谢谢你把第三页的时间线重新理了一遍。\n\n我今晚先通读，周四上午把意见整理好发你，重点会放在灰度节奏和各组的衔接上。周五下午三点我准时到三楼会议室，开场两分钟由我来讲用户访谈的结论，讲完直接进入方案。",
    ],
    ask: [
      "陈禾：\n\n方案收到。想先确认两点：第三页的时间线往后移了几天？灰度第二批是不是也跟着推迟？\n\n确认后我周四给你完整意见。",
      "陈禾：\n\n看之前先问一下，这次时间线改动的原因是开发排期还是评审意见？我好有侧重地看。",
      "第三页的时间线具体移了几天？灰度也跟着推迟吗？",
      "陈禾：\n\n方案收到。为了周五讨论得更集中，想先确认三件事：\n\n1. 时间线整体往后移了几天\n2. 灰度第二批是否一起推迟\n3. 发布日期有没有变化\n\n你方便时回我一句就行，我周四给完整意见。",
    ],
    thanks: [
      "陈禾：\n\n辛苦了，这一版比上次清楚很多。我周四前看完给你反馈。",
      "陈禾：\n\n谢谢你这么快就更新好了，时间线这样排我心里踏实多了。",
      "辛苦了，我周四前看完。",
      "陈禾：\n\n辛苦了。上次大家提的几个问题这一版都接住了，时间线也比之前清楚很多。我周四前看完，把意见一次性整理给你，周五见。",
    ],
    decline: [
      "陈禾：\n\n方案收到。周五下午我已有安排，抱歉不能到场。意见我会在周四前写好发你，开场的访谈结论可以请苏黎来讲。",
      "陈禾：\n\n很抱歉，周五三点我在外面，赶不回来。能不能改到周五上午？如果不方便，我周四把意见写详细些发你。",
      "抱歉，周五下午来不了，周四把书面意见发你。",
      "陈禾：\n\n方案收到，也谢谢你的邀请。周五下午我有一个早已定下的外部会议，抱歉不能到场。\n\n我会在周四前把意见逐条写好发你，访谈结论可以请苏黎代讲，她全程参与了访谈。评审后如果需要，我周五晚上随时可以电话。",
    ],
  },
  plan: {
    confirm: [
      "晓雯：\n\n1 月 12 日上午十点可以，麻烦发日程。四批灰度这样排很稳，第二批的观察数据我来准备。",
      "晓雯：\n\n时间没问题，1 月 12 日见。灰度的调整也同意，多留三天很有必要。",
      "可以，1 月 12 日上午十点见。",
      "晓雯：\n\n1 月 12 日上午十点我可以，麻烦直接发日程。\n\n灰度改成四批我赞成，第二批和第三批之间留三天，正好够看完整的留存数据。这部分的看板我来准备，评审前一天发给你和周宁。",
    ],
  },
  lars: {
    confirm: [
      "Hi Lars,\n\nMoving the interview to the second spread works for me. I will wait for your notes on Thursday, and we can lock the cover before the 24th.\n\nYu'an",
      "Hi Lars,\n\nGood idea, the interview breathes better on the second spread. Let's settle the cover this week.\n\nYu'an",
      "Works for me. Waiting for your notes on Thursday.\n\nYu'an",
      "Hi Lars,\n\nThank you for reading it so quickly. Moving the interview to the second spread is a good call, and I will trim it to fit.\n\nI will wait for your notes on Thursday. For the cover, I can send two options tomorrow so that we can lock it before the 24th, well ahead of the printer's holiday.\n\nYu'an",
    ],
  },
  hike: {
    confirm: [
      "见川：\n\n好，七点老地方见。我带咖啡和一点水果。",
      "见川：\n\n没问题，周六见。山上可能有风，记得多带一件。",
      "好，七点见。",
      "见川：\n\n好，七点老地方见。我带咖啡和一点水果，你带水和面包就够了。看天气预报山顶风不小，记得多带一件外套。",
    ],
  },
  any: {
    confirm: [
      "你好：\n\n邮件收到了，没有问题，就按你说的来。如有变化我会及时告诉你。",
      "你好：\n\n已经看过，同意这样安排。",
      "收到，没问题。",
      "你好：\n\n邮件收到了，内容我都看过，没有问题，就按你说的来。\n\n后面如果有变化，我会第一时间告诉你；你那边有新的进展也欢迎随时联系我。",
    ],
    ask: [
      "你好：\n\n邮件收到。想再确认一下具体的时间和需要我准备的材料，方便时回复我一下，谢谢。",
      "你好：\n\n有两个细节想确认：最晚什么时候需要答复？是否需要我提供别的信息？",
      "想确认下具体时间，谢谢。",
      "你好：\n\n邮件收到，谢谢。为了避免遗漏，想再确认几点：最晚什么时候需要答复，需要我准备哪些材料，以及后续由谁对接。\n\n方便时回复我即可。",
    ],
    thanks: [
      "你好：\n\n谢谢你的来信，也辛苦你费心安排。",
      "你好：\n\n非常感谢，帮了大忙。",
      "谢谢，辛苦了。",
      "你好：\n\n谢谢你的来信，也辛苦你把每个细节都安排得这么周到。后续有需要我配合的地方，直接告诉我就好。",
    ],
    decline: [
      "你好：\n\n谢谢你的邀请。这段时间安排比较满，这次恐怕没办法参加，希望下次有机会。",
      "你好：\n\n很抱歉，这次没办法答应。如果时间能往后挪两周，我很愿意再聊聊。",
      "抱歉，这次没办法参加。",
      "你好：\n\n谢谢你想到我。这段时间手上的事情比较多，如果勉强答应，恐怕没办法做好，所以这次只能遗憾地谢绝。\n\n希望下次有机会合作，也祝一切顺利。",
    ],
    write: [
      "各位好：\n\n原定周三的例会改到周四下午两点，地点不变。请提前把本周进展填到共享表里，会上只讨论需要一起决定的事。\n\n有冲突的同事请在今天下班前告诉我。",
      "大家好：\n\n因为评审调整，周三例会挪到周四 14:00，还是老地方。进展请提前写进共享表。",
      "例会改到周四下午两点，请提前更新共享表。",
      "各位好：\n\n因为周五有方案评审，原定周三的例会改到周四下午两点，地点仍在三楼会议室。\n\n为了把时间留给讨论，请大家在周四中午前把本周进展填到共享表里，会上只过需要一起决定的事项。时间有冲突的同事，请在今天下班前告诉我，我再协调。",
    ],
  },
};

export const Templates = [
  { name: "跟进提醒", text: "你好：\n\n想跟进一下上次说的那件事，不知道有没有新的进展？\n\n方便时回复我即可。" },
  { name: "会议邀请", text: "各位好：\n\n想约一个 30 分钟的会，议题是：\n\n时间：\n地点：" },
  { name: "感谢回复", text: "你好：\n\n谢谢你这么快回复，信息很完整，我这边先推进。" },
];

/** Answers to questions about a mail, by its id. */
export const Answers = {
  explain: {
    review: "陈禾更新了评审方案，改动集中在第三页的时间线。他希望你在周四前看完，因为周五下午三点就要评审。",
    plan: "林晓雯接受了你放慢灰度的建议，现在等你确认 1 月 12 日上午十点。",
    other: "这句话是在说明事情的进展，并请你在约定时间前给出回应。",
  },
  points: {
    review:
      "· 方案更新到 v3，第三页时间线有改动\n· 周四前看完\n· 周五 15:00 在三楼会议室评审\n· 你需要准备两分钟开场，讲用户访谈结论",
    plan: "· 灰度改为四批，第二、三批之间留三天\n· 评审定在 1 月 12 日上午十点\n· 等你确认后发日程",
    lars: "· 初稿的开头写得很好\n· 建议把访谈挪到第二个跨页\n· 批注周四前发来\n· 封面要在 1 月 2 日前定下来",
    other: "· 对方在等你的答复\n· 没有明确的截止时间",
  },
  ask: {
    review: "从邮件看，这次只改了第三页的时间线，评审时间没有变，还是周五下午三点。",
    plan: "从邮件看，改动在第二批和第三批灰度：中间留出三天观察。评审时间是 1 月 12 日上午十点。",
    other: "邮件里没有直接写明。对方在等你的答复，没有提到别的时间。",
  },
};

/** The visitor's own language, and the one a mail in it is translated to. */
export const Tongue = { home: "简体中文", away: "英文", isHome: (s) => /[\u4e00-\u9fff]/.test(s) };

/** Sentences the demo can translate, both ways. */
export const Lines = {
  away: [
    [
      "附件是更新后的方案，第三页的时间线改过了，麻烦周四前看一眼。",
      "The updated proposal is attached. The timeline on page three has changed, so please take a look before Thursday.",
    ],
    ["评审定在周五下午三点，三楼会议室。", "The review is on Friday at 3 pm, in the third-floor room."],
    [
      "开场想请你用两分钟讲讲用户访谈的结论。",
      "Could you open with two minutes on what we learned from the interviews?",
    ],
    [
      "Q1 的发布计划我列了一个初稿，想约个时间一起过一遍。",
      "I have a first draft of the Q1 release plan and would like to go through it together.",
    ],
    ["你们一月第二周哪天方便？", "Which day suits you in the second week of January?"],
    ["周一或周三上午都可以，周四全天在外面。", "Monday or Wednesday morning works. I’m out all Thursday."],
    ["我周一可以。", "Monday works for me."],
    ["计划里的灰度节奏能不能再放慢一档？", "Could the rollout in the plan go one notch slower?"],
    ["上次第二批放得有点急。", "The second batch felt rushed last time."],
    [
      "可以，灰度我改成四批了，第二批和第三批之间留了三天。",
      "Sure. I split the rollout into four batches and left three days between the second and the third.",
    ],
    [
      "那就定 1 月 12 日上午十点，你这边方便的话我就发日程了。",
      "January 12 at ten, then. If that suits you, I’ll send the invite.",
    ],
    ["终于整理好了。", "Finally sorted them."],
    [
      "灯塔那张是清晨拍的，那会儿风很大，三脚架差点被吹走。",
      "The lighthouse one is from early morning, when the wind nearly took the tripod.",
    ],
    ["喜欢哪张告诉我，我把原图发你。", "Tell me which ones you like and I’ll send you the originals."],
    ["天气预报说周六放晴，早上七点出发怎么样？", "The forecast says Saturday will clear up. Shall we leave at seven?"],
    ["我带水和面包。", "I’ll bring water and bread."],
    ["好，七点老地方见。", "Seven at the usual place."],
    ["我带咖啡。", "I’ll bring coffee."],
  ],
  home: [
    ["Thanks for the draft.", "谢谢你发来的初稿。"],
    ["I read it on the train this morning and the opening works well.", "我今天早上在火车上读完了，开头写得很好。"],
    ["Could we move the interview to the second spread?", "能不能把访谈挪到第二个跨页？"],
    ["I will send my notes by Thursday.", "我周四前把批注发给你。"],
    [
      "One more thing: the printer closes on 2 January, so we should lock the cover before the holidays.",
      "还有一件事：印厂 1 月 2 日开始放假，所以封面最好在节前定下来。",
    ],
    [
      "We detected something unusual about a recent sign-in to your Meridian account.",
      "我们发现最近一次登录你的 Meridian 账户时有些异常。",
    ],
    ["To help keep you safe, we have blocked access for that sign-in.", "为了保护你的安全，我们已阻止那次登录。"],
  ],
};

/** The two drafts in the drafts box, rewritten. */
export const Rewritten = {
  d1: {
    polish:
      "苏黎：\n\n访谈的三个问题我先拟好了，请你看看：\n\n1. 第一次打开时，你最想做什么？\n2. 你在哪一步停了下来？\n3. 如果只能留下一个功能，你会留哪个？\n\n有要调整的地方直接改就好。",
    short: "苏黎：三个访谈问题先发你，方便时看看。",
    long: "苏黎：\n\n访谈的三个问题我先拟好了，想请你把把关：\n\n1. 第一次打开时，你最想做什么？（看看大家带着什么期待来）\n2. 你在哪一步停了下来？当时在想什么？\n3. 如果只能留下一个功能，你会留哪个？为什么？\n\n每个问题留五分钟左右，前后各留一点闲聊的时间。有要调整的地方直接改就好。",
    en: "Hi Su Li,\n\nHere are the three questions first:\n\n1. What did you most want to do when you first opened it?\n2. Where did you stop?\n3. If you could keep only one feature, which one?",
  },
  d2: {
    polish: "李阿姨：\n\n您好！我打算继续住，合同还是一年一签就好。热水器的事麻烦您了。\n\n予安",
    short: "李阿姨，我继续住，合同一年一签。热水器麻烦您了。",
    long: "李阿姨：\n\n您好！谢谢您提前来问。我打算继续住，合同还是一年一签就好，租金按原来的来。热水器年前能换的话最好，师傅上门前跟我说一声，我在家等。\n\n予安",
    en: "Dear Mrs. Li,\n\nI would like to stay. A one-year contract is fine again. Thank you for taking care of the water heater.\n\nYu'an",
  },
};

/** The drafts written by AI, in the other language. */
export const Abroad = {
  review: {
    en: "Hi Chen He,\n\nGot it. I will read page three tonight and send you my notes on Thursday morning. See you on Friday at three. I will open with two minutes on the interviews.\n\nYu'an",
  },
  plan: {
    en: "Hi Xiaowen,\n\nJanuary 12 at ten works for me, please send the invite. Four batches is a safe plan. I will prepare the numbers for the second one.\n\nYu'an",
  },
  lars: { zh: "Lars，你好：\n\n把访谈挪到第二个跨页没问题。我等你周四的批注，封面我们在 24 号之前定下来。\n\n予安" },
  any: {
    en: "Hello,\n\nThank you, I have your message. Everything looks fine, let's do it your way.\n\nYu'an",
    zh: "你好：\n\n邮件收到了，没有问题，就按你说的来。\n\n予安",
  },
};

/** What AI can do with a draft: id, name, icon. */
export const Rewrites = [
  ["polish", "润色优化", "wand-sparkles"],
  ["fix", "纠错排版", "check-check"],
  ["order", "整理结构", "layout-list"],
  ["short", "更简洁", "fold-vertical"],
  ["formal", "更专业", "briefcase"],
  ["en", "译英文", "En"],
  ["long", "更详尽", "unfold-vertical"],
  ["warm", "更友好", "smile"],
  ["zh", "译中文", "中"],
];
