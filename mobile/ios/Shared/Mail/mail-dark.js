// Part of the page script (see mail-page.js): the colours of a mail.
//
// In the dark, light boxes turn dark and dark words turn light, in the same hue; what is dark or
// strongly coloured stays as the sender made it. Then every text is held against what is really
// painted behind it: where it would be harder to read than it was meant to be, it gets lighter or
// darker until it is not. Logos and other drawings that would be lost on a dark box are helped as
// well. By day the colours stay, but for words that would be lost because the picture behind them
// is not there.

// ---- Colours in numbers

const WHITE = { r: 255, g: 255, b: 255, a: 1 };
const BLACK = { r: 0, g: 0, b: 0, a: 1 };
const CLEAR = { r: 0, g: 0, b: 0, a: 0 };

const css = ({ r, g, b, a }) => `rgba(${[r, g, b].map(Math.round).join(", ")}, ${a})`;
const brightness = ({ r, g, b }) => 0.299 * r + 0.587 * g + 0.114 * b;

const known = new Map();
const pixel = new OffscreenCanvas(1, 1).getContext("2d", { willReadFrequently: true });

/** A colour in numbers, in whatever way it was written. */
function parse(color) {
  if (!known.has(color)) known.set(color, read(color));
  return known.get(color);
}

function read(color) {
  const written = /^rgba?\(([\d., ]+)\)$/.exec(color)?.[1].split(",").map(Number);
  if (written) return { r: written[0], g: written[1], b: written[2], a: written[3] ?? 1 };
  // lab(), color() and the like: painted, they are what the screen shows.
  pixel.clearRect(0, 0, 1, 1);
  pixel.fillStyle = color;
  pixel.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = pixel.getImageData(0, 0, 1, 1).data;
  return { r, g, b, a: a / 255 };
}

/** A colour on its way to another one. */
const mix = (from, to, share) => ({
  r: from.r + (to.r - from.r) * share,
  g: from.g + (to.g - from.g) * share,
  b: from.b + (to.b - from.b) * share,
  a: from.a,
});

/** What is seen where a colour lies on another one. */
const over = (color, ground) => mix(ground, color, color.a);

/** Many colours as one, as if they were seen from afar. */
function blend(colors) {
  const a = colors.reduce((sum, color) => sum + color.a, 0) / (colors.length || 1);
  if (!a) return CLEAR;
  const [r, g, b] = ["r", "g", "b"].map((part) => colors.reduce((sum, color) => sum + color[part] * color.a, 0) / colors.length / a);
  return { r, g, b, a };
}

/** Light turned dark and dark turned light, in the same hue: white becomes #181818. */
function turn({ r, g, b, a }) {
  const [x, y, z] = [r, g, b].map((value) => 0.905 - (0.81 * value) / 255);
  const turned = [-0.574 * x + 1.43 * y + 0.144 * z, 0.426 * x + 0.43 * y + 0.144 * z, 0.426 * x + 1.43 * y - 0.856 * z];
  const [red, green, blue] = turned.map((value) => Math.min(1, Math.max(0, value)) * 255);
  return { r: red, g: green, b: blue, a };
}

/** How well two colours can be told apart: from 1, not at all, to 21, black on white. */
function contrast(one, other) {
  const light = [one, other].map(({ r, g, b }) => {
    const [x, y, z] = [r / 255, g / 255, b / 255].map((value) => (value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4));
    return 0.2126 * x + 0.7152 * y + 0.0722 * z + 0.05;
  });
  return Math.max(...light) / Math.min(...light);
}

const legibility = (ink, ground) => contrast(over(ink, ground), ground);

/** The first of these colours that can be read on this ground; or else the very first one, made
    lighter or darker until it can. */
function readable(inks, ground, enough) {
  const found = inks.find((ink) => legibility(ink, ground) >= enough);
  if (found) return found;
  const end = contrast(WHITE, ground) > contrast(BLACK, ground) ? WHITE : BLACK;
  for (let share = 0.1; share < 1; share += 0.1) {
    const ink = mix(inks[0], end, share);
    if (legibility(ink, ground) >= enough) return ink;
  }
  return end;
}

