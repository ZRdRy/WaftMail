import { el, pause } from "./kit";

// In a show the window is used the way a person uses it, with a hand to follow: an arrow where
// there is a mouse, a fingertip where there is not. It only points; the scene does the rest.

export interface Hand {
  /** Comes in over the window's edge from where the visitor just pressed. */
  enter(from?: Element): void;
  to(target: Element): Promise<boolean>;
  press(target: Element): Promise<void>;
  leave(): void;
}

export function createHand(layer: HTMLElement, reduced: boolean): Hand {
  const node = el(
    `<span class="d-hand" aria-hidden="true"><svg viewBox="0 0 22 26" width="22" height="26"><path d="M3 2.5v17.200l4.600-4 2.900 6.700 3.300-1.400-2.900-6.600 6.100-.5z" fill="#0a4fe6" stroke="#fff" stroke-width="1.700" stroke-linejoin="round" /></svg></span>`,
  );
  layer.append(node);
  let x = 0;
  let y = 0;
  let glide: Animation | null = null;

  const place = (nx: number, ny: number) => {
    x = nx;
    y = ny;
    node.style.translate = `${x}px ${y}px`;
  };
  const within = (v: number, end: number) => Math.min(Math.max(v, -14), end + 14);

  /** Stops where it is. */
  function halt() {
    glide?.commitStyles();
    glide?.cancel();
    glide = null;
  }

  /** Tells whether it got there: another show may have called it away. */
  async function to(target: Element) {
    if (reduced) return false;
    const room = layer.getBoundingClientRect();
    const r = target.getBoundingClientRect();
    // A wide line is pressed on its words, a small button in its middle.
    const nx = r.left - room.left + Math.min(r.width / 2, 64);
    const ny = r.top - room.top + r.height / 2;
    const far = Math.hypot(nx - x, ny - y);
    halt();
    const was = node.style.translate;
    node.classList.add("here");
    place(nx, ny);
    const mine = node.animate([{ translate: was }, { translate: node.style.translate }], {
      duration: Math.min(820, 340 + far * 0.7),
      easing: "cubic-bezier(0.45, 0.05, 0.15, 1)",
    });
    glide = mine;
    await mine.finished.catch(() => undefined);
    return mine === glide;
  }

  function leave() {
    halt();
    node.classList.remove("here", "down");
  }

  return {
    enter(from) {
      const room = layer.getBoundingClientRect();
      const r = (from ?? layer).getBoundingClientRect();
      leave();
      place(within(r.left + r.width / 2 - room.left, room.width), within(r.top + r.height / 2 - room.top, room.height));
    },
    to,
    async press(target) {
      if (!(await to(target))) return;
      target.classList.add("lit");
      node.classList.add("down");
      await pause(150);
      node.classList.remove("down");
      await pause(90);
      target.classList.remove("lit");
    },
    leave,
  };
}
