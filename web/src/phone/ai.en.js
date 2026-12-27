// What the AI model and the translation service "answer" in the English demo. Nothing is asked over the network.

/** Reply drafts by mail and intent: the first try, another version, a short one and a longer one. */
export const Drafts = {
  review: {
    confirm: [
      "Hi Priya,\n\nGot it. I will read page three tonight and send my notes on Thursday morning. See you Friday at three, and I’ll open with two minutes on the interviews.\n\nNoor",
      "Hi Priya,\n\nThe proposal is here, thank you. I’ll look closely at the new timeline and get back to you by Thursday noon. The Friday opening is no problem either.\n\nNoor",
      "Got it. Notes on Thursday morning, and I’ll open on Friday.\n\nNoor",
      "Hi Priya,\n\nThank you for sorting out the timeline on page three.\n\nI’ll read it through tonight and send you all my notes on Thursday morning, mostly about the pace of the rollout and how the teams connect. I’ll be in the third-floor room at three on Friday and open with two minutes on what we learned from the interviews, then we can go straight into the proposal.\n\nNoor",
    ],
    ask: [
      "Hi Priya,\n\nThank you. Two things before I read it: by how many days did the timeline on page three move, and does the second rollout batch move with it?\n\nOnce I know, you’ll have my full notes on Thursday.\n\nNoor",
      "Hi Priya,\n\nOne question first: did the timeline change because of the development schedule or the last review? Then I know what to look for.\n\nNoor",
      "By how many days did page three move? Does the rollout move too?\n\nNoor",
      "Hi Priya,\n\nThank you for the proposal. To keep Friday focused, I’d like to check three things first:\n\n1. How many days did the timeline move?\n2. Does the second batch move with it?\n3. Is the release date still the same?\n\nA short answer is enough. You’ll have my full notes on Thursday.\n\nNoor",
    ],
    thanks: [
      "Hi Priya,\n\nThank you, this version is much clearer than the last one. You’ll have my notes before Thursday.\n\nNoor",
      "Hi Priya,\n\nThank you for updating it so quickly. The timeline makes a lot more sense this way.\n\nNoor",
      "Thank you! I’ll read it before Thursday.\n\nNoor",
      "Hi Priya,\n\nThank you for all the work. This version answers the questions from last time, and the timeline is far clearer. I’ll read it before Thursday and send you everything in one go. See you Friday.\n\nNoor",
    ],
    decline: [
      "Hi Priya,\n\nThank you for the proposal. I’m sorry, I already have something on Friday afternoon and can’t be there. You’ll have my notes in writing before Thursday, and Maya could open with the interviews.\n\nNoor",
      "Hi Priya,\n\nI’m sorry, I’m out on Friday at three and won’t be back in time. Could we meet on Friday morning instead? If not, I’ll send detailed notes on Thursday.\n\nNoor",
      "Sorry, I can’t make Friday afternoon. Written notes on Thursday.\n\nNoor",
      "Hi Priya,\n\nThank you for the proposal and the invitation. I have an outside meeting on Friday afternoon that was fixed a while ago, so I’m sorry I can’t be there.\n\nI’ll write up my notes point by point before Thursday. Maya sat in on every interview and could present the results for me. If you need anything after the review, call me on Friday evening.\n\nNoor",
    ],
  },
  plan: {
    confirm: [
      "Hi Elena,\n\nJanuary 12 at ten works, please send the invite. Four batches is a safe plan. I’ll prepare the numbers for the second one.\n\nNoor",
      "Hi Elena,\n\nThe time is fine, see you on January 12. I agree with the new rollout too, the three extra days are worth it.\n\nNoor",
      "Works for me. January 12 at ten.\n\nNoor",
      "Hi Elena,\n\nJanuary 12 at ten works for me, please go ahead and send the invite.\n\nI’m all for four batches. Three days between the second and the third is just enough to see how many people stay. I’ll prepare that dashboard and send it to you and Theo the day before.\n\nNoor",
    ],
  },
  lars: {
    confirm: [
      "Hi Chen He,\n\nMoving the interview to the second spread works for me. I will wait for your notes on Thursday, and we can lock the cover before the 24th.\n\nNoor",
      "Hi Chen He,\n\nGood idea, the interview breathes better on the second spread. Let’s settle the cover this week.\n\nNoor",
      "Works for me. Waiting for your notes on Thursday.\n\nNoor",
      "Hi Chen He,\n\nThank you for reading it so quickly. Moving the interview to the second spread is a good call, and I will trim it to fit.\n\nI will wait for your notes on Thursday. For the cover, I can send two options tomorrow so that we can lock it before the 24th, well ahead of the printer’s holiday.\n\nNoor",
    ],
  },
  hike: {
    confirm: [
      "Hi Nia,\n\nSeven at the usual place. I’ll bring coffee and some fruit.\n\nNoor",
      "Hi Nia,\n\nSounds good, see you on Saturday. It may be windy up there, so bring an extra layer.\n\nNoor",
      "Seven it is.\n\nNoor",
      "Hi Nia,\n\nSeven at the usual place. I’ll bring coffee and some fruit, so water and bread is all you need. The forecast says it’s windy at the top, so bring an extra jacket.\n\nNoor",
    ],
  },
  any: {
    confirm: [
      "Hello,\n\nThank you, I have your message. Everything looks fine, let’s do it your way. I’ll let you know if anything changes.\n\nNoor",
      "Hello,\n\nI’ve read it and agree with the plan.\n\nNoor",
      "Got it, all good.\n\nNoor",
      "Hello,\n\nThank you for your message. I’ve read all of it and everything looks fine, so let’s do it your way.\n\nIf anything changes, you’ll be the first to know. And please write any time there is news on your side.\n\nNoor",
    ],
    ask: [
      "Hello,\n\nThank you for your message. Could you tell me the exact time and what I should prepare? A short reply is enough.\n\nNoor",
      "Hello,\n\nTwo details I’d like to check: when do you need an answer at the latest, and is there anything else you need from me?\n\nNoor",
      "Could you confirm the exact time? Thank you.\n\nNoor",
      "Hello,\n\nThank you for your message. Just so nothing gets missed: when do you need an answer at the latest, what should I prepare, and who is my contact from here on?\n\nReply whenever it suits you.\n\nNoor",
    ],
    thanks: [
      "Hello,\n\nThank you for writing, and for taking care of all this.\n\nNoor",
      "Hello,\n\nThank you so much, that was a great help.\n\nNoor",
      "Thank you!\n\nNoor",
      "Hello,\n\nThank you for writing, and for thinking of every detail. If there is anything I can do on my side, just tell me.\n\nNoor",
    ],
    decline: [
      "Hello,\n\nThank you for the invitation. My calendar is rather full at the moment, so I can’t join this time. I hope there will be another chance.\n\nNoor",
      "Hello,\n\nI’m sorry, I have to say no this time. If it could wait two weeks, I’d be glad to talk again.\n\nNoor",
      "Sorry, I can’t join this time.\n\nNoor",
      "Hello,\n\nThank you for thinking of me. I have a lot on my plate right now, and if I said yes I couldn’t do it justice, so I have to decline this time.\n\nI hope we get to work together another time, and I wish you all the best with it.\n\nNoor",
    ],
    write: [
      "Hi all,\n\nWednesday’s meeting moves to Thursday at two, same room. Please add this week’s progress to the shared sheet beforehand, so we only discuss what we need to decide together.\n\nIf that clashes with something, tell me before the end of today.\n\nNoor",
      "Hi everyone,\n\nBecause of the review, Wednesday’s meeting moves to Thursday 14:00, usual place. Please fill in the shared sheet first.\n\nNoor",
      "The meeting moves to Thursday at two. Please update the shared sheet first.\n\nNoor",
      "Hi all,\n\nBecause of the proposal review on Friday, Wednesday’s meeting moves to Thursday at two, still in the third-floor room.\n\nTo leave time for discussion, please add this week’s progress to the shared sheet by Thursday noon. In the meeting we’ll only go through what we need to decide together. If the time doesn’t work for you, tell me before the end of today and I’ll find another one.\n\nNoor",
    ],
  },
};

