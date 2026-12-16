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
const what = args.filter((arg) => arg.endsWith(".test.mjs")).join(" ") || args.join(" ");
const attempts = 2;

// The first Chromium probe can stall before its first assertion, consuming
// the Intel job's entire Rust and keychain budget. Bound the whole attempt,
// including Vite, the test worker and Chrome, in its own macOS process group.
async function runTitlebar() {
  const child = spawn(process.execPath, ["--test", ...args], { stdio: "inherit", detached: true });
  let timedOut = false;
  const timer = setTimeout(() => {
    timedOut = true;
    console.error("Chromium titlebar attempt exceeded 180 seconds");
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch (error) {
      if (error.code !== "ESRCH") throw error;
    }
  }, 180_000);
  try {
    const [status] = await once(child, "exit");
    return { status: timedOut ? 1 : status };
  } finally {
    clearTimeout(timer);
  }
}

for (let attempt = 1; attempt <= attempts; attempt += 1) {
  const run = process.platform === "darwin" && args.includes("tests/browser/main-titlebar.test.mjs")
    ? await runTitlebar()
    : spawnSync(process.execPath, ["--test", ...args], { stdio: "inherit" });
  if (run.error) throw run.error;
  if (run.status === 0) process.exit(0);
  if (attempt === attempts) process.exit(run.status ?? 1);
  console.log(`::warning title=Interface test repeated::${what} failed on attempt ${attempt} and is being run again.`);
}
