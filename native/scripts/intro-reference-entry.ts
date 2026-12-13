// Runs inside WKWebView (scripts/intro-webkit.swift): draws frames of the welcome scene with the
// application's own `drawIntro` into a canvas of the device-pixel size the app would use, and
// returns them as PNG data URLs, so the Rust port (crates/launch-intro) can be compared with
// WebKit's canvas pixel for pixel. Nothing here changes application code; it only calls it.

import { drawIntro, paletteFor } from "@/lib/launchIntro/scene";

export interface FrameSpec {
  width: number;
  height: number;
  dpr: number;
  time: number;
  /** null while the scene holds (JSON has no Infinity). */
  exitAt: number | null;
  drift: number;
  pointerX: number;
  pointerY: number;
  tagline: string;
  dark: boolean;
  lang?: string;
  exactInputs?: boolean;
}

let canvas: HTMLCanvasElement | undefined;

function surface(width: number, height: number, dpr: number) {
  if (!canvas) {
    canvas = document.createElement("canvas");
    document.body.append(canvas);
  }
  // As the app sizes it (launchIntro/index.ts `paint`).
  const pixelWidth = Math.round(width * dpr);
  const pixelHeight = Math.round(height * dpr);
  if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
    canvas.width = pixelWidth;
    canvas.height = pixelHeight;
  }
  canvas.style.cssText = `display:block;width:${width}px;height:${height}px;`;
  return canvas;
}

export function render(spec: FrameSpec): string {
  // The app sets the document's language to the interface language (i18n/index.ts), which
  // picks the fonts CJK text falls back to.
  if (spec.lang) document.documentElement.lang = spec.lang;
  const target = surface(spec.width, spec.height, spec.dpr);
  const ctx = target.getContext("2d");
  if (!ctx) throw new Error("no 2d context");
  // The Rust port takes these as f32; giving the reference the same values keeps the
  // comparison about the drawing (3.4 + 0.2 is 3.5999999 in f32, which moves the glow's alpha
  // across an 8-bit rounding boundary and the letter by a millionth of a pixel). Set
  // `exactInputs` to draw from the doubles themselves.
  const f = spec.exactInputs ? (v: number) => v : Math.fround;
  drawIntro(ctx, {
    width: f(spec.width),
    height: f(spec.height),
    dpr: f(spec.dpr),
    time: f(spec.time),
    exitAt: spec.exitAt === null ? Infinity : f(spec.exitAt),
    drift: f(spec.drift),
    pointerX: f(spec.pointerX),
    pointerY: f(spec.pointerY),
    tagline: spec.tagline,
    palette: paletteFor(spec.dark ? "dark" : "light"),
  });
  return target.toDataURL("image/png");
}

/** Text widths as the scene measures them, for checking the port's fonts. */
export function measure(font: string, texts: string[], lang?: string): number[] {
  if (lang !== undefined) document.documentElement.lang = lang;
  const ctx = surface(10, 10, 1).getContext("2d");
  if (!ctx) throw new Error("no 2d context");
  ctx.font = font;
  return texts.map((text) => ctx.measureText(text).width);
}

/**
 * How the canvas blends faint fills: for each background and alpha, the pixel after one and
 * after five `fillRect`s of `rgba(232, 240, 255, alpha)` (getImageData, premultiplied back).
 */
export function probe(): string {
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 4;
  const ctx = c.getContext("2d");
  if (!ctx) throw new Error("no 2d context");
  const out: string[] = [];
  for (const bg of ["rgb(8, 20, 59)", "rgb(200, 100, 50)"]) {
    for (const a8 of [1, 2, 3, 5, 6, 10, 50, 128]) {
      for (const layers of [1, 5]) {
        ctx.clearRect(0, 0, 64, 4);
        ctx.fillStyle = bg;
        ctx.fillRect(0, 0, 64, 4);
        ctx.fillStyle = `rgba(232, 240, 255, ${a8 / 255})`;
        for (let i = 0; i < layers; i++) ctx.fillRect(0, 0, 64, 4);
        const [r, g, b] = ctx.getImageData(8, 2, 1, 1).data;
        out.push(`${bg} a=${a8} x${layers}: ${r} ${g} ${b}`);
      }
    }
  }
  // How colour strings' alphas are rounded: white over black reads back as the 8-bit alpha.
  for (const alpha of [0.2294118320240694, 0.3, 0.34, 0.0734117862477022, 0.5 / 255, 1.5 / 255, 58.5 / 255, 76.5 / 255]) {
    for (const kind of ["fill", "gradient"]) {
      ctx.fillStyle = "#000";
      ctx.fillRect(0, 0, 64, 4);
      const style = `rgba(255, 255, 255, ${alpha})`;
      if (kind === "fill") ctx.fillStyle = style;
      else {
        const g = ctx.createLinearGradient(0, 0, 64, 0);
        g.addColorStop(0, style);
        g.addColorStop(1, style);
        ctx.fillStyle = g;
      }
      ctx.fillRect(0, 0, 64, 4);
      const px = Array.from(ctx.getImageData(0, 2, 64, 1).data.filter((_, i) => i % 4 === 0));
      out.push(`${kind} ${alpha}: ${Math.min(...px)}..${Math.max(...px)} mean ${(px.reduce((a, b) => a + b, 0) / px.length).toFixed(2)}`);
    }
  }
  return out.join("\n");
}

/** White over black at each alpha, as a solid fill and as a flat gradient: "alpha fill mean". */
export function probeAlphas(alphas: number[]): string {
  const c = document.createElement("canvas");
  c.width = 64;
  c.height = 2;
  const ctx = c.getContext("2d");
  if (!ctx) throw new Error("no 2d context");
  return alphas
    .map((alpha) => {
      const style = `rgba(255, 255, 255, ${alpha})`;
      const values = [0, 1].map((kind) => {
        ctx.fillStyle = "#000";
        ctx.fillRect(0, 0, 64, 2);
        if (kind === 0) ctx.fillStyle = style;
        else {
          const g = ctx.createLinearGradient(0, 0, 64, 0);
          g.addColorStop(0, style);
          g.addColorStop(1, style);
          ctx.fillStyle = g;
        }
        ctx.fillRect(0, 0, 64, 2);
        const px = ctx.getImageData(0, 0, 64, 2).data.filter((_, i) => i % 4 === 0);
        return px.reduce((a, b) => a + b, 0) / px.length;
      });
      return `${alpha} ${values[0]} ${values[1].toFixed(4)}`;
    })
    .join("\n");
}