export const Templates = [
  {
    name: "Follow-up",
    text: "Hello,\n\nI wanted to follow up on what we talked about last time. Is there any news?\n\nReply whenever it suits you.",
  },
  { name: "Meeting invite", text: "Hi all,\n\nI’d like to set up a 30-minute meeting about:\n\nTime:\nPlace:" },
  { name: "Thank you", text: "Hello,\n\nThank you for the quick and complete answer. I’ll take it from here." },
];

/** Answers to questions about a mail, by its id. */
export const Answers = {
  explain: {
    review:
      "Priya updated the review proposal; the change is the timeline on page three. She would like you to read it before Thursday, because the review is on Friday at three.",
    plan: "Elena accepted your request for a slower rollout and now waits for you to confirm January 12 at ten.",
    other: "It tells you where things stand and asks for your answer by the time you agreed on.",
  },
  points: {
    review:
      "· The proposal is now v3, with a new timeline on page three\n· Read it before Thursday\n· Review on Friday, 15:00, third-floor room\n· You open with two minutes on the interviews",
    plan: "· The rollout now has four batches, with three days between the second and the third\n· The review is on January 12 at ten\n· The invite goes out once you confirm",
    lars: "· The opening of the draft works well\n· The interview should move to the second spread\n· Notes come before Thursday\n· Lock the cover before January 2",
    other: "· They are waiting for your answer\n· No clear deadline is given",
  },
  ask: {
    review: "Judging by the mail, only the timeline on page three changed. The review stays on Friday at three.",
    plan: "Judging by the mail, the change is in the second and third batch, which now have three days between them. The review date is January 12.",
    other: "The mail doesn’t say so directly. It asks for your answer and mentions no other date.",
  },
};

