/** The list of “show me” buttons beside a demo. One stays lit while the demo shows it. */
export function createTries(demo: "desk" | "phone", run: (name: string, button: HTMLButtonElement) => void) {
  const list = document.querySelector<HTMLElement>(`[data-tries="${demo}"]`);
  const buttons = Array.from(list?.querySelectorAll("button") ?? []);
  const light = (name: string | null) => buttons.forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.try === name)));
  light(null);
  buttons.forEach((button) =>
    button.addEventListener("click", () => {
      light(button.dataset.try!);
      run(button.dataset.try!, button);
    }),
  );
  return { list, light };
}