/** A light ground turned dark, and dark enough for the words that turn light on it. */
const dimmed = (color) => (color.a < 0.95 ? turned(color) : readable([turned(color)], turn(BLACK), 4.5));

// ---- What the sender painted

/** The page and every element of the mail with their colours as they were written, each after the
    one it is in. */
let painted = [];

/** Our own colours, as they are by day, with what they are now. */
const ours = new Map();
const ourColours = () =>
  ["--waft-ink", "--waft-ink-2", "--waft-ink-3", "--waft-link", "--waft-line", "--waft-wash"].map((name) =>
    parse(getComputedStyle(root).getPropertyValue(name).trim()),
  );
const turned = (color) => ours.get(css(color)) ?? turn(color);

/** Whether a style in the mail, wherever it is written, speaks of this. */
const mentions = (words) => adopted.textContent.toLowerCase().includes(words) || !!mail.querySelector(`[style*="${words}" i]`);

/** Whether there are pictures behind the words of the mail. */
const hasGrounds = () => mentions("url(") || !!mail.querySelector("[background]");

/** The mail was made for a dark page, and has it. */
let hasNight = false;

/** The page a mail was written on, by its own style sheet or by what came along in the style of ours. */
const origin = {};

function readPage() {
  const [inside, outside] = [mail, document.body].map((one) => getComputedStyle(one));
  origin.ground = [inside, outside].map((style) => parse(style.backgroundColor)).find((color) => color.a > 0.95);
  origin.ink = inside.color;
  document.body.removeAttribute("style");
  hasNight = !!origin.ground && brightness(origin.ground) < 140;
}

/** A designed mail has its page. A letter is on ours. */
function settlePage() {
  const { ground, ink } = origin;
  // Words nobody gave a colour are ours: see inkOn.
  if (isSheet && ink !== getComputedStyle(document.body).color) set(mail, { color: ink });
  if (!isSheet || !ground || brightness(ground) > 250) return;
  // On paper, what is above the mail is not on its page.
  set(document.body.firstElementChild === mail ? document.body : mail, { "background-color": css(ground) });
}

/** Has to run before the page is in the dark, and before any colour is changed. */
function readColours() {
  const parts = new Map();
  const sides = ["top", "right", "bottom", "left"];
  const isFilled = mentions("text-fill");
  // A style sheet in the mail may have coloured the page as well.
  painted = [root, document.body, mail, ...mail.querySelectorAll("*:not(style, br, wbr)")].map((element) => {
    const style = getComputedStyle(element);
    const edges = sides.filter((side) => style.getPropertyValue(`border-${side}-style`) !== "none");
    const parent = parts.get(element.parentElement);
    // What is painted behind a line of text is not behind a block that stands in it.
    let outer = parent;
    if (!/^(inline|contents|none)/.test(style.display)) while (outer?.isLine) outer = outer.outer;
    const part = {
      element,
      parent,
      outer,
      isLine: /^(inline|contents)$/.test(style.display),
      ink: parse(style.webkitTextFillColor),
      isFilled,
      shadow: style.textShadow,
      back: parse(style.backgroundColor),
      layers: style.backgroundImage === "none" ? [] : layersOf(style),
      edges: edges.map((side) => [`border-${side}-color`, parse(style.getPropertyValue(`border-${side}-color`))]),
      undressed: element.tagName === "IMG" && Object.fromEntries(DRESS.map((name) => [name, style.getPropertyValue(name)])),
      // Of the words that stand on it: how many letters there are, and how bright they are in all.
      letters: 0,
      light: 0,
    };
    // A gradient may be seen through the words only: then it is their ink.
    part.isInked = part.layers.length > 0 && /text/.test(style.webkitBackgroundClip) && part.layers.every((layer) => layer.gradient);
    part.isBox = !part.isInked && style.display !== "contents" && (part.back.a > 0 || part.layers.length > 0);
    parts.set(element, part);
    const words = Array.from(element.childNodes, (node) => (node.nodeType === Node.TEXT_NODE ? node.data.trim() : "")).join("");
    let box = part;
    while (box && !box.isBox) box = box.outer;
    if (box) {
      box.letters += words.length;
      box.light += words.length * brightness(part.ink);
    }
    return part;
  });
}

