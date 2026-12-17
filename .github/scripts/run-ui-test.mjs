// Runs `node --test <arguments>` and, when it fails, once more.
//
// The interface tests drive a real browser on a shared runner, where a rare layout or
// pointer timing miss fails a test that passes when repeated. Repeating the one test file
// here takes seconds; repeating the whole platform job takes a quarter of an hour. A test
// that fails twice still fails the step, and every repeat is reported as a warning so a
// test that needs them often stays visible.
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";

const args = process.argv.slice(2);
const what = args.filter((arg) => /^tests\/browser\/[\w.-]+\.test\.mjs$/.test(arg)).join(" ") || "Interface test";
const attempts = 2;

// Chromium can stall even after several tests have passed. Bound each macOS
// attempt, including Vite, the test worker and Chrome, in its own process group.
async function runMacOSAttempt(attempt) {
  const child = spawn(process.execPath, ["--test", ...args], { stdio: "inherit", detached: true });
  let timedOut = false;
  let cancelled;
  function killGroup() {
    if (!child.pid) return;
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch (error) {
      if (error.code !== "ESRCH") throw error;
    }
  }
  function cancel(signal) {
    cancelled = signal;
    killGroup();
  }
  process.on("SIGINT", cancel);
  process.on("SIGTERM", cancel);
  const timer = setTimeout(() => {
    timedOut = true;
    console.error(`${what} attempt ${attempt} exceeded 180 seconds`);
    killGroup();
  }, 180_000);
  try {
    const [status] = await once(child, "exit");
    return { status: timedOut ? 1 : status, cancelled };
  } finally {
    clearTimeout(timer);
    process.off("SIGINT", cancel);
    process.off("SIGTERM", cancel);
  }
}

for (let attempt = 1; attempt <= attempts; attempt += 1) {
  const run = process.platform === "darwin"
    ? await runMacOSAttempt(attempt)
    : spawnSync(process.execPath, ["--test", ...args], { stdio: "inherit" });
  if (run.error) throw run.error;
  if (run.cancelled) process.exit(run.cancelled === "SIGINT" ? 130 : 143);
  if (run.status === 0) process.exit(0);
  if (attempt === attempts) process.exit(run.status ?? 1);
  console.log(`::warning title=Interface test repeated::${what} failed on attempt ${attempt} and is being run again.`);
}