/** The visitor's own language, and the one a mail in it is translated to. */
export const Tongue = {
  home: "English",
  away: "Spanish",
  isHome: (s) => !/[\u4e00-\u9fff]|\b(ist|haben|deinem|Anmeldung)\b/.test(s),
};

/** Sentences the demo can translate, both ways. */
export const Lines = {
  away: [
    ["The updated proposal is attached.", "Adjunto la propuesta actualizada."],
    ["I changed the timeline on page three.", "He cambiado el calendario de la página tres."],
    ["Could you take a look before Thursday?", "¿Podrías echarle un vistazo antes del jueves?"],
    [
      "The review is on Friday at three, in the third-floor room.",
      "La revisión es el viernes a las tres, en la sala de la tercera planta.",
    ],
    [
      "Could you open with two minutes on what we learned from the interviews?",
      "¿Podrías abrir con dos minutos sobre lo que aprendimos en las entrevistas?",
    ],
    [
      "I have a first draft of the Q1 release plan and would like to go through it together.",
      "Tengo un primer borrador del plan del primer trimestre y me gustaría repasarlo juntos.",
    ],
    ["Which day suits you in the second week of January?", "¿Qué día os viene bien en la segunda semana de enero?"],
    ["Monday or Wednesday morning works.", "El lunes o el miércoles por la mañana me va bien."],
    ["I’m out all Thursday.", "El jueves estoy fuera todo el día."],
    ["Monday works for me.", "El lunes me va bien."],
    ["Could the rollout in the plan go one notch slower?", "¿Podría ir el despliegue un poco más despacio?"],
    ["The second batch felt rushed last time.", "La última vez, el segundo grupo fue con prisas."],
    [
      "Sure. I split the rollout into four batches and left three days between the second and the third.",
      "Claro. He dividido el despliegue en cuatro grupos, con tres días entre el segundo y el tercero.",
    ],
    ["January 12 at ten, then.", "Entonces, el 12 de enero a las diez."],
    ["If that suits you, I’ll send the invite.", "Si te va bien, envío la invitación."],
    ["Finally sorted them.", "Por fin las he ordenado."],
    [
      "The lighthouse one is from early morning, when the wind nearly took the tripod.",
      "La del faro es de primera hora, cuando el viento casi se lleva el trípode.",
    ],
    [
      "Tell me which ones you like and I’ll send you the originals.",
      "Dime cuáles te gustan y te mando los originales.",
    ],
    ["The forecast says Saturday will clear up.", "La previsión dice que el sábado despejará."],
    ["Shall we leave at seven?", "¿Salimos a las siete?"],
    ["I’ll bring water and bread.", "Llevo agua y pan."],
    ["Seven at the usual place.", "A las siete donde siempre."],
    ["I’ll bring coffee.", "Llevo café."],
  ],
  home: [
    ["谢谢你发来的初稿。", "Thanks for the draft."],
    ["我今天早上在火车上读完了，开头写得很好。", "I read it on the train this morning and the opening works well."],
    ["能不能把访谈挪到第二个跨页？", "Could we move the interview to the second spread?"],
    ["我周四前把批注发给你。", "I will send my notes by Thursday."],
    [
      "还有一件事：印厂 1 月 2 日开始放假，所以封面最好在节前定下来。",
      "One more thing: the printer closes on 2 January, so we should lock the cover before the holidays.",
    ],
    [
      "Bei einer Anmeldung an deinem Nordlicht-Konto ist uns etwas aufgefallen.",
      "We noticed something unusual about a recent sign-in to your Nordlicht account.",
    ],
    [
      "Zu deinem Schutz haben wir den Zugriff für diese Anmeldung gesperrt.",
      "To keep you safe, we have blocked access for that sign-in.",
    ],
  ],
};

