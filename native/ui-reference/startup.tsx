// The app's startup screens, from its own entry point (src/main.tsx), for the native client's
// startup.rs to be compared with:
//
// - "startup-failure": the mail database can't be opened (`StartupGate`'s card), with the detail
//   a damaged database gives the native client (its corrupted-database test);
// - "startup-locate": the data directory can't be found (no path on the card);
// - "render-error": the window fails to draw (`AppErrorBoundary`), an account read back as null.
//
// Built like main-window.tsx, with WAFT_REFERENCE_ENTRY=startup.tsx:
//   WAFT_REFERENCE_ENTRY=startup.tsx node native/scripts/export-ui-reference.mjs <out> t01 startup-failure …
import "./startup-setup";
import "@/main";

/** Ready for the capture once the card (or the error) is on screen. */
export async function mount() {
  for (let i = 0; i < 200 && !document.querySelector("section[role=alert], #root .max-w-md"); i++) {
    await new Promise((r) => setTimeout(r, 25));
  }
  await new Promise((r) => setTimeout(r, 300));
  (window as { __waftReady?: boolean }).__waftReady = true;
}
