// The first run in the React window, for the native client's app/tour.rs and app/intro.rs:
//
// - `tour-<n>`: the guided tour (FirstRunTour) at step n of 6, reached as a person does, by
//   ⌘K 新手引导's `replayTour` and → for each step after the first;
// - `first-run-seek:<at>[:<exitAt>]`: the welcome scene (src/lib/launchIntro) held at `at`
//   seconds, the sky clearing from `exitAt` (its development `__waftIntro.seek`), with its
//   开始使用 button as the scene leaves it at that moment.
import { installIntroDevTools } from "@/lib/launchIntro";
import { useFirstRun } from "@/lib/firstRun";

export const isFirstRunDemo = (demo: string) => /^tour-\d$/.test(demo) || demo.startsWith("first-run-seek:");

export async function openFirstRunDemo(demo: string) {
  const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const step = /^tour-(\d)$/.exec(demo);
  if (step) {
    useFirstRun.getState().replayTour();
    await pause(500);
    for (let i = 1; i < Number(step[1]); i++) {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true }));
      await pause(300);
    }
    // The card placed beside its part and the hole moved there.
    await pause(900);
    return;
  }
  const [at, exitAt] = demo.slice("first-run-seek:".length).split(":").map(Number);
  installIntroDevTools(() => {});
  (window as unknown as { __waftIntro: { seek: (at: number, exitAt?: number) => void } }).__waftIntro.seek(
    at,
    Number.isFinite(exitAt) ? exitAt : undefined
  );
  // The button's 520ms transition into place (or out of it).
  await pause(900);
}