/** The two drafts in the drafts box, rewritten. */
export const Rewritten = {
  d1: {
    polish:
      "Hi Maya,\n\nHere are three questions for the interviews. Could you have a look?\n\n1. When you first opened it, what did you most want to do?\n2. Where did you stop?\n3. If you could keep only one feature, which one would it be?\n\nFeel free to change anything.\n\nNoor",
    short: "Hi Maya, here are the three interview questions. Have a look when you can.",
    long: "Hi Maya,\n\nHere are three questions for the interviews. Could you check them for me?\n\n1. When you first opened it, what did you most want to do? (This tells us what people expect.)\n2. Where did you stop, and what was on your mind?\n3. If you could keep only one feature, which one, and why?\n\nLet’s plan about five minutes for each, with a little time to chat before and after. Feel free to change anything.\n\nNoor",
    zh: "Maya，你好：\n\n三个访谈问题先发你看看：\n\n1. 第一次打开时，你最想做什么？\n2. 你在哪一步停了下来？\n3. 如果只能留下一个功能，你会留哪个？\n\nNoor",
  },
  d2: {
    polish:
      "Dear Mrs. Alvarez,\n\nThank you for asking. I would like to stay, and a one-year lease is fine again. Thank you for taking care of the water heater.\n\nNoor",
    short: "Dear Mrs. Alvarez, I’d like to stay for another year. Thank you for the water heater!",
    long: "Dear Mrs. Alvarez,\n\nThank you for asking so early. I would like to stay, and a one-year lease at the same rent is perfect. It would be wonderful if the water heater could be replaced before the new year. Just let me know when someone is coming and I’ll be at home.\n\nNoor",
    zh: "Alvarez 太太，您好：\n\n我想继续住，合同还是一年一签就好。热水器的事麻烦您了。\n\nNoor",
  },
};

/** The drafts written by AI, in the other language. */
export const Abroad = {
  lars: { zh: "陈禾，你好：\n\n把访谈挪到第二个跨页没问题。我等你周四的批注，封面我们在 24 号之前定下来。\n\nNoor" },
  any: {
    zh: "你好：\n\n邮件收到了，没有问题，就按你说的来。\n\nNoor",
    en: "Hello,\n\nThank you, I have your message. Everything looks fine, let’s do it your way.\n\nNoor",
  },
};

/** What AI can do with a draft: id, name, icon. */
export const Rewrites = [
  ["polish", "Polish", "wand-sparkles"],
  ["fix", "Fix & format", "check-check"],
  ["order", "Structure", "layout-list"],
  ["short", "Concise", "fold-vertical"],
  ["formal", "Professional", "briefcase"],
  ["en", "To Spanish", "Es"],
  ["long", "More detailed", "unfold-vertical"],
  ["warm", "Friendlier", "smile"],
  ["zh", "To English", "En"],
];