/** A list in a style, taken apart at the commas that are not inside of anything. */
function listed(list) {
  const parts = [""];
  let depth = 0;
  for (const [piece] of list.matchAll(/"[^"\\]*(?:\\.[^"\\]*)*"|\\[^]|[(),]|[^"(),\\]+/g)) {
    if (piece === "(") depth += 1;
    if (piece === ")") depth -= 1;
    if (piece === "," && !depth) parts.push("");
    else parts[parts.length - 1] += piece;
  }
  return parts.map((part) => part.trim());
}

const COLOUR = /\b(?:rgba?|lab|lch|oklab|oklch|color)\([^()]*\)/g;

/** The pictures and gradients of a background, the one on top first. */
function layersOf(style) {
  const [sizes, repeats] = [listed(style.backgroundSize), listed(style.backgroundRepeat)];
  return listed(style.backgroundImage).map((layer, n) => {
    const source = /url\("([^"\\]*(?:\\.[^"\\]*)*)"\)/.exec(layer)?.[1].replace(/\\(.)/g, "$1");
    if (source === undefined) return { gradient: layer, shade: blend((layer.match(COLOUR) ?? []).map(parse)) };
    return { address: pictureAddress(source), isRemote: isRemote(source), size: sizes[n % sizes.length], repeat: repeats[n % repeats.length] };
  });
}

// ---- What the pictures look like

/** By their addresses; `null` while one is looked at, and when there is none. */
const looks = new Map();
const looking = [];

/** Looks at a picture once, and has the mail painted anew if that matters. */
function study(address, image) {
  if (looks.has(address)) return;
  looks.set(address, null);
  const isGround = !image;
  image ??= Object.assign(new Image(), { crossOrigin: "anonymous", src: address });
  const isThere = new Promise((done, failed) => {
    if (image.complete) return done();
    image.addEventListener("load", done, { once: true });
    image.addEventListener("error", failed, { once: true });
  });
  const isSeen = isThere.then(() => {
    // A photo needs no help, and to look at many of them would take more memory than a phone has.
    const isPhoto = /\.jpe?g\b/i.test(address) || image.naturalWidth * image.naturalHeight > 1e6;
    if (isPhoto && !isGround) return;
    const found = look(image);
    looks.set(address, found);
    if (isGround || found.drawn) paintSoon();
  });
  // One that is not there, or no picture, has no look.
  looking.push(isSeen.catch(() => {}));
}

/** Its colour from afar, whether there are others, or none but greys, and whether it has holes. For a
    drawing without a ground of its own, such as a logo, also the colours it is drawn in. */
function look(image) {
  const side = 24;
  const context = new OffscreenCanvas(side, side).getContext("2d", { willReadFrequently: true });
  context.drawImage(image, 0, 0, side, side);
  const { data } = context.getImageData(0, 0, side, side);
  const pixels = Array.from({ length: side * side }, (_, n) => ({ r: data[n * 4], g: data[n * 4 + 1], b: data[n * 4 + 2], a: data[n * 4 + 3] / 255 }));
  const shade = blend(pixels);
  const hasMany = (test) => pixels.filter(test).length > pixels.length * 0.03;
  const hasHoles = hasMany((one) => Math.abs(one.a - shade.a) > 0.2);
  return {
    shade,
    hasHoles,
    isPlain: !hasMany((one) => ["r", "g", "b"].some((part) => Math.abs(one[part] - shade[part]) * one.a > 30)),
    isGrey: !hasMany(({ r, g, b, a }) => (Math.max(r, g, b) - Math.min(r, g, b)) * a > 30),
    drawn: hasHoles && shade.a < 0.75 ? pixels.filter((one) => one.a > 0.3) : null,
    width: image.naturalWidth,
    height: image.naturalHeight,
  };
}

let showsRemote = false;

/** Asks for the pictures behind words, as far as they may load. Each is put in its place once it is
    known. One in a box that nobody can see would only tell its sender that the mail was read; a box may
    be seen later, when the pictures in it are there or the quote it is in is open. */
function fetchGrounds() {
  for (const { element, layers } of painted) {
    if (!layers.length || element.offsetWidth * element.offsetHeight < 9) continue;
    for (const { address, isRemote } of layers) if (address && (showsRemote || !isRemote)) study(address);
  }
}

/** Whether a picture lies behind most of its box, rather than beside the words in it. */
function fills(box, { size, repeat }, { width, height }) {
  if (size === "cover") return true;
  let drawn = [width, height];
  if (size === "contain") {
    const scale = Math.min(box[0] / width, box[1] / height);
    drawn = [width * scale, height * scale];
  } else if (size !== "auto") {
    const wanted = [0, 1].map((n) => {
      const length = size.split(" ")[n] ?? "auto";
      return length.endsWith("%") ? (box[n] * parseFloat(length)) / 100 : parseFloat(length) || 0;
    });
    drawn = [wanted[0] || (wanted[1] * width) / height, wanted[1] || (wanted[0] * height) / width];
  }
  const repeats = { "repeat-x": ["repeat", "no-repeat"], "repeat-y": ["no-repeat", "repeat"] }[repeat] ?? repeat.split(" ");
  const shares = [0, 1].map((n) => ((repeats[n] ?? repeats[0]) === "no-repeat" ? Math.min(1, drawn[n] / box[n]) : 1));
  return shares[0] * shares[1] > 0.5;
}

// ---- Painting

let isDark = false;

/** A layer as it is now: the colour it lays behind the words, if any, and what is written for it
    when its box stays as it is or turns dark. */
function present(layer, box) {
  if (layer.gradient) return { shade: layer.shade, stays: layer.gradient, turns: layer.gradient.replace(COLOUR, (color) => css(dimmed(parse(color)))) };
  const found = looks.get(layer.address);
  if (!found) return { isMissing: !!layer.address, stays: "none", turns: "none" };
  const picture = `url(${JSON.stringify(layer.address)})`;
  // Something small, or with many holes in it, only decorates its box.
  if ((found.hasHoles && found.shade.a < 0.6) || !fills(box, layer, found)) {
    const isLight = found.isPlain && found.shade.a > 0.5 && brightness(found.shade) > 140;
    return { stays: picture, turns: isLight ? "none" : picture };
  }
  const plain = css(dimmed(found.shade));
  return { shade: found.shade, isPicture: !found.isPlain || found.hasHoles, stays: picture, turns: `linear-gradient(${plain}, ${plain})` };
}

/** The colour for words where the ground is as `state` says: the sender's own or that turned, if it
    can be read there about as well as it was meant to be. */
function inkOn(state, ink) {
  if (!ink.a) return ink;
  const meant = legibility(ink, state.meant);
  const enough = ours.has(css(ink)) || (state.isBare && meant < 2) ? 4.5 : Math.min(4.5, meant * 0.95);
  return readable(state.stays ? [ink, turned(ink)] : [turned(ink), ink], state.ground, enough);
}

const DRESS = ["filter", "background-color", "box-shadow", "border-radius"];

/** What a drawing without a ground of its own needs where its box turned dark and took too much of
    it along. A small one in a single colour, or in black and white, is turned as well; any other gets
    the ground back that it was made for. */
function dress(state, drawing, height) {
  if (state.stays) return {};
  const lost = drawing.drawn.filter((color) => contrast(color, state.ground) < 2);
  if (lost.length < drawing.drawn.length * 0.2) return {};
  if ((drawing.isPlain || drawing.isGrey) && height <= 48) return { filter: "invert(1) hue-rotate(180deg)" };
  const [ground, edge] = [css(state.meant), `${Math.min(4, Math.ceil(height / 12))}px`];
  return { "background-color": ground, "box-shadow": `0 0 0 ${edge} ${ground}`, "border-radius": edge };
}

/** Elements that stand for others in a translation, and are painted like them. */
const copies = new Map();

/** The element itself, or the one that stands for it now. */
const onPage = (element) => (element.isConnected ? element : (copies.get(element)?.find((copy) => copy.isConnected) ?? element));

/** Gives every element its colours, from what was read and from the pictures that are there. */
function paint() {
  // Of a mail with a page of its own, the light boxes on it may be missing.
  const page = { meant: WHITE, ground: parse(getComputedStyle(root).getPropertyValue("--waft-ground").trim()), stays: !isDark, isBare: hasNight };
  // Asked for in between, sizes would have the page laid out over and over.
  const withPictures = painted.filter((part) => part.layers.some((layer) => layer.address) || part.undressed);
  const boxes = new Map(withPictures.map(({ element }) => [element, [element.offsetWidth || 1, element.offsetHeight || 1]]));
  for (const part of painted) {
    const { element, ink, back } = part;
    const outer = part.outer?.state ?? page;
    const state = (part.state = { ...outer });
    const styles = {};
    if (part.isBox) {
      const layers = part.layers.map((layer) => present(layer, boxes.get(element)));
      const laid = (ground, shown) => layers.reduceRight((below, { shade }) => (shade ? over(shown(shade), below) : below), over(shown(back), ground));
      state.meant = laid(outer.meant, (shade) => shade);
      const light = brightness(state.meant);
      const isStrong = light < 140 || (light < 190 && part.light / part.letters > light + 30);
      state.stays = !isDark || isStrong || layers.some((layer) => layer.isPicture);
      // The white box many programs put around text is none in a letter.
      const vanishes = !state.stays && !isSheet && light > 242;
      const shown = (shade) => (state.stays ? shade : vanishes ? CLEAR : dimmed(shade));
      state.ground = laid(outer.ground, shown);
      const isSolid = mail.contains(element) && element !== mail && (back.a > 0.95 || layers.some((layer) => layer.shade?.a > 0.95));
      state.isBare = layers.some((layer) => layer.isMissing) || (outer.isBare && !isSolid);
      if (isDark && back.a > 0) styles["background-color"] = css(shown(back));
      if (boxes.has(element) || (isDark && layers.length)) {
        styles["background-image"] = vanishes ? "none" : layers.map((layer) => (state.stays ? layer.stays : layer.turns)).join(", ");
      }
    }

    const color = inkOn(state, ink);
    // By day, only words that need another colour get one, and all that would inherit it.
    part.isColoured ||= isDark || color !== ink || !!part.parent?.isColoured;
    if (part.isColoured) {
      styles.color = css(color);
      if (part.isFilled) styles["-webkit-text-fill-color"] = css(color);
      if (part.isInked) styles["background-image"] = part.layers.map(({ gradient }) => gradient.replace(COLOUR, (written) => css(inkOn(state, parse(written))))).join(", ");
      if (part.shadow !== "none") styles["text-shadow"] = color === ink ? part.shadow : "none";
    }
    if (isDark) for (const [side, edge] of part.edges) styles[side] = css(state.stays ? edge : turned(edge));
    const drawing = part.undressed && looks.get(element.src);
    if (drawing?.drawn) Object.assign(styles, { ...part.undressed, ...styles, ...dress(state, drawing, boxes.get(element)[1]) });
    for (const one of [element, ...(copies.get(element) ?? [])]) set(one, styles);
  }
}

let painting = 0;
const paintSoon = () => (painting ||= setTimeout(paintNow, 60));

function paintNow() {
  clearTimeout(painting);
  painting = 0;
  change(paint);
}

/** Reads the colours of the mail and paints it, in the dark if it should be. */
function colour() {
  isDark = setup.isDark && (!isSheet || setup.darkens);
  const isAsWritten = !isDark && !hasNight && !hasGrounds();
  if (isAsWritten && !isSheet) return;
  readColours();
  if (isAsWritten) return;
  const byDay = ourColours();
  root.classList.toggle("dark", isDark);
  ourColours().forEach((color, n) => ours.set(css(byDay[n]), color));
  paint();
}
